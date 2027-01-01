use crate::{dashboard_actions, installed_apps, update_center::strip_ansi_and_progress};
use serde::{Deserialize, Serialize};
use std::{
    env,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogVersion {
    pub id: &'static str,
    pub label: &'static str,
    pub installed: bool,
    pub installed_version: Option<String>,
    pub installed_app_id: Option<String>,
    pub launch_target: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogApp {
    pub id: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    pub description: &'static str,
    pub essential: bool,
    pub installed: bool,
    pub installed_version: Option<String>,
    pub installed_app_id: Option<String>,
    pub launch_target: Option<String>,
    pub versions: Vec<CatalogVersion>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub name: String,
    pub id: String,
    pub version: String,
    pub source: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageManagerInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub available: bool,
    pub version: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InstallerAction {
    Search {
        query: String,
        #[serde(default)]
        manager: Option<String>,
    },
    InstallBatch {
        ids: Vec<String>,
        #[serde(default)]
        manager: Option<String>,
    },
    InstallManager {
        manager: String,
    },
    Uninstall {
        id: String,
        #[serde(default)]
        installed_app_id: Option<String>,
    },
    ExportBundle,
    Launch {
        target: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BundlePackage {
    pub id: String,
    pub name: String,
    pub manager: String,
    pub version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageBundle {
    pub schema: String,
    pub exported_at: u64,
    pub device: String,
    pub packages: Vec<BundlePackage>,
}

struct VersionSpec {
    id: &'static str,
    label: &'static str,
    match_names: &'static [&'static str],
    launch_bins: &'static [&'static str],
    known_paths: &'static [&'static str],
}

struct CatalogSpec {
    id: &'static str,
    name: &'static str,
    category: &'static str,
    description: &'static str,
    essential: bool,
    match_names: &'static [&'static str],
    launch_bins: &'static [&'static str],
    known_paths: &'static [&'static str],
    versions: &'static [VersionSpec],
}

fn names_match(match_names: &[&str], low_name: &str) -> bool {
    match_names.iter().any(|needle| match *needle {
        "git" => low_name == "git" || low_name.starts_with("git "),
        "love" | "löve" => {
            low_name == "love"
                || low_name == "löve"
                || low_name.starts_with("love ")
                || low_name.starts_with("löve ")
        }
        "itch" => {
            low_name == "itch" || low_name.starts_with("itch ") || low_name.contains("itch.io")
        }
        "tiled" => low_name == "tiled" || low_name.starts_with("tiled "),
        "godot engine" => {
            low_name.contains("godot engine")
                && !low_name.contains("mono")
                && !low_name.contains(".net")
        }
        _ => low_name.contains(needle),
    })
}

fn find_spec_launch_target(
    spec: &CatalogSpec,
    install_location: &str,
    path_dirs: &[PathBuf],
) -> Option<String> {
    if spec.launch_bins.is_empty() {
        return None;
    }
    let dir_hit = find_exe_in_dir(install_location, spec.launch_bins);
    let known_hit = spec
        .known_paths
        .iter()
        .find_map(|tpl| expand_known_path(tpl))
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
        });
    let path_hit = spec
        .launch_bins
        .iter()
        .find_map(|b| find_in_path(b, path_dirs));
    dir_hit
        .or(known_hit)
        .or(path_hit)
        .map(|p| p.to_string_lossy().into_owned())
}

pub fn resolve_launch_target(
    pkg_id: Option<&str>,
    app_name: &str,
    install_location: &str,
) -> Option<String> {
    let specs = catalog_specs();
    let low_name = app_name.trim().to_ascii_lowercase();
    let matched = pkg_id
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .and_then(|id| specs.iter().find(|s| s.id.eq_ignore_ascii_case(id)))
        .or_else(|| {
            (!low_name.is_empty())
                .then(|| specs.iter().find(|s| names_match(s.match_names, &low_name)))
                .flatten()
        })?;
    let path_dirs: Vec<PathBuf> = env::var_os("PATH")
        .map(|p| env::split_paths(&p).filter(|d| d.is_dir()).collect())
        .unwrap_or_default();
    find_spec_launch_target(matched, install_location, &path_dirs)
}

fn find_in_path(exe: &str, path_dirs: &[PathBuf]) -> Option<PathBuf> {
    for dir in path_dirs {
        let cand = dir.join(exe);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

fn expand_known_path(template: &str) -> Option<PathBuf> {
    let mut s = template.to_owned();
    for (token, var) in [
        ("%ProgramFiles%", "ProgramFiles"),
        ("%ProgramFiles(x86)%", "ProgramFiles(x86)"),
        ("%LOCALAPPDATA%", "LOCALAPPDATA"),
        ("%APPDATA%", "APPDATA"),
        ("%USERPROFILE%", "USERPROFILE"),
    ] {
        if s.contains(token) {
            let val = env::var(var).ok()?;
            s = s.replace(token, &val);
        }
    }
    let p = PathBuf::from(s);
    p.is_file().then_some(p)
}

fn find_exe_in_dir(dir: &str, bins: &[&str]) -> Option<PathBuf> {
    if dir.trim().is_empty() || bins.is_empty() {
        return None;
    }
    let base = Path::new(dir.trim());
    if !base.is_dir() {
        return None;
    }
    for bin in bins {
        let direct = base.join(bin);
        if direct.is_file() {
            return Some(direct);
        }
        for sub in ["bin", "app", "Application", "current", "usr\\bin"] {
            let nested = base.join(sub).join(bin);
            if nested.is_file() {
                return Some(nested);
            }
        }
    }
    None
}

fn catalog_specs() -> Vec<CatalogSpec> {
    let spec =
        |id, name, category, description, essential, match_names, launch_bins, known_paths| {
            CatalogSpec {
                id,
                name,
                category,
                description,
                essential,
                match_names,
                launch_bins,
                known_paths,
                versions: &[],
            }
        };
    let spec_v = |id,
                  name,
                  category,
                  description,
                  essential,
                  match_names,
                  launch_bins,
                  known_paths,
                  versions| {
        CatalogSpec {
            id,
            name,
            category,
            description,
            essential,
            match_names,
            launch_bins,
            known_paths,
            versions,
        }
    };

    vec![
        // Developer
        spec(
            "Microsoft.VisualStudioCode",
            "Visual Studio Code",
            "Developer",
            "Lightweight extensible code editor",
            true,
            &["visual studio code"],
            &["Code.exe"],
            &[
                r"%LOCALAPPDATA%\Programs\Microsoft VS Code\Code.exe",
                r"%ProgramFiles%\Microsoft VS Code\Code.exe",
            ],
        ),
        spec(
            "Git.Git",
            "Git for Windows",
            "Developer",
            "Distributed version control CLI & Git Bash",
            true,
            &["git"],
            &["git-bash.exe"],
            &[
                r"%ProgramFiles%\Git\git-bash.exe",
                r"%ProgramFiles(x86)%\Git\git-bash.exe",
            ],
        ),
        spec(
            "Microsoft.WindowsTerminal",
            "Windows Terminal",
            "Developer",
            "Modern tabbed terminal for PowerShell, CMD & WSL",
            true,
            &["windows terminal"],
            &["wt.exe"],
            &[r"%LOCALAPPDATA%\Microsoft\WindowsApps\wt.exe"],
        ),
        spec_v(
            "Microsoft.PowerShell",
            "PowerShell 7",
            "Developer",
            "Cross-platform modern PowerShell runtime",
            true,
            &["powershell 7", "powershell-7"],
            &["pwsh.exe"],
            &[r"%ProgramFiles%\PowerShell\7\pwsh.exe"],
            &[
                VersionSpec {
                    id: "Microsoft.PowerShell",
                    label: "7 (Stable)",
                    match_names: &["powershell 7", "powershell-7"],
                    launch_bins: &["pwsh.exe"],
                    known_paths: &[r"%ProgramFiles%\PowerShell\7\pwsh.exe"],
                },
                VersionSpec {
                    id: "Microsoft.PowerShell.Preview",
                    label: "7 (Preview)",
                    match_names: &["powershell 7-preview", "powershell preview"],
                    launch_bins: &["pwsh.exe"],
                    known_paths: &[r"%ProgramFiles%\PowerShell\7-preview\pwsh.exe"],
                },
            ],
        ),
        spec(
            "GitHub.cli",
            "GitHub CLI (gh)",
            "Developer",
            "Official GitHub command-line workflow tool",
            false,
            &["github cli"],
            &[],
            &[],
        ),
        spec(
            "GitHub.GitLFS",
            "Git LFS",
            "Developer",
            "Git Large File Storage for 3D models, audio & game assets",
            false,
            &["git lfs"],
            &[],
            &[],
        ),
        spec(
            "GitHub.GitHubDesktop",
            "GitHub Desktop",
            "Developer",
            "Visual Git & Git LFS desktop client",
            false,
            &["github desktop"],
            &["GitHubDesktop.exe"],
            &[r"%LOCALAPPDATA%\GitHubDesktop\GitHubDesktop.exe"],
        ),
        spec(
            "Kitware.CMake",
            "CMake",
            "Developer",
            "Cross-platform C/C++ build generator for GDExtension & native engines",
            false,
            &["cmake"],
            &[],
            &[r"%ProgramFiles%\CMake\bin\cmake.exe"],
        ),
        spec(
            "Microsoft.VisualStudio.2022.Community",
            "Visual Studio Community 2022",
            "Developer",
            "Full C++ & C# IDE for Unreal, Unity & Godot GDExtension",
            false,
            &["visual studio community 2022"],
            &["devenv.exe"],
            &[r"%ProgramFiles%\Microsoft Visual Studio\2022\Community\Common7\IDE\devenv.exe"],
        ),
        spec(
            "JetBrains.Toolbox",
            "JetBrains Toolbox",
            "Developer",
            "Manager for Rider, CLion, RustRover & JetBrains IDEs",
            false,
            &["jetbrains toolbox"],
            &["jetbrains-toolbox.exe"],
            &[r"%LOCALAPPDATA%\JetBrains\Toolbox\bin\jetbrains-toolbox.exe"],
        ),
        spec(
            "Docker.DockerDesktop",
            "Docker Desktop",
            "Developer",
            "Containers and Kubernetes for Windows",
            false,
            &["docker desktop"],
            &["Docker Desktop.exe"],
            &[r"%ProgramFiles%\Docker\Docker\Docker Desktop.exe"],
        ),
        spec(
            "Postman.Postman",
            "Postman",
            "Developer",
            "API testing and HTTP client workbench",
            false,
            &["postman"],
            &["Postman.exe"],
            &[r"%LOCALAPPDATA%\Postman\Postman.exe"],
        ),
        spec(
            "DBeaver.DBeaver.Community",
            "DBeaver Community",
            "Developer",
            "Universal SQL database client",
            false,
            &["dbeaver"],
            &["dbeaver.exe"],
            &[
                r"%LOCALAPPDATA%\DBeaver\dbeaver.exe",
                r"%ProgramFiles%\DBeaver\dbeaver.exe",
            ],
        ),
        spec(
            "Neovim.Neovim",
            "Neovim",
            "Developer",
            "Hyperextensible Vim-based terminal editor",
            false,
            &["neovim"],
            &["nvim-qt.exe"],
            &[],
        ),
        spec(
            "BurntSushi.ripgrep.MSVC",
            "ripgrep (rg)",
            "Developer",
            "Blazing-fast recursive regex search CLI",
            false,
            &["ripgrep"],
            &[],
            &[],
        ),
        spec(
            "ajeetdsouza.zoxide",
            "zoxide",
            "Developer",
            "Smarter cd command for terminals",
            false,
            &["zoxide"],
            &[],
            &[],
        ),
        spec(
            "JRSoftware.InnoSetup",
            "Inno Setup 6",
            "Developer",
            "Script-driven Windows installer compiler (used by CoreWatch Custom Builder)",
            false,
            &["inno setup"],
            &["Compil32.exe", "ISCC.exe"],
            &[
                r"%LOCALAPPDATA%\Programs\Inno Setup 6\Compil32.exe",
                r"%ProgramFiles(x86)%\Inno Setup 6\Compil32.exe",
                r"%ProgramFiles%\Inno Setup 6\Compil32.exe",
            ],
        ),
        spec(
            "Microsoft.VisualStudio.2022.BuildTools",
            "Visual Studio 2022 Build Tools",
            "Developer",
            "Lightweight MSVC C++ compiler, linker & Windows SDK (used by Rust & Custom Builder)",
            false,
            &["visual studio build tools 2022", "build tools 2022"],
            &[],
            &[
                r"%ProgramFiles(x86)%\Microsoft Visual Studio\2022\BuildTools\Common7\Tools\VsDevCmd.bat",
            ],
        ),
        spec(
            "Obsidian.Obsidian",
            "Obsidian",
            "Developer",
            "Local-first Markdown knowledge base & personal notes app",
            false,
            &["obsidian"],
            &["Obsidian.exe"],
            &[
                r"%LOCALAPPDATA%\Programs\Obsidian\Obsidian.exe",
                r"%LOCALAPPDATA%\Obsidian\Obsidian.exe",
            ],
        ),
        spec(
            "Bruno.Bruno",
            "Bruno",
            "Developer",
            "Fast, offline, Git-friendly open-source API client",
            false,
            &["bruno"],
            &["Bruno.exe"],
            &[
                r"%LOCALAPPDATA%\Programs\bruno\Bruno.exe",
                r"%ProgramFiles%\Bruno\Bruno.exe",
            ],
        ),
        spec(
            "SublimeHQ.SublimeText.4",
            "Sublime Text 4",
            "Developer",
            "Ultra-fast native source code & text editor",
            false,
            &["sublime text"],
            &["sublime_text.exe"],
            &[r"%ProgramFiles%\Sublime Text\sublime_text.exe"],
        ),
        spec(
            "sharkdp.fd",
            "fd",
            "Developer",
            "Fast, user-friendly modern alternative to find CLI",
            false,
            &["fd"],
            &["fd.exe"],
            &[],
        ),
        spec(
            "junegunn.fzf",
            "fzf",
            "Developer",
            "Interactive command-line fuzzy finder",
            false,
            &["fzf"],
            &["fzf.exe"],
            &[],
        ),
        spec(
            "sharkdp.bat",
            "bat",
            "Developer",
            "Syntax-highlighted cat clone with Git integration",
            false,
            &["bat"],
            &["bat.exe"],
            &[],
        ),
        // Game Dev (Godot Ecosystem, Engines, Art, Level & Graphics Debuggers)
        spec_v(
            "GodotEngine.GodotEngine",
            "Godot Engine",
            "Game Dev",
            "Open-source 2D & 3D cross-platform game engine (GDScript or .NET / C#)",
            false,
            &["godot engine"],
            &["Godot.exe", "godot.exe"],
            &[r"%LOCALAPPDATA%\Microsoft\WinGet\Links\godot.exe"],
            &[
                VersionSpec {
                    id: "GodotEngine.GodotEngine",
                    label: "4 (Standard)",
                    match_names: &["godot engine"],
                    launch_bins: &["Godot.exe", "godot.exe"],
                    known_paths: &[r"%LOCALAPPDATA%\Microsoft\WinGet\Links\godot.exe"],
                },
                VersionSpec {
                    id: "GodotEngine.GodotEngine.Mono",
                    label: "4 (.NET / C#)",
                    match_names: &["godot engine (mono)", "godot engine .net"],
                    launch_bins: &["Godot_mono.exe", "godot_mono.exe"],
                    known_paths: &[],
                },
            ],
        ),
        spec(
            "GodotLauncher.Launcher",
            "Godot Launcher",
            "Game Dev",
            "Manage multiple Godot versions, export templates & projects",
            false,
            &["godot launcher"],
            &["Godot Launcher.exe"],
            &[r"%LOCALAPPDATA%\Programs\godot-launcher\Godot Launcher.exe"],
        ),
        spec(
            "OramaInteractive.Pixelorama",
            "Pixelorama",
            "Game Dev",
            "Open-source 2D sprite & pixel-art animator built in Godot",
            false,
            &["pixelorama"],
            &["Pixelorama.exe"],
            &[],
        ),
        spec(
            "RodZill4.MaterialMaker",
            "Material Maker",
            "Game Dev",
            "Procedural PBR texture & shader authoring tool built in Godot",
            false,
            &["material maker"],
            &["material_maker.exe"],
            &[],
        ),
        spec(
            "Unity.UnityHub",
            "Unity Hub",
            "Game Dev",
            "Unity game engine version manager & project launcher",
            false,
            &["unity hub"],
            &["Unity Hub.exe"],
            &[r"%ProgramFiles%\Unity Hub\Unity Hub.exe"],
        ),
        spec(
            "Love2d.Love2d",
            "LÖVE (Love2D)",
            "Game Dev",
            "Fast open-source Lua 2D indie game framework",
            false,
            &["love", "löve"],
            &["love.exe"],
            &[r"%ProgramFiles%\LOVE\love.exe"],
        ),
        spec(
            "GDevelop.GDevelop",
            "GDevelop",
            "Game Dev",
            "Open-source visual & JavaScript 2D/3D game engine",
            false,
            &["gdevelop"],
            &["GDevelop 5.exe", "GDevelop.exe"],
            &[r"%LOCALAPPDATA%\Programs\gdevelop\GDevelop 5.exe"],
        ),
        spec(
            "BlenderFoundation.Blender",
            "Blender",
            "Game Dev",
            "Open-source 3D modeling, rigging, animation & rendering suite",
            false,
            &["blender"],
            &["blender.exe"],
            &[r"%ProgramFiles%\Blender Foundation\Blender\blender.exe"],
        ),
        spec(
            "JannisX11.Blockbench",
            "Blockbench",
            "Game Dev",
            "Low-poly 3D modeler & texture painter for indie games",
            false,
            &["blockbench"],
            &["Blockbench.exe"],
            &[r"%LOCALAPPDATA%\Programs\Blockbench\Blockbench.exe"],
        ),
        spec(
            "KDE.Krita",
            "Krita",
            "Game Dev",
            "Open-source digital painting, concept art & 2D texture studio",
            false,
            &["krita"],
            &["krita.exe"],
            &[r"%ProgramFiles%\Krita (x64)\bin\krita.exe"],
        ),
        spec(
            "Inkscape.Inkscape",
            "Inkscape",
            "Game Dev",
            "Open-source SVG vector art editor for game UI & icons",
            false,
            &["inkscape"],
            &["inkscape.exe"],
            &[r"%ProgramFiles%\Inkscape\bin\inkscape.exe"],
        ),
        spec(
            "Tiled.Tiled",
            "Tiled Map Editor",
            "Game Dev",
            "Flexible 2D tilemap & level editor for Godot, Unity & indie engines",
            false,
            &["tiled"],
            &["tiled.exe"],
            &[r"%ProgramFiles%\Tiled\tiled.exe"],
        ),
        spec(
            "deepnight.LDtk",
            "LDtk (Level Designer Toolkit)",
            "Game Dev",
            "Modern 2D level editor with native Godot & Unity importers",
            false,
            &["ldtk"],
            &["LDtk.exe"],
            &[r"%LOCALAPPDATA%\Programs\ldtk\LDtk.exe"],
        ),
        spec(
            "BaldurKarlsson.RenderDoc",
            "RenderDoc",
            "Game Dev",
            "Stand-alone Vulkan, Direct3D & OpenGL graphics frame debugger",
            false,
            &["renderdoc"],
            &["qrenderdoc.exe"],
            &[r"%ProgramFiles%\RenderDoc\qrenderdoc.exe"],
        ),
        spec(
            "LMMS.LMMS",
            "LMMS",
            "Game Dev",
            "Open-source DAW for game music, chiptunes & sound synthesis",
            false,
            &["lmms"],
            &["lmms.exe"],
            &[r"%ProgramFiles%\LMMS\lmms.exe"],
        ),
        spec(
            "ItchIo.Itch",
            "itch.io",
            "Game Dev",
            "Indie game store, game jam hub & Godot showcase client",
            false,
            &["itch"],
            &["itch.exe"],
            &[r"%LOCALAPPDATA%\itch\itch.exe"],
        ),
        // Runtimes
        spec(
            "Rustlang.Rustup",
            "Rustup (Rust Toolchain)",
            "Runtimes",
            "Official Rust compiler and Cargo installer",
            false,
            &["rustup"],
            &[],
            &[r"%USERPROFILE%\.cargo\bin\rustup.exe"],
        ),
        spec_v(
            "OpenJS.NodeJS.LTS",
            "Node.js",
            "Runtimes",
            "JavaScript runtime & npm package manager",
            false,
            &["node.js"],
            &[],
            &[r"%ProgramFiles%\nodejs\node.exe"],
            &[
                VersionSpec {
                    id: "OpenJS.NodeJS.LTS",
                    label: "LTS",
                    match_names: &["node.js"],
                    launch_bins: &[],
                    known_paths: &[r"%ProgramFiles%\nodejs\node.exe"],
                },
                VersionSpec {
                    id: "OpenJS.NodeJS",
                    label: "Current",
                    match_names: &["node.js"],
                    launch_bins: &[],
                    known_paths: &[r"%ProgramFiles%\nodejs\node.exe"],
                },
            ],
        ),
        spec_v(
            "Python.Python.3.13",
            "Python",
            "Runtimes",
            "Python interpreter & pip package manager",
            false,
            &["python 3."],
            &[],
            &[],
            &[
                VersionSpec {
                    id: "Python.Python.3.14",
                    label: "3.14",
                    match_names: &["python 3.14"],
                    launch_bins: &[],
                    known_paths: &[],
                },
                VersionSpec {
                    id: "Python.Python.3.13",
                    label: "3.13",
                    match_names: &["python 3.13"],
                    launch_bins: &[],
                    known_paths: &[],
                },
                VersionSpec {
                    id: "Python.Python.3.12",
                    label: "3.12 (LTS)",
                    match_names: &["python 3.12"],
                    launch_bins: &[],
                    known_paths: &[],
                },
                VersionSpec {
                    id: "Python.Python.3.11",
                    label: "3.11",
                    match_names: &["python 3.11"],
                    launch_bins: &[],
                    known_paths: &[],
                },
            ],
        ),
        spec_v(
            "EclipseAdoptium.Temurin.25.JDK",
            "Eclipse Temurin JDK",
            "Runtimes",
            "Eclipse Adoptium OpenJDK LTS distributions",
            false,
            &["temurin jdk", "adoptium jdk"],
            &[],
            &[],
            &[
                VersionSpec {
                    id: "EclipseAdoptium.Temurin.25.JDK",
                    label: "JDK 25 (Latest LTS)",
                    match_names: &["temurin jdk 25", "adoptium jdk 25"],
                    launch_bins: &[],
                    known_paths: &[],
                },
                VersionSpec {
                    id: "EclipseAdoptium.Temurin.21.JDK",
                    label: "JDK 21 (LTS)",
                    match_names: &["temurin jdk 21", "adoptium jdk 21"],
                    launch_bins: &[],
                    known_paths: &[],
                },
                VersionSpec {
                    id: "EclipseAdoptium.Temurin.17.JDK",
                    label: "JDK 17 (LTS)",
                    match_names: &["temurin jdk 17", "adoptium jdk 17"],
                    launch_bins: &[],
                    known_paths: &[],
                },
                VersionSpec {
                    id: "EclipseAdoptium.Temurin.11.JDK",
                    label: "JDK 11 (LTS)",
                    match_names: &["temurin jdk 11", "adoptium jdk 11"],
                    launch_bins: &[],
                    known_paths: &[],
                },
                VersionSpec {
                    id: "EclipseAdoptium.Temurin.8.JDK",
                    label: "JDK 8 (LTS)",
                    match_names: &["temurin jdk 8", "adoptium jdk 8", "temurin jdk 8u"],
                    launch_bins: &[],
                    known_paths: &[],
                },
            ],
        ),
        spec(
            "GoLang.Go",
            "Go (Golang)",
            "Runtimes",
            "Go programming language toolchain",
            false,
            &["go programming language"],
            &[],
            &[r"%ProgramFiles%\Go\bin\go.exe"],
        ),
        spec_v(
            "Microsoft.DotNet.SDK.9",
            ".NET SDK",
            "Runtimes",
            "Microsoft .NET runtime and SDK (used by C# & Godot .NET)",
            false,
            &[".net sdk", "microsoft .net sdk"],
            &[],
            &[],
            &[
                VersionSpec {
                    id: "Microsoft.DotNet.SDK.10",
                    label: ".NET 10 SDK",
                    match_names: &[".net sdk 10", "microsoft .net sdk 10"],
                    launch_bins: &[],
                    known_paths: &[],
                },
                VersionSpec {
                    id: "Microsoft.DotNet.SDK.9",
                    label: ".NET 9 SDK",
                    match_names: &[".net sdk 9", "microsoft .net sdk 9"],
                    launch_bins: &[],
                    known_paths: &[],
                },
                VersionSpec {
                    id: "Microsoft.DotNet.SDK.8",
                    label: ".NET 8 SDK (LTS)",
                    match_names: &[".net sdk 8", "microsoft .net sdk 8"],
                    launch_bins: &[],
                    known_paths: &[],
                },
            ],
        ),
        spec_v(
            "Microsoft.VCRedist.2015+.x64",
            "Visual C++ 2015–2022",
            "Runtimes",
            "Essential C++ runtime libraries for apps & games",
            true,
            &[
                "visual c++ 2015-2022 redistributable",
                "visual c++ v14 redistributable",
            ],
            &[],
            &[],
            &[
                VersionSpec {
                    id: "Microsoft.VCRedist.2015+.x64",
                    label: "x64 (64-bit)",
                    match_names: &[
                        "visual c++ 2015-2022 redistributable (x64)",
                        "visual c++ v14 redistributable (x64)",
                    ],
                    launch_bins: &[],
                    known_paths: &[],
                },
                VersionSpec {
                    id: "Microsoft.VCRedist.2015+.x86",
                    label: "x86 (32-bit)",
                    match_names: &[
                        "visual c++ 2015-2022 redistributable (x86)",
                        "visual c++ v14 redistributable (x86)",
                    ],
                    launch_bins: &[],
                    known_paths: &[],
                },
            ],
        ),
        // Utilities & Companion Drivers
        spec(
            "7zip.7zip",
            "7-Zip",
            "Utilities",
            "High-compression open-source file archiver",
            true,
            &["7-zip"],
            &["7zFM.exe"],
            &[r"%ProgramFiles%\7-Zip\7zFM.exe"],
        ),
        spec(
            "voidtools.Everything",
            "Everything Search",
            "Utilities",
            "Instant NTFS filename search engine",
            false,
            &["everything"],
            &["Everything.exe"],
            &[r"%ProgramFiles%\Everything\Everything.exe"],
        ),
        spec(
            "Notepad++.Notepad++",
            "Notepad++",
            "Utilities",
            "Fast native source & text editor",
            false,
            &["notepad++"],
            &["notepad++.exe"],
            &[
                r"%ProgramFiles%\Notepad++\notepad++.exe",
                r"%ProgramFiles(x86)%\Notepad++\notepad++.exe",
            ],
        ),
        spec(
            "ShareX.ShareX",
            "ShareX",
            "Utilities",
            "Screen capture, recording & annotation suite",
            false,
            &["sharex"],
            &["ShareX.exe"],
            &[r"%ProgramFiles%\ShareX\ShareX.exe"],
        ),
        spec(
            "Rufus.Rufus",
            "Rufus",
            "Utilities",
            "Create bootable USB flash drives (Windows/Linux ISOs)",
            false,
            &["rufus"],
            &["rufus.exe"],
            &[],
        ),
        spec(
            "namazso.PawnIO",
            "PawnIO Driver",
            "Utilities",
            "Optional signed driver for RustCoreWatch CPU die temps & SMBus RAM RGB",
            false,
            &["pawnio"],
            &[],
            &[r"%ProgramFiles%\PawnIO\PawnIOLib.dll"],
        ),
        spec(
            "ViGEm.ViGEmBus",
            "ViGEmBus Driver",
            "Utilities",
            "Optional signed virtual Xbox 360 driver for RustCoreWatch Gamepad repair bridge",
            false,
            &[
                "vigembus",
                "vigem bus driver",
                "virtual gamepad emulation bus",
            ],
            &[],
            &[],
        ),
        spec(
            "Google.PlatformTools",
            "Android Platform Tools (ADB)",
            "Utilities",
            "Official Android Debug Bridge (ADB) & Fastboot tools (used by Phone Link)",
            false,
            &["platform-tools", "android platform tools", "adb"],
            &["adb.exe"],
            &[
                r"%LOCALAPPDATA%\com.corewatch.rust.dashboard\tools\platform-tools\adb.exe",
                r"%USERPROFILE%\scoop\shims\adb.exe",
            ],
        ),
        spec(
            "Genymobile.scrcpy",
            "scrcpy (Android Mirror)",
            "Utilities",
            "Low-latency USB & Wi-Fi Android screen mirroring (used by Phone Link)",
            false,
            &["scrcpy"],
            &["scrcpy.exe"],
            &[
                r"%LOCALAPPDATA%\com.corewatch.rust.dashboard\tools\scrcpy\scrcpy.exe",
                r"%USERPROFILE%\scoop\shims\scrcpy.exe",
            ],
        ),
        spec(
            "Bitwarden.Bitwarden",
            "Bitwarden",
            "Utilities",
            "Open-source cross-platform password manager",
            false,
            &["bitwarden"],
            &["Bitwarden.exe"],
            &[
                r"%LOCALAPPDATA%\Programs\Bitwarden\Bitwarden.exe",
                r"%ProgramFiles%\Bitwarden\Bitwarden.exe",
            ],
        ),
        spec(
            "KeePassXCTeam.KeePassXC",
            "KeePassXC",
            "Utilities",
            "Offline encrypted password vault",
            false,
            &["keepassxc"],
            &["KeePassXC.exe"],
            &[r"%ProgramFiles%\KeePassXC\KeePassXC.exe"],
        ),
        spec(
            "TheDocumentFoundation.LibreOffice",
            "LibreOffice",
            "Utilities",
            "Free open-source Office suite (Writer, Calc & Impress)",
            false,
            &["libreoffice"],
            &["soffice.exe"],
            &[r"%ProgramFiles%\LibreOffice\program\soffice.exe"],
        ),
        spec(
            "SumatraPDF.SumatraPDF",
            "SumatraPDF",
            "Utilities",
            "Instant, lightweight PDF, EPUB & eBook reader",
            false,
            &["sumatrapdf"],
            &["SumatraPDF.exe"],
            &[
                r"%LOCALAPPDATA%\SumatraPDF\SumatraPDF.exe",
                r"%ProgramFiles%\SumatraPDF\SumatraPDF.exe",
            ],
        ),
        spec(
            "LocalSend.LocalSend",
            "LocalSend",
            "Utilities",
            "Open-source local Wi-Fi file sharing across Windows, iOS, Android & macOS",
            false,
            &["localsend"],
            &["localsend_app.exe"],
            &[r"%ProgramFiles%\LocalSend\localsend_app.exe"],
        ),
        spec(
            "Ventoy.Ventoy",
            "Ventoy",
            "Utilities",
            "Drag-and-drop multi-ISO bootable USB creator",
            false,
            &["ventoy"],
            &["Ventoy2Disk.exe"],
            &[],
        ),
        spec(
            "File-New-Project.EarTrumpet",
            "EarTrumpet",
            "Utilities",
            "Per-app Windows taskbar volume mixer",
            false,
            &["eartrumpet"],
            &["EarTrumpet.exe"],
            &[],
        ),
        spec(
            "AutoHotkey.AutoHotkey",
            "AutoHotkey v2",
            "Utilities",
            "Windows automation, hotkeys & macro scripting language",
            false,
            &["autohotkey"],
            &["AutoHotkey64.exe", "AutoHotkey.exe"],
            &[r"%ProgramFiles%\AutoHotkey\v2\AutoHotkey64.exe"],
        ),
        // Networking
        spec(
            "Tailscale.Tailscale",
            "Tailscale",
            "Networking",
            "Zero-config WireGuard mesh VPN",
            false,
            &["tailscale"],
            &["tailscale-ipn.exe"],
            &[r"%ProgramFiles%\Tailscale\tailscale-ipn.exe"],
        ),
        spec(
            "WireGuard.WireGuard",
            "WireGuard",
            "Networking",
            "Fast modern kernel-space VPN tunnel",
            false,
            &["wireguard"],
            &["wireguard.exe"],
            &[r"%ProgramFiles%\WireGuard\wireguard.exe"],
        ),
        spec(
            "WiresharkFoundation.Wireshark",
            "Wireshark",
            "Networking",
            "Industry-standard network packet analyzer",
            false,
            &["wireshark"],
            &["Wireshark.exe"],
            &[r"%ProgramFiles%\Wireshark\Wireshark.exe"],
        ),
        spec(
            "WinSCP.WinSCP",
            "WinSCP",
            "Networking",
            "SFTP, SCP, S3 and FTP file manager",
            false,
            &["winscp"],
            &["WinSCP.exe"],
            &[
                r"%ProgramFiles(x86)%\WinSCP\WinSCP.exe",
                r"%LOCALAPPDATA%\Programs\WinSCP\WinSCP.exe",
            ],
        ),
        spec(
            "PuTTY.PuTTY",
            "PuTTY",
            "Networking",
            "Classic SSH, Telnet & serial console client",
            false,
            &["putty"],
            &["putty.exe"],
            &[r"%ProgramFiles%\PuTTY\putty.exe"],
        ),
        spec(
            "Deskflow.Deskflow",
            "Deskflow",
            "Networking",
            "Open-source mouse & keyboard sharing across LAN Mesh PCs (KVM)",
            false,
            &["deskflow"],
            &["deskflow.exe"],
            &[r"%ProgramFiles%\Deskflow\deskflow.exe"],
        ),
        spec(
            "RustDesk.RustDesk",
            "RustDesk",
            "Networking",
            "Open-source remote desktop screen control for LAN Mesh",
            false,
            &["rustdesk"],
            &["rustdesk.exe"],
            &[r"%ProgramFiles%\RustDesk\rustdesk.exe"],
        ),
        spec(
            "MoonlightGameStreamingProject.Moonlight",
            "Moonlight",
            "Networking",
            "Low-latency open-source remote desktop & game streaming client",
            false,
            &["moonlight"],
            &["Moonlight.exe"],
            &[r"%ProgramFiles%\Moonlight Game Streaming\Moonlight.exe"],
        ),
        spec(
            "LizardByte.Sunshine",
            "Sunshine",
            "Networking",
            "Self-hosted low-latency streaming host for Moonlight",
            false,
            &["sunshine"],
            &["sunshine.exe"],
            &[r"%ProgramFiles%\Sunshine\sunshine.exe"],
        ),
        spec(
            "qBittorrent.qBittorrent",
            "qBittorrent",
            "Networking",
            "Clean, ad-free open-source BitTorrent client",
            false,
            &["qbittorrent"],
            &["qbittorrent.exe"],
            &[r"%ProgramFiles%\qBittorrent\qbittorrent.exe"],
        ),
        // Browsers
        spec(
            "Mozilla.Firefox",
            "Mozilla Firefox",
            "Browsers",
            "Privacy-focused open-source web browser",
            false,
            &["mozilla firefox"],
            &["firefox.exe"],
            &[r"%ProgramFiles%\Mozilla Firefox\firefox.exe"],
        ),
        spec(
            "Brave.Brave",
            "Brave Browser",
            "Browsers",
            "Chromium browser with built-in ad & tracker blocking",
            false,
            &["brave"],
            &["brave.exe"],
            &[
                r"%ProgramFiles%\BraveSoftware\Brave-Browser\Application\brave.exe",
                r"%LOCALAPPDATA%\BraveSoftware\Brave-Browser\Application\brave.exe",
            ],
        ),
        spec(
            "Google.Chrome",
            "Google Chrome",
            "Browsers",
            "Fast Chromium web browser",
            false,
            &["google chrome"],
            &["chrome.exe"],
            &[
                r"%ProgramFiles%\Google\Chrome\Application\chrome.exe",
                r"%ProgramFiles(x86)%\Google\Chrome\Application\chrome.exe",
            ],
        ),
        spec(
            "Zen-Team.Zen-Browser",
            "Zen Browser",
            "Browsers",
            "Privacy-focused vertical-tabs Gecko browser",
            false,
            &["zen browser"],
            &["zen.exe"],
            &[
                r"%ProgramFiles%\Zen Browser\zen.exe",
                r"%LOCALAPPDATA%\Programs\Zen Browser\zen.exe",
            ],
        ),
        // Media & Creative
        spec(
            "VideoLAN.VLC",
            "VLC Media Player",
            "Media",
            "Universal audio & video player",
            true,
            &["vlc media player"],
            &["vlc.exe"],
            &[
                r"%ProgramFiles%\VideoLAN\VLC\vlc.exe",
                r"%ProgramFiles(x86)%\VideoLAN\VLC\vlc.exe",
            ],
        ),
        spec(
            "OBSProject.OBSStudio",
            "OBS Studio",
            "Media",
            "Open-source streaming & screen recording",
            false,
            &["obs studio"],
            &["obs64.exe"],
            &[r"%ProgramFiles%\obs-studio\bin\64bit\obs64.exe"],
        ),
        spec(
            "Gyan.FFmpeg",
            "FFmpeg",
            "Media",
            "Open-source audio/video transcoder & hardware encoder (required by Creator Studio)",
            false,
            &["ffmpeg"],
            &["ffmpeg.exe"],
            &[
                r"%ProgramFiles%\FFmpeg\bin\ffmpeg.exe",
                r"%USERPROFILE%\scoop\shims\ffmpeg.exe",
            ],
        ),
        spec(
            "GIMP.GIMP",
            "GIMP",
            "Media",
            "GNU Image Manipulation Program",
            false,
            &["gimp"],
            &["gimp-2.10.exe", "gimp-3.exe"],
            &[],
        ),
        spec(
            "Audacity.Audacity",
            "Audacity",
            "Media",
            "Multi-track audio editor and recorder",
            false,
            &["audacity"],
            &["Audacity.exe"],
            &[r"%ProgramFiles%\Audacity\Audacity.exe"],
        ),
        spec(
            "HandBrake.HandBrake",
            "HandBrake",
            "Media",
            "Open-source video transcoder",
            false,
            &["handbrake"],
            &["HandBrake.exe"],
            &[r"%ProgramFiles%\HandBrake\HandBrake.exe"],
        ),
        spec(
            "dotPDN.PaintDotNet",
            "Paint.NET",
            "Media",
            "Fast lightweight image & layer editor",
            false,
            &["paint.net"],
            &["paintdotnet.exe"],
            &[r"%ProgramFiles%\paint.net\paintdotnet.exe"],
        ),
        spec(
            "Spotify.Spotify",
            "Spotify",
            "Media",
            "Music & podcast streaming desktop app",
            false,
            &["spotify"],
            &["Spotify.exe"],
            &[r"%APPDATA%\Spotify\Spotify.exe"],
        ),
        spec(
            "KDE.Kdenlive",
            "Kdenlive",
            "Media",
            "Open-source multi-track non-linear video editor",
            false,
            &["kdenlive"],
            &["kdenlive.exe"],
            &[r"%ProgramFiles%\kdenlive\bin\kdenlive.exe"],
        ),
        spec(
            "Meltytech.Shotcut",
            "Shotcut",
            "Media",
            "Free open-source cross-platform video editor",
            false,
            &["shotcut"],
            &["shotcut.exe"],
            &[r"%ProgramFiles%\Shotcut\shotcut.exe"],
        ),
        // Communication & Gaming
        spec(
            "Discord.Discord",
            "Discord",
            "Communication",
            "Voice, video & community chat",
            false,
            &["discord"],
            &["Update.exe", "Discord.exe"],
            &[r"%LOCALAPPDATA%\Discord\Update.exe"],
        ),
        spec(
            "SlackTechnologies.Slack",
            "Slack",
            "Communication",
            "Team messaging and workspace hub",
            false,
            &["slack"],
            &["slack.exe"],
            &[r"%LOCALAPPDATA%\slack\slack.exe"],
        ),
        spec(
            "Telegram.TelegramDesktop",
            "Telegram Desktop",
            "Communication",
            "Fast cloud-synced desktop messaging client",
            false,
            &["telegram desktop", "telegram"],
            &["Telegram.exe"],
            &[r"%APPDATA%\Telegram Desktop\Telegram.exe"],
        ),
        spec(
            "OpenWhisperSystems.Signal",
            "Signal",
            "Communication",
            "End-to-end encrypted private messaging client",
            false,
            &["signal"],
            &["Signal.exe"],
            &[r"%LOCALAPPDATA%\Programs\signal-desktop\Signal.exe"],
        ),
        spec(
            "Valve.Steam",
            "Steam",
            "Gaming",
            "PC gaming store and library launcher",
            false,
            &["steam"],
            &["steam.exe"],
            &[r"%ProgramFiles(x86)%\Steam\steam.exe"],
        ),
        spec(
            "EpicGames.EpicGamesLauncher",
            "Epic Games Launcher",
            "Gaming",
            "Epic Games store & Unreal Engine hub",
            false,
            &["epic games launcher"],
            &["EpicGamesLauncher.exe"],
            &[
                r"%ProgramFiles(x86)%\Epic Games\Launcher\Portal\Binaries\Win64\EpicGamesLauncher.exe",
            ],
        ),
        spec(
            "Playnite.Playnite",
            "Playnite",
            "Gaming",
            "Unified open-source game library manager",
            false,
            &["playnite"],
            &["Playnite.DesktopApp.exe"],
            &[r"%LOCALAPPDATA%\Playnite\Playnite.DesktopApp.exe"],
        ),
        spec(
            "AntiMicroX.antimicrox",
            "AntiMicroX",
            "Gaming",
            "Open-source gamepad-to-keyboard & mouse mapper (Minecraft & non-controller games)",
            false,
            &["antimicrox"],
            &["antimicrox.exe"],
            &[
                r"%ProgramFiles%\AntiMicroX\bin\antimicrox.exe",
                r"%ProgramFiles%\AntiMicroX\antimicrox.exe",
                r"%ProgramFiles(x86)%\AntiMicroX\bin\antimicrox.exe",
                r"%ProgramFiles(x86)%\AntiMicroX\antimicrox.exe",
                r"%LocalAppData%\Programs\AntiMicroX\bin\antimicrox.exe",
                r"%LocalAppData%\Programs\AntiMicroX\antimicrox.exe",
            ],
        ),
        spec(
            "GOG.Galaxy",
            "GOG Galaxy",
            "Gaming",
            "DRM-free PC game store & library launcher",
            false,
            &["gog galaxy"],
            &["GalaxyClient.exe"],
            &[r"%ProgramFiles(x86)%\GOG Galaxy\GalaxyClient.exe"],
        ),
        spec(
            "ElectronicArts.EADesktop",
            "EA App",
            "Gaming",
            "Electronic Arts PC game launcher & storefront",
            false,
            &["ea app", "ea desktop"],
            &["EADesktop.exe"],
            &[r"%ProgramFiles%\Electronic Arts\EA Desktop\EA Desktop\EADesktop.exe"],
        ),
        spec(
            "Ubisoft.Connect",
            "Ubisoft Connect",
            "Gaming",
            "Ubisoft PC game launcher & library client",
            false,
            &["ubisoft connect"],
            &["UbisoftConnect.exe"],
            &[r"%ProgramFiles(x86)%\Ubisoft\Ubisoft Game Launcher\UbisoftConnect.exe"],
        ),
        spec(
            "PrismLauncher.PrismLauncher",
            "Prism Launcher",
            "Gaming",
            "Open-source Minecraft instance & modpack manager",
            false,
            &["prism launcher"],
            &["prismlauncher.exe"],
            &[
                r"%LOCALAPPDATA%\Programs\PrismLauncher\prismlauncher.exe",
                r"%ProgramFiles%\PrismLauncher\prismlauncher.exe",
            ],
        ),
        spec(
            "Wagnardsoft.DisplayDriverUninstaller",
            "Display Driver Uninstaller (DDU)",
            "Gaming",
            "Clean NVIDIA, AMD & Intel GPU driver removal utility",
            false,
            &["display driver uninstaller"],
            &["Display Driver Uninstaller.exe"],
            &[],
        ),
        spec(
            "Libretro.RetroArch",
            "RetroArch",
            "Gaming",
            "Open-source multi-system retro game emulation frontend",
            false,
            &["retroarch"],
            &["retroarch.exe"],
            &[
                r"%APPDATA%\RetroArch\retroarch.exe",
                r"%ProgramFiles%\RetroArch\retroarch.exe",
            ],
        ),
    ]
}

pub fn catalog() -> Vec<CatalogApp> {
    let installed_list = installed_apps::list();
    let path_dirs: Vec<PathBuf> = env::var_os("PATH")
        .map(|p| env::split_paths(&p).filter(|d| d.is_dir()).collect())
        .unwrap_or_default();
    let specs = catalog_specs();

    let mut items: Vec<CatalogApp> = specs
        .into_iter()
        .map(|s| {
            let resolve = |match_names: &[&str], launch_bins: &[&str], known_paths: &[&str]| {
                let matched = installed_list.iter().find(|inst| {
                    let low = inst.name.to_ascii_lowercase();
                    names_match(match_names, &low)
                });
                let known_hit = known_paths.iter().find_map(|tpl| expand_known_path(tpl));
                let path_hit = if !launch_bins.is_empty() {
                    launch_bins.iter().find_map(|b| find_in_path(b, &path_dirs))
                } else {
                    None
                };
                let installed = matched.is_some() || known_hit.is_some() || path_hit.is_some();
                let installed_version =
                    matched.map(|m| m.version.clone()).filter(|v| !v.is_empty());
                let installed_app_id = matched.map(|m| m.id.clone());
                let install_loc = matched.map(|m| m.install_location.as_str()).unwrap_or("");
                let launch_target = if !install_loc.is_empty() {
                    find_exe_in_dir(install_loc, launch_bins)
                        .or_else(|| known_hit.clone())
                        .or_else(|| path_hit.clone())
                        .map(|p| p.to_string_lossy().into_owned())
                } else {
                    known_hit
                        .or(path_hit)
                        .map(|p| p.to_string_lossy().into_owned())
                };
                (
                    installed,
                    installed_version,
                    installed_app_id,
                    launch_target,
                )
            };

            let versions: Vec<CatalogVersion> = s
                .versions
                .iter()
                .map(|v| {
                    let (installed, installed_version, installed_app_id, launch_target) =
                        resolve(v.match_names, v.launch_bins, v.known_paths);
                    CatalogVersion {
                        id: v.id,
                        label: v.label,
                        installed,
                        installed_version,
                        installed_app_id,
                        launch_target,
                    }
                })
                .collect();

            let (installed, installed_version, installed_app_id, launch_target) =
                if let Some(first_inst) = versions.iter().find(|v| v.installed) {
                    (
                        true,
                        first_inst.installed_version.clone(),
                        first_inst.installed_app_id.clone(),
                        first_inst.launch_target.clone(),
                    )
                } else if let Some(first) = versions.first() {
                    (
                        first.installed,
                        first.installed_version.clone(),
                        first.installed_app_id.clone(),
                        first.launch_target.clone(),
                    )
                } else {
                    let _ = find_spec_launch_target;
                    resolve(s.match_names, s.launch_bins, s.known_paths)
                };

            CatalogApp {
                id: s.id,
                name: s.name,
                category: s.category,
                description: s.description,
                essential: s.essential,
                installed,
                installed_version,
                installed_app_id,
                launch_target,
                versions,
            }
        })
        .collect();
    items.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
    });
    items
}

pub fn parse_winget_export_json(raw: &str) -> Vec<BundlePackage> {
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct WgPkg {
        package_identifier: String,
        #[serde(default)]
        version: String,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct WgSource {
        #[serde(default)]
        packages: Vec<WgPkg>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct WgExport {
        #[serde(default)]
        sources: Vec<WgSource>,
    }

    let Ok(parsed) = serde_json::from_str::<WgExport>(raw) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for src in parsed.sources {
        for pkg in src.packages {
            let id = pkg.package_identifier.trim();
            if id.is_empty() || !seen.insert(id.to_ascii_lowercase()) {
                continue;
            }
            let name = id.rsplit('.').next().unwrap_or(id).to_owned();
            out.push(BundlePackage {
                id: id.to_owned(),
                name,
                manager: "winget".into(),
                version: pkg.version.trim().to_owned(),
            });
        }
    }
    out
}

pub fn export_bundle() -> Result<PackageBundle, String> {
    let mut packages = Vec::new();
    let mut seen = std::collections::HashSet::new();

    let tmp_path = std::env::temp_dir().join(format!(
        "corewatch-winget-export-{}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&tmp_path);
    if let Ok(out) = Command::new("winget")
        .args([
            "export",
            "-o",
            &tmp_path.to_string_lossy(),
            "--accept-source-agreements",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        && out.status.success()
        && let Ok(raw) = std::fs::read_to_string(&tmp_path)
    {
        for pkg in parse_winget_export_json(&raw) {
            let key = format!("{}|{}", pkg.manager, pkg.id.to_ascii_lowercase());
            if seen.insert(key) {
                packages.push(pkg);
            }
        }
    }
    let _ = std::fs::remove_file(&tmp_path);

    for app in crate::installed_apps::list() {
        let mgr = app.source.to_ascii_lowercase();
        if mgr != "scoop" && mgr != "chocolatey" {
            continue;
        }
        let manager = if mgr == "chocolatey" {
            "choco".to_owned()
        } else {
            "scoop".to_owned()
        };
        let id = if manager == "choco" {
            app.choco_package
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .or_else(|| app.id.split_once('|').map(|(_, k)| k))
                .unwrap_or(app.name.as_str())
                .trim()
        } else {
            app.id
                .split_once('|')
                .map_or(app.name.as_str(), |(_, k)| k)
                .trim()
        };
        if id.is_empty() {
            continue;
        }
        let key = format!("{manager}|{}", id.to_ascii_lowercase());
        if seen.insert(key) {
            packages.push(BundlePackage {
                id: id.to_owned(),
                name: app.name,
                manager,
                version: app.version,
            });
        }
    }

    if packages.is_empty() {
        return Err("No WinGet, Scoop, or Chocolatey packages were found to export.".into());
    }

    packages.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
    });
    let exported_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let device = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Windows-PC".into());
    Ok(PackageBundle {
        schema: "corewatch-bundle-v1".into(),
        exported_at,
        device,
        packages,
    })
}

pub fn launch_app(target: &str) -> Result<String, String> {
    let clean = target.trim();
    if clean.is_empty() {
        return Err("No executable path available for this application.".into());
    }
    let path = Path::new(clean);
    if !path.is_file() {
        return Err(format!("Executable not found: {clean}"));
    }
    // Discord's Update.exe needs --processStart Discord.exe
    if path
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("Update.exe"))
        && clean.to_ascii_lowercase().contains("discord")
    {
        Command::new(path)
            .args(["--processStart", "Discord.exe"])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("Failed to launch Discord: {e}"))?;
        return Ok("Launched Discord.".into());
    }
    dashboard_actions::shell_open(clean, None, false)?;
    let label = path
        .file_stem()
        .and_then(|n| n.to_str())
        .unwrap_or("application");
    Ok(format!("Launched {label}."))
}

fn valid_pkg_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && !id.starts_with('-')
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'))
}

pub fn parse_search_output(stdout: &str) -> Vec<SearchResult> {
    let cleaned = strip_ansi_and_progress(stdout);
    let lines: Vec<&str> = cleaned
        .lines()
        .map(|l| l.rsplit('\r').next().unwrap_or(l))
        .collect();
    let Some(sep) = lines
        .iter()
        .position(|l| l.trim().len() >= 10 && l.trim().chars().all(|c| c == '-'))
    else {
        return Vec::new();
    };
    let mut results = Vec::new();
    for line in lines.iter().skip(sep + 1).take(50) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let cols = split_columns(trimmed);
        if cols.len() >= 3 {
            results.push(SearchResult {
                name: cols[0].to_owned(),
                id: cols[1].to_owned(),
                version: cols[2].to_owned(),
                source: cols.get(3).copied().unwrap_or("winget").to_owned(),
            });
        }
    }
    results
}

fn split_columns(line: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b' ' {
            let mut j = i;
            while j < bytes.len() && bytes[j] == b' ' {
                j += 1;
            }
            if j - i >= 2 {
                let piece = line[start..i].trim();
                if !piece.is_empty() {
                    out.push(piece);
                }
                start = j;
            }
            i = j;
        } else {
            i += 1;
        }
    }
    let tail = line[start..].trim();
    if !tail.is_empty() {
        out.push(tail);
    }
    out
}

fn scoop_executable() -> PathBuf {
    env::var("USERPROFILE")
        .map(|p| PathBuf::from(p).join(r"scoop\shims\scoop.cmd"))
        .ok()
        .filter(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from("scoop.cmd"))
}

pub(crate) fn winget_executable() -> PathBuf {
    if let Ok(path_var) = env::var("PATH") {
        for dir in env::split_paths(&path_var) {
            let cand = dir.join("winget.exe");
            if cand.is_file() {
                return cand;
            }
        }
    }
    env::var("LOCALAPPDATA")
        .map(|p| PathBuf::from(p).join(r"Microsoft\WindowsApps\winget.exe"))
        .ok()
        .filter(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from("winget.exe"))
}

pub(crate) fn choco_executable() -> PathBuf {
    if let Ok(path_var) = env::var("PATH") {
        for dir in env::split_paths(&path_var) {
            let cand = dir.join("choco.exe");
            if cand.is_file() {
                return cand;
            }
        }
    }
    env::var("ProgramData")
        .map(|p| PathBuf::from(p).join(r"chocolatey\bin\choco.exe"))
        .ok()
        .filter(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from("choco.exe"))
}

fn probe_manager_version(program: &Path, arg: &str) -> Option<String> {
    let out = Command::new(program)
        .arg(arg)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = strip_ansi_and_progress(&String::from_utf8_lossy(&out.stdout));
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
        .to_owned();
    Some(line)
}

pub fn package_managers() -> Vec<PackageManagerInfo> {
    let winget_path = winget_executable();
    let winget = probe_manager_version(&winget_path, "--version")
        .or_else(|| winget_path.is_file().then(|| "Installed".into()));
    let choco_path = choco_executable();
    let choco = probe_manager_version(&choco_path, "--version")
        .or_else(|| choco_path.is_file().then(|| "Installed".into()));
    let scoop_path = scoop_executable();
    let scoop = installed_apps::run_scoop_via_win_powershell(&["--version"])
        .ok()
        .filter(|out| out.status.success())
        .map(|out| {
            let text = strip_ansi_and_progress(&String::from_utf8_lossy(&out.stdout));
            text.lines()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .unwrap_or("")
                .to_owned()
        })
        .filter(|s| !s.is_empty())
        .or_else(|| scoop_path.is_file().then(|| "Installed".into()));
    vec![
        PackageManagerInfo {
            id: "winget",
            name: "WinGet",
            available: winget.is_some(),
            version: winget,
        },
        PackageManagerInfo {
            id: "choco",
            name: "Chocolatey",
            available: choco.is_some(),
            version: choco,
        },
        PackageManagerInfo {
            id: "scoop",
            name: "Scoop",
            available: scoop.is_some(),
            version: scoop,
        },
    ]
}

pub fn install_manager(manager: &str) -> Result<String, String> {
    let ps = crate::network::system_directory()
        .map(|d| d.join(r"WindowsPowerShell\v1.0\powershell.exe"))
        .ok()
        .filter(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from("powershell.exe"));

    match manager.trim().to_ascii_lowercase().as_str() {
        "scoop" => {
            let script = if crate::native::elevated() {
                "$p = Join-Path $env:TEMP 'cw-install-scoop.ps1'; \
                 Invoke-RestMethod -Uri 'https://get.scoop.sh' -OutFile $p; \
                 & $p -RunAsAdmin; \
                 Remove-Item -LiteralPath $p -Force -ErrorAction SilentlyContinue"
            } else {
                "Set-ExecutionPolicy -ExecutionPolicy RemoteSigned -Scope CurrentUser -Force; \
                 Invoke-RestMethod -Uri 'https://get.scoop.sh' | Invoke-Expression"
            };
            let out = Command::new(&ps)
                .args([
                    "-NoProfile",
                    "-ExecutionPolicy",
                    "Bypass",
                    "-Command",
                    script,
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map_err(|e| format!("Failed launching PowerShell to install Scoop: {e}"))?;
            let log = format!(
                "{}\n{}",
                strip_ansi_and_progress(&String::from_utf8_lossy(&out.stdout)),
                strip_ansi_and_progress(&String::from_utf8_lossy(&out.stderr))
            )
            .trim()
            .to_owned();
            let scoop_path = scoop_executable();
            if out.status.success() || scoop_path.is_file() {
                Ok(format!(
                    "Installed Scoop cleanly.\n{}",
                    if log.is_empty() {
                        "Scoop shim verified.".into()
                    } else {
                        log
                    }
                ))
            } else {
                Err(format!(
                    "Scoop installation failed ({}):\n{}",
                    out.status,
                    if log.is_empty() {
                        "Check internet access and PowerShell execution policy.".into()
                    } else {
                        log
                    }
                ))
            }
        }
        "choco" | "chocolatey" => {
            crate::system_controls::require_admin()?;
            let script = "[System.Net.ServicePointManager]::SecurityProtocol = [System.Net.ServicePointManager]::SecurityProtocol -bor 3072; \
                          iex ((New-Object System.Net.WebClient).DownloadString('https://community.chocolatey.org/install.ps1'))";
            let out = Command::new(&ps)
                .args([
                    "-NoProfile",
                    "-ExecutionPolicy",
                    "Bypass",
                    "-Command",
                    script,
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map_err(|e| format!("Failed launching PowerShell to install Chocolatey: {e}"))?;
            let log = format!(
                "{}\n{}",
                strip_ansi_and_progress(&String::from_utf8_lossy(&out.stdout)),
                strip_ansi_and_progress(&String::from_utf8_lossy(&out.stderr))
            )
            .trim()
            .to_owned();
            let choco_path = choco_executable();
            if out.status.success() || choco_path.is_file() {
                Ok(format!(
                    "Installed Chocolatey cleanly.\n{}",
                    if log.is_empty() {
                        "choco.exe verified.".into()
                    } else {
                        log
                    }
                ))
            } else {
                Err(format!(
                    "Chocolatey installation failed ({}):\n{}",
                    out.status,
                    if log.is_empty() {
                        "Check internet access and Administrator privileges.".into()
                    } else {
                        log
                    }
                ))
            }
        }
        "winget" => {
            let script = "$bundle = Join-Path $env:TEMP 'Microsoft.DesktopAppInstaller.msixbundle'; \
                          try { Invoke-WebRequest -Uri 'https://aka.ms/getwinget' -OutFile $bundle -UseBasicParsing; \
                          Add-AppxPackage -Path $bundle; \
                          Remove-Item -LiteralPath $bundle -Force -ErrorAction SilentlyContinue } \
                          catch { if (Get-Command Repair-WinGetPackageManager -ErrorAction SilentlyContinue) { Repair-WinGetPackageManager -Force } else { throw } }";
            let out = Command::new(&ps)
                .args([
                    "-NoProfile",
                    "-ExecutionPolicy",
                    "Bypass",
                    "-Command",
                    script,
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map_err(|e| format!("Failed launching PowerShell to install WinGet: {e}"))?;
            let log = format!(
                "{}\n{}",
                strip_ansi_and_progress(&String::from_utf8_lossy(&out.stdout)),
                strip_ansi_and_progress(&String::from_utf8_lossy(&out.stderr))
            )
            .trim()
            .to_owned();
            let winget_path = winget_executable();
            if out.status.success() || winget_path.is_file() {
                Ok(format!(
                    "Installed WinGet (App Installer) cleanly.\n{}",
                    if log.is_empty() {
                        "winget.exe verified.".into()
                    } else {
                        log
                    }
                ))
            } else {
                Err(format!(
                    "WinGet installation failed ({}):\n{}",
                    out.status,
                    if log.is_empty() {
                        "Install 'App Installer' from Microsoft Store or check internet access."
                            .into()
                    } else {
                        log
                    }
                ))
            }
        }
        other => Err(format!("Unsupported package manager: {other}")),
    }
}

fn search_single_manager(q: &str, mgr: &str) -> Result<Vec<SearchResult>, String> {
    match mgr {
        "choco" => {
            let out = Command::new(choco_executable())
                .args(["search", q, "--limit-output"])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map_err(|e| format!("Chocolatey search failed: {e}"))?;
            let stdout = String::from_utf8_lossy(&out.stdout);
            let results = stdout
                .lines()
                .filter_map(|line| {
                    let (id, ver) = line.trim().split_once('|')?;
                    Some(SearchResult {
                        name: id.trim().to_owned(),
                        id: id.trim().to_owned(),
                        version: ver.trim().to_owned(),
                        source: "choco".into(),
                    })
                })
                .take(50)
                .collect();
            Ok(results)
        }
        "scoop" => {
            let out = installed_apps::run_scoop_via_win_powershell(&["search", q])
                .map_err(|e| format!("Scoop search failed: {e}"))?;
            let cleaned = strip_ansi_and_progress(&String::from_utf8_lossy(&out.stdout));
            let mut results = Vec::new();
            for line in cleaned.lines() {
                let t = line.trim();
                if t.is_empty()
                    || t.starts_with("Name")
                    || t.starts_with("---")
                    || t.starts_with("Results")
                    || t.ends_with("bucket:")
                {
                    continue;
                }
                let cols = split_columns(t);
                if cols.len() >= 2 && valid_pkg_id(cols[0]) {
                    results.push(SearchResult {
                        name: cols[0].to_owned(),
                        id: cols[0].to_owned(),
                        version: cols[1].to_owned(),
                        source: "scoop".into(),
                    });
                }
                if results.len() >= 50 {
                    break;
                }
            }
            Ok(results)
        }
        _ => {
            let out = Command::new(winget_executable())
                .args([
                    "search",
                    q,
                    "--source",
                    "winget",
                    "--accept-source-agreements",
                    "--disable-interactivity",
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map_err(|e| format!("WinGet search failed: {e}"))?;
            let stdout = String::from_utf8_lossy(&out.stdout);
            Ok(parse_search_output(&stdout))
        }
    }
}

pub fn search(query: &str, manager: Option<&str>) -> Result<Vec<SearchResult>, String> {
    let q = query.trim();
    if q.is_empty() || q.starts_with('-') {
        return Err("Enter a valid package name to search.".into());
    }
    let mgr = manager.unwrap_or("all");
    if mgr != "all" {
        return search_single_manager(q, mgr);
    }
    let managers = package_managers();
    let mut merged = Vec::new();
    let mut last_err = None;
    for m in ["winget", "choco", "scoop"] {
        if !managers.iter().any(|info| info.id == m && info.available) {
            continue;
        }
        match search_single_manager(q, m) {
            Ok(mut rows) => merged.append(&mut rows),
            Err(e) => last_err = Some(e),
        }
    }
    if merged.is_empty()
        && let Some(err) = last_err
    {
        return Err(err);
    }
    Ok(merged)
}

fn manager_candidates(id: &str) -> (&str, Option<&'static str>, Option<&'static str>) {
    match id {
        // Dev & Terminals
        "Microsoft.VisualStudioCode" => (id, Some("vscode"), Some("extras/vscode")),
        "Git.Git" => (id, Some("git"), Some("git")),
        "Microsoft.WindowsTerminal" => (
            id,
            Some("microsoft-windows-terminal"),
            Some("extras/windows-terminal"),
        ),
        "Microsoft.PowerShell" => (id, Some("powershell-core"), Some("pwsh")),
        "Microsoft.PowerShell.Preview" => (id, Some("powershell-preview"), Some("pwsh-beta")),
        "GitHub.cli" => (id, Some("gh"), Some("gh")),
        "GitHub.GitLFS" => (id, Some("git-lfs"), Some("git-lfs")),
        "GitHub.GitHubDesktop" => (id, Some("github-desktop"), Some("extras/github-desktop")),
        "Kitware.CMake" => (id, Some("cmake"), Some("cmake")),
        "Microsoft.VisualStudio.2022.Community" => (id, Some("visualstudio2022community"), None),
        "JetBrains.Toolbox" => (
            id,
            Some("jetbrainstoolbox"),
            Some("extras/jetbrains-toolbox"),
        ),
        "Docker.DockerDesktop" => (id, Some("docker-desktop"), None),
        "Postman.Postman" => (id, Some("postman"), Some("extras/postman")),
        "DBeaver.DBeaver.Community" => (id, Some("dbeaver"), Some("extras/dbeaver")),
        "Neovim.Neovim" => (id, Some("neovim"), Some("neovim")),
        "BurntSushi.ripgrep.MSVC" => (id, Some("ripgrep"), Some("ripgrep")),
        "ajeetdsouza.zoxide" => (id, Some("zoxide"), Some("zoxide")),
        // Game Dev
        "GodotEngine.GodotEngine" => (id, Some("godot"), Some("extras/godot")),
        "GodotEngine.GodotEngine.Mono" => (id, Some("godot-mono"), Some("extras/godot-mono")),
        "GodotLauncher.Launcher" => (id, None, None),
        "OramaInteractive.Pixelorama" => (id, None, Some("extras/pixelorama")),
        "RodZill4.MaterialMaker" => (id, None, Some("extras/material-maker")),
        "Unity.UnityHub" => (id, Some("unity-hub"), Some("extras/unity-hub")),
        "Love2d.Love2d" => (id, Some("love"), Some("extras/love")),
        "GDevelop.GDevelop" => (id, Some("gdevelop"), None),
        "BlenderFoundation.Blender" => (id, Some("blender"), Some("extras/blender")),
        "JannisX11.Blockbench" => (id, Some("blockbench"), Some("extras/blockbench")),
        "KDE.Krita" => (id, Some("krita"), Some("extras/krita")),
        "Inkscape.Inkscape" => (id, Some("inkscape"), Some("extras/inkscape")),
        "Tiled.Tiled" => (id, Some("tiled"), Some("extras/tiled")),
        "deepnight.LDtk" => (id, None, Some("extras/ldtk")),
        "BaldurKarlsson.RenderDoc" => (id, Some("renderdoc"), Some("extras/renderdoc")),
        "LMMS.LMMS" => (id, Some("lmms"), Some("extras/lmms")),
        "ItchIo.Itch" => (id, Some("itch"), Some("games/itch")),
        // Runtimes
        "Rustlang.Rustup" => (id, Some("rustup.install"), Some("rustup")),
        "OpenJS.NodeJS" => (id, Some("nodejs"), Some("nodejs")),
        "OpenJS.NodeJS.LTS" => (id, Some("nodejs-lts"), Some("nodejs-lts")),
        "Python.Python.3.14" => (id, Some("python314"), Some("python")),
        "Python.Python.3.13" => (id, Some("python313"), Some("python")),
        "Python.Python.3.12" => (id, Some("python312"), Some("versions/python312")),
        "Python.Python.3.11" => (id, Some("python311"), Some("versions/python311")),
        "EclipseAdoptium.Temurin.25.JDK" => (id, Some("temurin25"), Some("java/temurin25-jdk")),
        "EclipseAdoptium.Temurin.21.JDK" => (id, Some("temurin21"), Some("java/temurin21-jdk")),
        "EclipseAdoptium.Temurin.17.JDK" => (id, Some("temurin17"), Some("java/temurin17-jdk")),
        "EclipseAdoptium.Temurin.11.JDK" => (id, Some("temurin11"), Some("java/temurin11-jdk")),
        "EclipseAdoptium.Temurin.8.JDK" => (id, Some("temurin8"), Some("java/temurin8-jdk")),
        "GoLang.Go" => (id, Some("golang"), Some("go")),
        "Microsoft.DotNet.SDK.10" => (id, Some("dotnet-10.0-sdk"), None),
        "Microsoft.DotNet.SDK.9" => (id, Some("dotnet-9.0-sdk"), Some("versions/dotnet9-sdk")),
        "Microsoft.DotNet.SDK.8" => (id, Some("dotnet-8.0-sdk"), Some("versions/dotnet8-sdk")),
        "Microsoft.VCRedist.2015+.x64" => (id, Some("vcredist140"), Some("extras/vcredist2022")),
        "Microsoft.VCRedist.2015+.x86" => (id, Some("vcredist140"), None),
        // Utilities & Drivers
        "7zip.7zip" => (id, Some("7zip"), Some("7zip")),
        "voidtools.Everything" => (id, Some("everything"), Some("extras/everything")),
        "Notepad++.Notepad++" => (id, Some("notepadplusplus"), Some("extras/notepadplusplus")),
        "ShareX.ShareX" => (id, Some("sharex"), Some("extras/sharex")),
        "Rufus.Rufus" => (id, Some("rufus"), Some("extras/rufus")),
        "namazso.PawnIO" => (id, None, None),
        "ViGEm.ViGEmBus" => (id, Some("vigembus"), None),
        "Google.PlatformTools" => (id, Some("adb"), Some("main/adb")),
        "Genymobile.scrcpy" => (id, Some("scrcpy"), Some("main/scrcpy")),
        // Security & Networking / LAN Mesh
        "Bitwarden.Bitwarden" => (id, Some("bitwarden"), Some("extras/bitwarden")),
        "KeePassXCTeam.KeePassXC" => (id, Some("keepassxc"), Some("extras/keepassxc")),
        "Tailscale.Tailscale" => (id, Some("tailscale"), Some("extras/tailscale")),
        "WireGuard.WireGuard" => (id, Some("wireguard"), None),
        "WiresharkFoundation.Wireshark" => (id, Some("wireshark"), Some("extras/wireshark")),
        "WinSCP.WinSCP" => (id, Some("winscp"), Some("extras/winscp")),
        "PuTTY.PuTTY" => (id, Some("putty"), Some("extras/putty")),
        "Deskflow.Deskflow" => (id, Some("deskflow"), Some("extras/deskflow")),
        "RustDesk.RustDesk" => (id, Some("rustdesk"), Some("extras/rustdesk")),
        "MoonlightGameStreamingProject.Moonlight" => {
            (id, Some("moonlight-qt"), Some("extras/moonlight"))
        }
        "LizardByte.Sunshine" => (id, Some("sunshine"), Some("extras/sunshine")),
        "AntiMicroX.antimicrox" => (id, Some("antimicrox"), Some("extras/antimicrox")),
        // Browsers, Media, Comms, Gaming
        "Mozilla.Firefox" => (id, Some("firefox"), Some("extras/firefox")),
        "Brave.Brave" => (id, Some("brave"), Some("extras/brave")),
        "Google.Chrome" => (id, Some("googlechrome"), Some("extras/googlechrome")),
        "Zen-Team.Zen-Browser" => (id, Some("zen-browser"), Some("extras/zen-browser")),
        "VideoLAN.VLC" => (id, Some("vlc"), Some("extras/vlc")),
        "OBSProject.OBSStudio" => (id, Some("obs-studio"), Some("extras/obs-studio")),
        "Gyan.FFmpeg" => (id, Some("ffmpeg"), Some("main/ffmpeg")),
        "GIMP.GIMP" => (id, Some("gimp"), Some("extras/gimp")),
        "Audacity.Audacity" => (id, Some("audacity"), Some("extras/audacity")),
        "HandBrake.HandBrake" => (id, Some("handbrake"), Some("extras/handbrake")),
        "dotPDN.PaintDotNet" => (id, Some("paint.net"), Some("extras/paint.net")),
        "Discord.Discord" => (id, Some("discord"), Some("extras/discord")),
        "SlackTechnologies.Slack" => (id, Some("slack"), Some("extras/slack")),
        "Valve.Steam" => (id, Some("steam"), Some("games/steam")),
        "EpicGames.EpicGamesLauncher" => (
            id,
            Some("epicgameslauncher"),
            Some("games/epic-games-launcher"),
        ),
        "Playnite.Playnite" => (id, Some("playnite"), Some("games/playnite")),
        "JRSoftware.InnoSetup" => (id, Some("innosetup"), Some("extras/innosetup")),
        "Obsidian.Obsidian" => (id, Some("obsidian"), Some("extras/obsidian")),
        "Bruno.Bruno" => (id, Some("bruno"), Some("extras/bruno")),
        "SublimeHQ.SublimeText.4" => (id, Some("sublimetext4"), Some("extras/sublime-text")),
        "sharkdp.fd" => (id, Some("fd"), Some("main/fd")),
        "junegunn.fzf" => (id, Some("fzf"), Some("main/fzf")),
        "sharkdp.bat" => (id, Some("bat"), Some("main/bat")),
        "TheDocumentFoundation.LibreOffice" => (id, Some("libreoffice-fresh"), Some("extras/libreoffice")),
        "SumatraPDF.SumatraPDF" => (id, Some("sumatrapdf"), Some("extras/sumatrapdf")),
        "LocalSend.LocalSend" => (id, Some("localsend"), Some("extras/localsend")),
        "Ventoy.Ventoy" => (id, Some("ventoy"), Some("extras/ventoy")),
        "File-New-Project.EarTrumpet" => (id, Some("eartrumpet"), None),
        "AutoHotkey.AutoHotkey" => (id, Some("autohotkey"), Some("extras/autohotkey")),
        "qBittorrent.qBittorrent" => (id, Some("qbittorrent"), Some("extras/qbittorrent")),
        "Spotify.Spotify" => (id, Some("spotify"), Some("extras/spotify")),
        "KDE.Kdenlive" => (id, Some("kdenlive"), Some("extras/kdenlive")),
        "Meltytech.Shotcut" => (id, Some("shotcut"), Some("extras/shotcut")),
        "Telegram.TelegramDesktop" => (id, Some("telegram"), Some("extras/telegram")),
        "OpenWhisperSystems.Signal" => (id, Some("signal"), Some("extras/signal")),
        "GOG.Galaxy" => (id, Some("goggalaxy"), None),
        "PrismLauncher.PrismLauncher" => (id, Some("prismlauncher"), Some("games/prismlauncher")),
        "Wagnardsoft.DisplayDriverUninstaller" => (id, Some("ddu"), Some("extras/ddu")),
        "Libretro.RetroArch" => (id, Some("retroarch"), Some("games/retroarch")),
        _ => (id, None, None),
    }
}

pub(crate) fn choco_pkg_matches_display_name(choco_pkg: &str, display_name: &str) -> bool {
    let pkg_low = choco_pkg.trim().to_ascii_lowercase();
    let disp_low = display_name.trim().to_ascii_lowercase();
    if pkg_low.is_empty() || disp_low.is_empty() {
        return false;
    }
    let pkg_base = [
        ".install",
        ".portable",
        ".commandline",
        ".app",
        ".installer",
    ]
    .iter()
    .find_map(|suffix| pkg_low.strip_suffix(suffix))
    .filter(|base| !base.is_empty())
    .unwrap_or(&pkg_low);

    let matches_choco_id = |id: &str| {
        let (_, choco_opt, _) = manager_candidates(id);
        choco_opt.is_some_and(|cid| {
            cid.eq_ignore_ascii_case(&pkg_low) || cid.eq_ignore_ascii_case(pkg_base)
        })
    };

    for spec in catalog_specs() {
        if !spec.versions.is_empty() {
            for v in spec.versions {
                if matches_choco_id(v.id) && names_match(v.match_names, &disp_low) {
                    return true;
                }
            }
        } else if matches_choco_id(spec.id) && names_match(spec.match_names, &disp_low) {
            return true;
        }
    }
    false
}

fn scoop_bucket_installed(pkg: &str) -> bool {
    let Some((bucket, _)) = pkg.split_once('/') else {
        return true;
    };
    let user_has = std::env::var("USERPROFILE")
        .ok()
        .map(|u| PathBuf::from(u).join("scoop").join("buckets").join(bucket))
        .is_some_and(|p| p.is_dir());
    let global_has = std::env::var("ProgramData")
        .ok()
        .map(|g| PathBuf::from(g).join("scoop").join("buckets").join(bucket))
        .is_some_and(|p| p.is_dir());
    user_has || global_has
}

fn scoop_app_dir_exists(short: &str) -> bool {
    let user_has = std::env::var("USERPROFILE")
        .ok()
        .map(|u| PathBuf::from(u).join("scoop").join("apps").join(short))
        .is_some_and(|p| p.exists());
    let global_has = std::env::var("ProgramData")
        .ok()
        .map(|g| PathBuf::from(g).join("scoop").join("apps").join(short))
        .is_some_and(|p| p.exists());
    user_has || global_has
}

fn run_single_manager_install(mgr: &str, pkg_id: &str) -> std::io::Result<std::process::Output> {
    match mgr {
        "choco" => Command::new(choco_executable())
            .args(["install", pkg_id, "-y", "--no-progress"])
            .creation_flags(CREATE_NO_WINDOW)
            .output(),
        "scoop" => installed_apps::run_scoop_via_win_powershell(&["install", pkg_id]),
        _ => Command::new(winget_executable())
            .args([
                "install",
                "--id",
                pkg_id,
                "--exact",
                "--source",
                "winget",
                "--accept-package-agreements",
                "--accept-source-agreements",
                "--disable-interactivity",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output(),
    }
}

pub(crate) fn scoop_output_failed(combined: &str) -> bool {
    let low = combined.to_ascii_lowercase();
    low.contains("couldn't find manifest")
        || low.contains("could not find manifest")
        || low.contains("no manifest")
        || low.contains("not installed")
        || low.contains("doesn't exist")
        || low.contains("cannot find")
        || low.contains("still running")
        || low.contains("aborting")
        || low.contains("failed")
        || low.contains("error")
}

fn verify_manager_install(mgr: &str, pkg_id: &str, code: Option<i32>, combined: &str) -> bool {
    let low = combined.to_ascii_lowercase();
    match mgr {
        "scoop" => {
            let short = pkg_id.rsplit('/').next().unwrap_or(pkg_id);
            code == Some(0) && !scoop_output_failed(combined) && scoop_app_dir_exists(short)
        }
        "choco" => {
            matches!(code, Some(0) | Some(3010) | Some(1641))
                && !low.contains("0/1 packages")
                && !low.contains("not installed")
        }
        _ => {
            // 0 = OK, 3010 = reboot required, -1978335189 (0x8A15002B) = already installed
            matches!(code, Some(0) | Some(3010) | Some(-1_978_335_189))
                && !low.contains("no package found")
                && !low.contains("no applicable installer")
        }
    }
}

fn ordered_install_candidates(
    raw_id: &str,
    has_wg: bool,
    has_choco: bool,
    has_scoop: bool,
    has_scoop_bucket: impl Fn(&str) -> bool,
) -> Vec<(&'static str, String)> {
    let (wg_id, choco_opt, scoop_opt) = manager_candidates(raw_id);
    let short_fallback = raw_id
        .rsplit('.')
        .next()
        .unwrap_or(raw_id)
        .to_ascii_lowercase();

    let mut candidates: Vec<(&'static str, String)> = Vec::new();
    if has_wg {
        candidates.push(("winget", wg_id.to_owned()));
    }
    if has_choco {
        if let Some(cid) = choco_opt {
            candidates.push(("choco", cid.to_owned()));
        } else if !has_wg {
            candidates.push(("choco", short_fallback.clone()));
        }
    }
    if has_scoop {
        if let Some(sid) = scoop_opt
            && has_scoop_bucket(sid)
        {
            candidates.push(("scoop", sid.to_owned()));
        } else if !has_wg && !has_choco {
            candidates.push(("scoop", short_fallback));
        }
    }
    if candidates.is_empty() {
        candidates.push(("winget", wg_id.to_owned()));
    }
    candidates
}

fn smart_install_one(raw_id: &str, log_lines: &mut Vec<String>) -> bool {
    let managers = package_managers();
    let has_wg = managers.iter().any(|m| m.id == "winget" && m.available);
    let has_choco = managers.iter().any(|m| m.id == "choco" && m.available);
    let has_scoop = managers.iter().any(|m| m.id == "scoop" && m.available);

    let candidates =
        ordered_install_candidates(raw_id, has_wg, has_choco, has_scoop, scoop_bucket_installed);

    for (mgr, pkg_id) in candidates {
        match run_single_manager_install(mgr, &pkg_id) {
            Ok(res) => {
                let stdout_clean = strip_ansi_and_progress(&String::from_utf8_lossy(&res.stdout));
                let stderr_clean = strip_ansi_and_progress(&String::from_utf8_lossy(&res.stderr));
                let combined = format!("{stdout_clean}\n{stderr_clean}");
                if verify_manager_install(mgr, &pkg_id, res.status.code(), &combined) {
                    let tail = stdout_clean
                        .lines()
                        .map(str::trim)
                        .rfind(|l| !l.is_empty())
                        .unwrap_or("Done");
                    log_lines.push(format!("[OK] Installed {pkg_id} via {mgr}: {tail}"));
                    return true;
                }
                let detail = combined
                    .lines()
                    .map(str::trim)
                    .rfind(|l| !l.is_empty())
                    .unwrap_or("Install command failed")
                    .to_owned();
                log_lines.push(format!(
                    "[TRY {mgr}] {pkg_id} failed ({}): {detail}",
                    res.status
                ));
            }
            Err(e) => {
                log_lines.push(format!("[ERR {mgr}] {pkg_id}: {e}"));
            }
        }
    }
    false
}

pub fn install_curated_app_smart(catalog_id: &str) -> Result<String, String> {
    install_batch(&[catalog_id.to_owned()], Some("auto"))
}

pub fn install_batch(ids: &[String], manager: Option<&str>) -> Result<String, String> {
    if ids.is_empty() {
        return Err("Select at least one package to install.".into());
    }
    let mgr = manager.unwrap_or("auto");
    let mut log_lines = Vec::new();
    let mut succeeded = 0usize;
    for id in ids {
        let clean = id.trim();
        if !valid_pkg_id(clean) {
            log_lines.push(format!("[SKIP] Invalid package ID: {clean}"));
            continue;
        }
        if mgr == "auto" {
            if smart_install_one(clean, &mut log_lines) {
                succeeded += 1;
            }
            continue;
        }
        let out = run_single_manager_install(mgr, clean);
        match out {
            Ok(res) if res.status.success() => {
                succeeded += 1;
                let stdout_clean = strip_ansi_and_progress(&String::from_utf8_lossy(&res.stdout));
                let tail = stdout_clean
                    .lines()
                    .map(str::trim)
                    .rfind(|l| !l.is_empty())
                    .unwrap_or("Done");
                log_lines.push(format!("[OK] Installed {clean} via {mgr}: {tail}"));
            }
            Ok(res) => {
                let stdout_clean = strip_ansi_and_progress(&String::from_utf8_lossy(&res.stdout));
                let stderr_clean = strip_ansi_and_progress(&String::from_utf8_lossy(&res.stderr));
                let combined = format!("{stdout_clean}\n{stderr_clean}");
                let detail = combined
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .rev()
                    .take(4)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect::<Vec<_>>()
                    .join(" | ");
                log_lines.push(format!("[FAIL] {clean} ({}): {detail}", res.status));
            }
            Err(e) => {
                log_lines.push(format!("[ERR] {clean}: {e}"));
            }
        }
    }
    if succeeded == 0 {
        return Err(format!(
            "Batch install failed ({mgr}): 0/{} succeeded.\n{}",
            ids.len(),
            log_lines.join("\n")
        ));
    }
    Ok(format!(
        "Batch complete ({mgr}): {succeeded}/{} succeeded.\n{}",
        ids.len(),
        log_lines.join("\n")
    ))
}

pub fn uninstall_app(id: &str, installed_app_id: Option<&str>) -> Result<String, String> {
    let clean = id.trim();
    if !valid_pkg_id(clean) {
        return Err("Invalid package ID.".into());
    }
    if let Some(app_id) = installed_app_id.map(str::trim).filter(|s| !s.is_empty())
        && let Some(entry) = installed_apps::list().into_iter().find(|a| a.id == app_id)
        && matches!(entry.source.as_str(), "Scoop" | "Chocolatey")
    {
        return installed_apps::execute(installed_apps::AppAction::Uninstall {
            id: app_id.to_owned(),
        });
    }
    let out = Command::new(winget_executable())
        .args([
            "uninstall",
            "--id",
            clean,
            "--exact",
            "--accept-source-agreements",
            "--disable-interactivity",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output();

    if let Ok(res) = out {
        let stdout_clean = strip_ansi_and_progress(&String::from_utf8_lossy(&res.stdout));
        let stderr_clean = strip_ansi_and_progress(&String::from_utf8_lossy(&res.stderr));
        let wg_combined = format!("{stdout_clean}\n{stderr_clean}");
        if matches!(res.status.code(), Some(0) | Some(3010))
            && !wg_combined
                .to_ascii_lowercase()
                .contains("no installed package found")
        {
            let tail = stdout_clean
                .lines()
                .map(str::trim)
                .rfind(|l| !l.is_empty())
                .unwrap_or("Uninstalled");
            return Ok(format!("[OK] Uninstalled {clean} via WinGet: {tail}"));
        }
        let (_, choco_opt, scoop_opt) = manager_candidates(clean);
        if let Some(cid) = choco_opt
            && choco_executable().is_file()
            && let Ok(ch_out) = Command::new(choco_executable())
                .args(["uninstall", cid, "-y", "-x", "--no-progress"])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
            && ch_out.status.success()
        {
            return Ok(format!("[OK] Uninstalled {clean} via Chocolatey ({cid})."));
        }
        if let Some(sid) = scoop_opt
            && scoop_executable().is_file()
        {
            let short = sid.rsplit('/').next().unwrap_or(sid);
            if scoop_app_dir_exists(short)
                && let Ok(sc_out) =
                    installed_apps::run_scoop_via_win_powershell(&["uninstall", short])
            {
                let sc_combined = format!(
                    "{}\n{}",
                    strip_ansi_and_progress(&String::from_utf8_lossy(&sc_out.stdout)),
                    strip_ansi_and_progress(&String::from_utf8_lossy(&sc_out.stderr))
                );
                if sc_out.status.success()
                    && !scoop_output_failed(&sc_combined)
                    && !scoop_app_dir_exists(short)
                {
                    return Ok(format!("[OK] Uninstalled {clean} via Scoop ({short})."));
                }
            }
        }
        if let Some(app_id) = installed_app_id.map(str::trim).filter(|s| !s.is_empty())
            && let Ok(msg) = installed_apps::execute(installed_apps::AppAction::Uninstall {
                id: app_id.to_owned(),
            })
        {
            return Ok(msg);
        }
        let detail = wg_combined
            .lines()
            .map(str::trim)
            .rfind(|l| !l.is_empty())
            .unwrap_or("WinGet uninstall failed.")
            .to_owned();
        return Err(format!("Uninstall failed for {clean}: {detail}"));
    }

    if let Some(app_id) = installed_app_id.map(str::trim).filter(|s| !s.is_empty()) {
        return installed_apps::execute(installed_apps::AppAction::Uninstall {
            id: app_id.to_owned(),
        });
    }
    Err(format!("Could not launch WinGet to uninstall {clean}."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn curated_catalog_has_unique_valid_ids_godot_gamedev_and_no_direct_competitors() {
        let items = catalog();
        let mut seen = HashSet::new();
        for item in &items {
            assert!(valid_pkg_id(item.id), "invalid WinGet id: {}", item.id);
            assert!(seen.insert(item.id), "duplicate WinGet id: {}", item.id);
            for v in &item.versions {
                assert!(valid_pkg_id(v.id), "invalid version WinGet id: {}", v.id);
            }
        }
        for expected in [
            "GodotEngine.GodotEngine",
            "GodotEngine.GodotEngine.Mono",
            "GodotLauncher.Launcher",
            "OramaInteractive.Pixelorama",
            "RodZill4.MaterialMaker",
            "Unity.UnityHub",
            "Tiled.Tiled",
            "BaldurKarlsson.RenderDoc",
            "ViGEm.ViGEmBus",
            "EclipseAdoptium.Temurin.25.JDK",
            "EclipseAdoptium.Temurin.21.JDK",
        ] {
            assert!(
                items
                    .iter()
                    .any(|c| c.id == expected || c.versions.iter().any(|v| v.id == expected)),
                "missing expected package: {expected}"
            );
        }
        for removed in [
            "Microsoft.PowerToys",
            "AntibodySoftware.WizTree",
            "CrystalDewWorld.CrystalDiskInfo",
            "OpenRGB.OpenRGB",
            "Microsoft.Sysinternals.ProcessExplorer",
            "REALiX.HWiNFO",
            "CPUID.CPU-Z",
            "TechPowerUp.GPU-Z",
        ] {
            assert!(
                !seen.contains(removed),
                "competitor should be removed: {removed}"
            );
        }
    }

    #[test]
    fn prefers_winget_then_choco_then_scoop_and_matches_choco_display_names() {
        let rd = ordered_install_candidates("RustDesk.RustDesk", true, true, true, |_| true);
        assert_eq!(
            rd,
            vec![
                ("winget", "RustDesk.RustDesk".to_owned()),
                ("choco", "rustdesk".to_owned()),
                ("scoop", "extras/rustdesk".to_owned()),
            ]
        );
        let steam = ordered_install_candidates("Valve.Steam", true, true, true, |_| true);
        assert_eq!(
            steam,
            vec![
                ("winget", "Valve.Steam".to_owned()),
                ("choco", "steam".to_owned()),
                ("scoop", "games/steam".to_owned()),
            ]
        );
        let no_wg = ordered_install_candidates("RustDesk.RustDesk", false, true, true, |_| true);
        assert_eq!(
            no_wg,
            vec![
                ("choco", "rustdesk".to_owned()),
                ("scoop", "extras/rustdesk".to_owned()),
            ]
        );
        let only_scoop =
            ordered_install_candidates("RustDesk.RustDesk", false, false, true, |_| true);
        assert_eq!(only_scoop, vec![("scoop", "extras/rustdesk".to_owned())]);

        assert!(choco_pkg_matches_display_name("rustdesk", "RustDesk"));
        assert!(choco_pkg_matches_display_name(
            "rustdesk.install",
            "RustDesk"
        ));
        assert!(choco_pkg_matches_display_name("steam", "Steam"));
        assert!(choco_pkg_matches_display_name(
            "rustup.install",
            "Rustup: the Rust toolchain installer"
        ));
        assert!(choco_pkg_matches_display_name(
            "vscode",
            "Microsoft Visual Studio Code"
        ));
        assert!(!choco_pkg_matches_display_name("git", "GitHub Desktop"));
    }

    #[test]
    fn detects_scoop_false_zero_errors() {
        assert!(scoop_output_failed(
            "Couldn't find manifest for 'deskflow' from 'extras' bucket."
        ));
        assert!(scoop_output_failed(
            "ERROR The following instances of \"pwsh\" are still running."
        ));
        assert!(!scoop_output_failed(
            "'deskflow' (1.21.0) was installed successfully!"
        ));
        assert!(verify_manager_install(
            "choco",
            "rustdesk",
            Some(0),
            "rustdesk v1.4.0 installed"
        ));
        assert!(!verify_manager_install(
            "winget",
            "Foo.Bar",
            Some(0),
            "No package found matching input criteria."
        ));
        assert!(scoop_bucket_installed("pwsh"));
    }

    #[test]
    fn parses_winget_export_json_into_bundle_packages() {
        let raw = r#"{
            "Sources": [{
                "Packages": [
                    { "PackageIdentifier": "Git.Git", "Version": "2.47.1" },
                    { "PackageIdentifier": "7zip.7zip" }
                ]
            }]
        }"#;
        let pkgs = parse_winget_export_json(raw);
        assert_eq!(pkgs.len(), 2);
        assert_eq!(pkgs[0].id, "Git.Git");
        assert_eq!(pkgs[0].manager, "winget");
        assert_eq!(pkgs[0].version, "2.47.1");
        assert_eq!(pkgs[1].id, "7zip.7zip");
        assert_eq!(pkgs[1].version, "");
    }
}
