use crate::dashboard_actions;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
use winreg::{
    RegKey,
    enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE},
};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledApp {
    pub id: String,
    pub name: String,
    pub version: String,
    pub publisher: String,
    pub install_date: String,
    pub estimated_size_kb: u64,
    pub install_location: String,
    pub uninstall_string: String,
    pub scope: String,
    pub source: String,
    pub is_system: bool,
    pub launch_target: Option<String>,
    pub uninstaller_missing: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub choco_package: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LeftoverFolder {
    pub path: String,
    pub size_bytes: u64,
    pub root_label: String,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AppAction {
    OpenFolder {
        path: String,
    },
    Uninstall {
        id: String,
    },
    UninstallTerminal {
        id: String,
    },
    RemoveStaleEntry {
        id: String,
    },
    ScanLeftovers {
        app_name: String,
        #[serde(default)]
        publisher: String,
        #[serde(default)]
        install_location: String,
    },
    RecycleLeftovers {
        paths: Vec<String>,
    },
    Launch {
        target: String,
    },
}

pub(crate) fn find_scoop_ps1() -> Option<PathBuf> {
    let user_ps1 = std::env::var("USERPROFILE")
        .ok()
        .map(|u| PathBuf::from(u).join(r"scoop\apps\scoop\current\bin\scoop.ps1"))
        .filter(|p| p.is_file());
    let global_ps1 = std::env::var("ProgramData")
        .ok()
        .map(|g| PathBuf::from(g).join(r"scoop\apps\scoop\current\bin\scoop.ps1"))
        .filter(|p| p.is_file());
    user_ps1.or(global_ps1)
}

pub(crate) fn win_powershell_exe() -> PathBuf {
    crate::network::system_directory()
        .ok()
        .map(|sys| sys.join(r"WindowsPowerShell\v1.0\powershell.exe"))
        .filter(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from("powershell.exe"))
}

pub(crate) fn run_scoop_via_win_powershell(args: &[&str]) -> std::io::Result<std::process::Output> {
    // Run scoop.ps1 with built-in Windows PowerShell 5.1 so Scoop never self-locks pwsh.exe!
    if let Some(ps1) = find_scoop_ps1() {
        return Command::new(win_powershell_exe())
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(&ps1)
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }
    let scoop = std::env::var("USERPROFILE")
        .map(|p| PathBuf::from(p).join(r"scoop\shims\scoop.cmd"))
        .ok()
        .filter(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from("scoop.cmd"));
    Command::new(scoop)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
}

fn ps_quote(raw: &str) -> String {
    format!("'{}'", raw.replace('\'', "''"))
}

fn is_launchable_exe_name(file_name: &str) -> bool {
    let low = file_name.to_ascii_lowercase();
    if !low.ends_with(".exe") {
        return false;
    }
    const BLOCKED_SUBSTRINGS: &[&str] = &[
        "unins",
        "uninstall",
        "setup",
        "msiexec",
        "rundll32",
        "maintenancetool",
        "crashpad",
        "updater",
        "elevate",
        "cmd.exe",
    ];
    !BLOCKED_SUBSTRINGS.iter().any(|b| low.contains(b))
}

fn parse_display_icon_exe(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let cleaned = trimmed.split(',').next().unwrap_or(trimmed).trim();
    let candidate = if let Some(rest) = cleaned.strip_prefix('"') {
        rest.split('"').next().unwrap_or("").trim()
    } else if let Some(idx) = cleaned.to_ascii_lowercase().find(".exe") {
        cleaned[..idx + 4].trim()
    } else {
        cleaned.split_whitespace().next().unwrap_or("").trim()
    };
    if candidate.is_empty() {
        return None;
    }
    let path = Path::new(candidate);
    let fname = path.file_name().and_then(|n| n.to_str())?;
    (is_launchable_exe_name(fname) && path.is_file()).then(|| candidate.to_owned())
}

fn infer_launch_exe(display_icon: &str, install_location: &str, name: &str) -> Option<String> {
    if let Some(target) = crate::app_installer::resolve_launch_target(None, name, install_location)
    {
        return Some(target);
    }
    if let Some(icon_exe) = parse_display_icon_exe(display_icon) {
        return Some(icon_exe);
    }
    let loc = install_location.trim();
    if loc.is_empty() {
        return None;
    }
    let dir = Path::new(loc);
    if !dir.is_dir() {
        return None;
    }
    let candidates: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(is_launchable_exe_name)
        })
        .collect();
    if candidates.len() == 1 {
        return Some(candidates[0].to_string_lossy().into_owned());
    }
    let app_tokens: Vec<String> = name
        .to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| t.len() >= 2)
        .map(str::to_owned)
        .collect();
    let mut best: Option<(usize, PathBuf)> = None;
    for cand in candidates {
        let stem = cand
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let score = app_tokens
            .iter()
            .filter(|t| stem.contains(t.as_str()))
            .count();
        if score > 0 && best.as_ref().is_none_or(|(b, _)| score > *b) {
            best = Some((score, cand));
        }
    }
    best.map(|(_, p)| p.to_string_lossy().into_owned())
}

fn infer_folder_from_cmd(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    // Strip icon resource suffix (",0", ",-101")
    let cleaned = trimmed.split(',').next().unwrap_or(trimmed).trim();
    let candidate = if let Some(rest) = cleaned.strip_prefix('"') {
        rest.split('"').next().unwrap_or("")
    } else if let Some(idx) = cleaned.to_ascii_lowercase().find(".exe") {
        &cleaned[..idx + 4]
    } else {
        cleaned.split_whitespace().next().unwrap_or("")
    };
    let lower = candidate.to_ascii_lowercase();
    if lower.is_empty() || lower.contains("msiexec") || lower.contains("rundll32") {
        return None;
    }
    let p = Path::new(candidate);
    let dir = if p.is_dir() {
        p.to_path_buf()
    } else {
        p.parent().map(Path::to_path_buf)?
    };
    let dir_lower = dir.to_string_lossy().to_ascii_lowercase();
    if dir_lower.ends_with(r"\system32")
        || dir_lower.ends_with(r"\syswow64")
        || dir_lower.ends_with(r"\windows")
    {
        return None;
    }
    dir.is_dir().then(|| dir.to_string_lossy().into_owned())
}

fn classify_system(name: &str, publisher: &str) -> bool {
    let n = name.to_ascii_lowercase();
    let p = publisher.to_ascii_lowercase();
    n.contains("redistributable")
        || n.contains("runtime")
        || n.contains("sdk")
        || n.contains("targeting pack")
        || n.contains("windows desktop")
        || n.contains("update for ")
        || n.contains("driver")
        || n.contains("kb5")
        || (p.contains("microsoft")
            && (n.contains("visual c++") || n.contains(".net") || n.contains("webview2")))
}

pub fn list() -> Vec<InstalledApp> {
    let sources = [
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
            "Machine (64-bit)",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
            "Machine (32-bit)",
        ),
        (
            HKEY_CURRENT_USER,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
            "Current User",
        ),
    ];

    let mut apps = Vec::new();
    let mut seen = HashSet::new();

    for (hive, path, scope) in sources {
        let Ok(root) = RegKey::predef(hive).open_subkey_with_flags(path, KEY_READ) else {
            continue;
        };
        for key_name in root.enum_keys().flatten() {
            let Ok(sub) = root.open_subkey_with_flags(&key_name, KEY_READ) else {
                continue;
            };
            if sub.get_value::<u32, _>("SystemComponent").ok() == Some(1) {
                continue;
            }
            let Ok(name) = sub.get_value::<String, _>("DisplayName") else {
                continue;
            };
            let name = name.trim().to_owned();
            if name.is_empty() {
                continue;
            }
            let version = sub
                .get_value::<String, _>("DisplayVersion")
                .unwrap_or_default()
                .trim()
                .to_owned();
            let dedup_key = format!("{}|{}", name.to_ascii_lowercase(), version);
            if !seen.insert(dedup_key) {
                continue;
            }
            let publisher = sub
                .get_value::<String, _>("Publisher")
                .unwrap_or_default()
                .trim()
                .to_owned();
            let install_date = sub
                .get_value::<String, _>("InstallDate")
                .unwrap_or_default()
                .trim()
                .to_owned();
            let estimated_size_kb = sub
                .get_value::<u32, _>("EstimatedSize")
                .map(u64::from)
                .unwrap_or(0);
            let raw_loc = sub
                .get_value::<String, _>("InstallLocation")
                .unwrap_or_default()
                .trim()
                .trim_matches('"')
                .to_owned();
            let uninstall_string = sub
                .get_value::<String, _>("UninstallString")
                .unwrap_or_default()
                .trim()
                .to_owned();
            let display_icon = sub
                .get_value::<String, _>("DisplayIcon")
                .unwrap_or_default();
            let install_location = if !raw_loc.is_empty() && Path::new(&raw_loc).is_dir() {
                raw_loc
            } else {
                infer_folder_from_cmd(&display_icon)
                    .or_else(|| infer_folder_from_cmd(&uninstall_string))
                    .unwrap_or(raw_loc)
            };
            let is_system = classify_system(&name, &publisher);
            let launch_target = if is_system {
                None
            } else {
                infer_launch_exe(&display_icon, &install_location, &name)
            };
            let uninstaller_missing = is_uninstaller_missing(
                &uninstall_string,
                &install_location,
                &display_icon,
                launch_target.as_deref(),
            );

            apps.push(InstalledApp {
                id: format!("{scope}|{key_name}"),
                name,
                version,
                publisher,
                install_date,
                estimated_size_kb,
                install_location,
                uninstall_string,
                scope: scope.into(),
                source: "Windows".into(),
                is_system,
                launch_target,
                uninstaller_missing,
                choco_package: None,
            });
        }
    }

    append_scoop_apps(&mut apps, &mut seen);
    append_choco_apps(&mut apps);

    apps.sort_by_key(|a| a.name.to_ascii_lowercase());
    apps
}

fn append_scoop_apps(apps: &mut Vec<InstalledApp>, seen: &mut HashSet<String>) {
    let Ok(profile) = std::env::var("USERPROFILE") else {
        return;
    };
    let scoop_root = PathBuf::from(profile).join("scoop").join("apps");
    let Ok(entries) = std::fs::read_dir(&scoop_root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.eq_ignore_ascii_case("scoop") {
            continue;
        }
        let current = path.join("current");
        let manifest_path = current.join("manifest.json");
        let version = std::fs::read_to_string(&manifest_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
            .and_then(|v| v.get("version").and_then(|s| s.as_str()).map(str::to_owned))
            .unwrap_or_default();
        let dedup_key = format!("{}|{}", name.to_ascii_lowercase(), version);
        if !seen.insert(dedup_key) {
            continue;
        }
        let install_location = if current.is_dir() {
            current.to_string_lossy().into_owned()
        } else {
            path.to_string_lossy().into_owned()
        };
        let launch_target = infer_launch_exe("", &install_location, &name);
        apps.push(InstalledApp {
            id: format!("Scoop|{name}"),
            name: name.clone(),
            version,
            publisher: "Scoop".into(),
            install_date: String::new(),
            estimated_size_kb: 0,
            install_location,
            uninstall_string: format!("scoop uninstall {name}"),
            scope: "Scoop".into(),
            source: "Scoop".into(),
            is_system: false,
            launch_target,
            uninstaller_missing: false,
            choco_package: None,
        });
    }
}

struct ChocoEntry {
    name: String,
    version: String,
    install_location: String,
}

pub(crate) fn is_choco_internal_pkg(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    name.starts_with('.') || lower == "chocolatey" || lower.ends_with(".extension")
}

pub(crate) fn choco_companion_parent(name: &str) -> Option<&str> {
    let lower = name.to_ascii_lowercase();
    for suffix in [
        ".install",
        ".portable",
        ".commandline",
        ".app",
        ".installer",
        "-client",
    ] {
        if lower.ends_with(suffix) && name.len() > suffix.len() {
            return Some(&name[..name.len() - suffix.len()]);
        }
    }
    None
}

fn normalize_app_match_key(raw: &str) -> String {
    let trimmed = raw.trim();
    let lower_trimmed = trimmed.to_ascii_lowercase();
    let base = [
        ".install",
        ".portable",
        ".commandline",
        ".app",
        ".installer",
    ]
    .iter()
    .find_map(|suffix| {
        if lower_trimmed.ends_with(suffix) && trimmed.len() > suffix.len() {
            Some(&trimmed[..trimmed.len() - suffix.len()])
        } else {
            None
        }
    })
    .unwrap_or(trimmed);

    let without_parens = base
        .split(['(', '['])
        .next()
        .unwrap_or(base)
        .trim()
        .to_ascii_lowercase();
    let mut words: Vec<&str> = without_parens.split_whitespace().collect();
    while words.len() > 1
        && let Some(last) = words.last()
    {
        let stripped = last.trim_start_matches(['v', 'V']);
        let is_ver = !stripped.is_empty()
            && stripped.chars().all(|c| c.is_ascii_digit() || c == '.')
            && stripped.chars().any(|c| c.is_ascii_digit());
        let is_noise = matches!(
            *last,
            "x64" | "x86" | "64-bit" | "32-bit" | "win64" | "win32" | "en-us" | "version"
        );
        if is_ver || is_noise {
            words.pop();
        } else {
            break;
        }
    }
    words
        .join(" ")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

fn merge_choco_entries(apps: &mut Vec<InstalledApp>, entries: Vec<ChocoEntry>) {
    let present_lower: HashSet<String> = entries
        .iter()
        .filter(|e| !is_choco_internal_pkg(&e.name))
        .map(|e| e.name.to_ascii_lowercase())
        .collect();
    let mut seen_pkgs = HashSet::new();

    for entry in entries {
        if is_choco_internal_pkg(&entry.name) {
            continue;
        }
        if let Some(parent) = choco_companion_parent(&entry.name)
            && present_lower.contains(&parent.to_ascii_lowercase())
        {
            continue;
        }
        if !seen_pkgs.insert(entry.name.to_ascii_lowercase()) {
            continue;
        }

        let choco_norm = normalize_app_match_key(&entry.name);
        if let Some(existing) = apps.iter_mut().find(|a| {
            a.source == "Windows"
                && (a.name.eq_ignore_ascii_case(&entry.name)
                    || (choco_norm.len() >= 3 && normalize_app_match_key(&a.name) == choco_norm)
                    || crate::app_installer::choco_pkg_matches_display_name(&entry.name, &a.name))
        }) {
            existing.source = "Chocolatey".into();
            existing.choco_package = Some(entry.name);
            if existing.version.is_empty() && !entry.version.is_empty() {
                existing.version = entry.version;
            }
            continue;
        }

        let launch_target =
            crate::app_installer::resolve_launch_target(None, &entry.name, &entry.install_location);
        apps.push(InstalledApp {
            id: format!("Chocolatey|{}", entry.name),
            name: entry.name.clone(),
            version: entry.version,
            publisher: "Chocolatey".into(),
            install_date: String::new(),
            estimated_size_kb: 0,
            install_location: entry.install_location,
            uninstall_string: format!("choco uninstall {} -y", entry.name),
            scope: "Chocolatey".into(),
            source: "Chocolatey".into(),
            is_system: false,
            launch_target,
            uninstaller_missing: false,
            choco_package: Some(entry.name),
        });
    }
}

fn append_choco_apps(apps: &mut Vec<InstalledApp>) {
    let choco_root = std::env::var("ChocolateyInstall")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            PathBuf::from(std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".into()))
                .join("chocolatey")
        })
        .join("lib");
    let Ok(rd) = std::fs::read_dir(&choco_root) else {
        return;
    };
    let mut entries = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let version = std::fs::read_dir(&path)
            .ok()
            .and_then(|mut rd| {
                rd.find_map(|f| {
                    let fname = f.ok()?.file_name().to_string_lossy().into_owned();
                    let lower = fname.to_ascii_lowercase();
                    let prefix = format!("{}.", name.to_ascii_lowercase());
                    if lower.starts_with(&prefix)
                        && lower.ends_with(".nupkg")
                        && let Some(ver) = fname.get(prefix.len()..fname.len().saturating_sub(6))
                    {
                        Some(ver.to_owned())
                    } else {
                        None
                    }
                })
            })
            .unwrap_or_default();
        entries.push(ChocoEntry {
            name,
            version,
            install_location: path.to_string_lossy().into_owned(),
        });
    }
    merge_choco_entries(apps, entries);
}

pub fn execute(action: AppAction) -> Result<String, String> {
    match action {
        AppAction::OpenFolder { path } => {
            let p = PathBuf::from(path.trim());
            if !p.is_dir() {
                return Err("Install folder does not exist on disk.".into());
            }
            dashboard_actions::open_directory(&p)?;
            Ok(format!("Opened {}", p.display()))
        }
        AppAction::Uninstall { id } => {
            let apps = list();
            let app = apps
                .into_iter()
                .find(|a| a.id == id)
                .ok_or("Installed application entry was not found.")?;
            if app.uninstall_string.is_empty() {
                return Err("This application does not expose an uninstall command.".into());
            }
            if app.source == "Scoop" {
                let is_global = app
                    .install_location
                    .to_ascii_lowercase()
                    .contains("programdata\\scoop");
                let mut args = vec!["uninstall", app.name.as_str()];
                if is_global {
                    args.push("--global");
                }
                let out = run_scoop_via_win_powershell(&args)
                    .map_err(|e| format!("Failed running Scoop uninstall: {e}"))?;
                let stdout = crate::update_center::strip_ansi_and_progress(
                    &String::from_utf8_lossy(&out.stdout),
                );
                let stderr = crate::update_center::strip_ansi_and_progress(
                    &String::from_utf8_lossy(&out.stderr),
                );
                let combined = format!("{stdout}\n{stderr}").trim().to_owned();
                let still_exists = (!app.install_location.is_empty())
                    .then(|| PathBuf::from(&app.install_location))
                    .filter(|p| p.exists())
                    .or_else(|| {
                        std::env::var("USERPROFILE")
                            .ok()
                            .map(|u| PathBuf::from(u).join("scoop").join("apps").join(&app.name))
                            .filter(|p| p.exists())
                    })
                    .is_some();
                let has_scoop_error = combined.contains("ERROR")
                    || combined.contains("Couldn't")
                    || combined.to_ascii_lowercase().contains("not installed");
                if !out.status.success() || has_scoop_error || still_exists {
                    let detail = if combined.is_empty() {
                        "Scoop directory still exists after running scoop uninstall (try closing any running pwsh.exe processes first).".to_owned()
                    } else {
                        combined
                    };
                    return Err(format!(
                        "Scoop uninstall failed for '{}': {detail}",
                        app.name
                    ));
                }
                let summary = combined
                    .lines()
                    .map(str::trim)
                    .rfind(|l| !l.is_empty())
                    .unwrap_or("Done");
                return Ok(format!("Uninstalled '{}' via Scoop: {summary}", app.name));
            }
            if app.source == "Chocolatey" {
                let choco_pkg = app.choco_package.as_deref().unwrap_or(&app.name);
                let choco_exe = crate::app_installer::choco_executable();
                let out = Command::new(&choco_exe)
                    .args(["uninstall", choco_pkg, "-y", "-x", "--no-progress"])
                    .creation_flags(CREATE_NO_WINDOW)
                    .output()
                    .map_err(|e| format!("Failed running Chocolatey uninstall: {e}"))?;
                if out.status.success() {
                    return Ok(format!("Uninstalled '{choco_pkg}' via Chocolatey."));
                }
                let combined = format!(
                    "{}\n{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                );
                if combined.contains("1639")
                    && let Some(guid) = extract_msi_guid(&combined)
                {
                    let msi_exe = crate::network::system_directory()
                        .map(|sys| sys.join("msiexec.exe"))
                        .unwrap_or_else(|_| PathBuf::from("msiexec.exe"));
                    let msi_res = Command::new(&msi_exe)
                        .args(["/x", &guid, "/qn", "/norestart"])
                        .creation_flags(CREATE_NO_WINDOW)
                        .status();
                    if let Ok(st) = msi_res
                        && matches!(st.code(), Some(0) | Some(3010))
                    {
                        let _ = Command::new(&choco_exe)
                            .args(["uninstall", choco_pkg, "-y", "-n", "--skip-autouninstaller"])
                            .creation_flags(CREATE_NO_WINDOW)
                            .output();
                        return Ok(format!(
                            "Uninstalled '{choco_pkg}' via direct MSI ({guid}) and cleaned Chocolatey package entry."
                        ));
                    }
                }
                return Err(format!("Chocolatey uninstall failed:\n{}", combined.trim()));
            }
            // Convert MSI `/I{GUID}` repair/modify strings cleanly to `/X{GUID}` uninstall!
            let cmd = if app
                .uninstall_string
                .to_ascii_lowercase()
                .contains("msiexec")
            {
                app.uninstall_string
                    .replace("/I{", "/X{")
                    .replace("/i{", "/X{")
                    .replace("/I ", "/X ")
                    .replace("/i ", "/X ")
            } else {
                app.uninstall_string.clone()
            };
            let Some((exe, args)) = split_windows_command(&cmd) else {
                return Err("This application does not expose a valid uninstall command.".into());
            };
            let resolved_exe =
                if exe.eq_ignore_ascii_case("msiexec.exe") || exe.eq_ignore_ascii_case("msiexec") {
                    crate::network::system_directory()
                        .map(|sys| sys.join("msiexec.exe"))
                        .unwrap_or_else(|_| PathBuf::from("msiexec.exe"))
                } else {
                    PathBuf::from(&exe)
                };
            Command::new(&resolved_exe)
                .args(&args)
                .spawn()
                .map_err(|e| {
                    format!(
                        "Failed launching uninstaller '{}': {e}",
                        resolved_exe.display()
                    )
                })?;
            Ok(format!("Launched uninstaller for '{}'.", app.name))
        }
        AppAction::UninstallTerminal { id } => {
            let app = list()
                .into_iter()
                .find(|a| a.id == id)
                .ok_or("Installed application entry was not found.")?;
            let q_name = ps_quote(&app.name);
            let script = match app.source.as_str() {
                "Scoop" => {
                    let is_global = app
                        .install_location
                        .to_ascii_lowercase()
                        .contains("programdata\\scoop");
                    let global_flag = if is_global { " --global" } else { "" };
                    if let Some(ps1) = find_scoop_ps1() {
                        format!(
                            "Write-Host 'Running Scoop uninstall via Windows PowerShell 5.1 (avoids pwsh lock)...' -ForegroundColor Cyan; & {} uninstall {}{}",
                            ps_quote(&ps1.display().to_string()),
                            q_name,
                            global_flag
                        )
                    } else {
                        format!("scoop uninstall {}{}", q_name, global_flag)
                    }
                }
                "Chocolatey" => {
                    let q_pkg = ps_quote(app.choco_package.as_deref().unwrap_or(&app.name));
                    format!(
                        "Write-Host 'Running Chocolatey uninstall...' -ForegroundColor Cyan; choco uninstall {q_pkg} -y -x; if ($LASTEXITCODE -ne 0) {{ Write-Host \"`nIf Chocolatey failed with MSI error 1639, run: choco uninstall {q_pkg} -y -n --skip-autouninstaller\" -ForegroundColor Yellow }}"
                    )
                }
                _ => {
                    let cmd = if app
                        .uninstall_string
                        .to_ascii_lowercase()
                        .contains("msiexec")
                    {
                        app.uninstall_string
                            .replace("/I{", "/X{")
                            .replace("/i{", "/X{")
                            .replace("/I ", "/X ")
                            .replace("/i ", "/X ")
                    } else {
                        app.uninstall_string.clone()
                    };
                    if let Some((exe, args)) = split_windows_command(&cmd) {
                        let arg_list = args
                            .iter()
                            .map(|a| ps_quote(a))
                            .collect::<Vec<_>>()
                            .join(" ");
                        format!(
                            "Write-Host 'Running native Windows uninstaller...' -ForegroundColor Cyan; & {} {}",
                            ps_quote(&exe),
                            arg_list
                        )
                    } else {
                        format!(
                            "Write-Host 'Running WinGet interactive uninstall...' -ForegroundColor Cyan; winget uninstall --name {q_name} --interactive"
                        )
                    }
                }
            };
            Command::new(win_powershell_exe())
                .args(["-NoProfile", "-NoExit", "-Command", &script])
                .spawn()
                .map_err(|e| format!("Failed opening fallback uninstall terminal: {e}"))?;
            Ok(format!(
                "Opened interactive {} uninstall terminal for '{}'.",
                app.source, app.name
            ))
        }
        AppAction::RemoveStaleEntry { id } => remove_stale_uninstall_entry(&id),
        AppAction::ScanLeftovers {
            app_name,
            publisher,
            install_location,
        } => {
            let items = scan_leftover_folders(&app_name, &publisher, &install_location);
            serde_json::to_string(&items).map_err(|e| e.to_string())
        }
        AppAction::RecycleLeftovers { paths } => recycle_leftover_folders(&paths),
        AppAction::Launch { target } => crate::app_installer::launch_app(&target),
    }
}

fn expand_env_vars(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        if let Some(end) = after.find('%') {
            let var_name = &after[..end];
            if !var_name.is_empty()
                && !var_name.contains(' ')
                && let Ok(val) = std::env::var(var_name)
            {
                out.push_str(&val);
            } else {
                out.push('%');
                out.push_str(var_name);
                out.push('%');
            }
            rest = &after[end + 1..];
        } else {
            out.push('%');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

fn resolve_command_exe(cmd: &str) -> Option<String> {
    let expanded = expand_env_vars(cmd);
    let trimmed = expanded.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix('"') {
        let end = rest.find('"')?;
        let exe = rest[..end].trim();
        return (!exe.is_empty()).then(|| exe.to_owned());
    }
    // For unquoted commands (e.g. `C:\Program Files (x86)\Steam\uninstall.exe /S`),
    // check progressively longer space-delimited prefixes or `.exe`/`.bat`/`.cmd`/`.msi` boundaries.
    let lower = trimmed.to_ascii_lowercase();
    for ext in [".exe", ".bat", ".cmd", ".msi", ".com"] {
        let mut search_from = 0usize;
        while let Some(pos) = lower[search_from..].find(ext) {
            let end = search_from + pos + ext.len();
            let next_ch = trimmed.as_bytes().get(end).copied();
            if next_ch.is_none() || next_ch == Some(b' ') || next_ch == Some(b'\t') {
                return Some(trimmed[..end].trim().to_owned());
            }
            search_from = end;
        }
    }
    split_windows_command(trimmed).map(|(exe, _)| exe)
}

fn display_icon_exists(display_icon: &str) -> bool {
    let expanded = expand_env_vars(display_icon);
    let mut s = expanded.trim();
    if s.is_empty() {
        return false;
    }
    if let Some(rest) = s.strip_prefix('"') {
        if let Some(end) = rest.find('"') {
            s = rest[..end].trim();
        }
    } else if let Some((head, tail)) = s.rsplit_once(',')
        && tail
            .trim()
            .trim_start_matches('-')
            .chars()
            .all(|c| c.is_ascii_digit())
    {
        s = head.trim();
    }
    !s.is_empty() && Path::new(s).exists()
}

pub fn is_uninstaller_missing(
    uninstall_string: &str,
    install_location: &str,
    display_icon: &str,
    launch_target: Option<&str>,
) -> bool {
    if launch_target.is_some_and(|t| !t.trim().is_empty() && Path::new(t.trim()).exists()) {
        return false;
    }
    let loc = expand_env_vars(install_location);
    let loc = loc.trim().trim_matches('"');
    if !loc.is_empty() && Path::new(loc).exists() {
        return false;
    }
    if display_icon_exists(display_icon) {
        return false;
    }
    let Some(exe) = resolve_command_exe(uninstall_string) else {
        return false;
    };
    let exe_name = Path::new(&exe)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(&exe)
        .to_ascii_lowercase();
    if matches!(
        exe_name.as_str(),
        "msiexec.exe"
            | "msiexec"
            | "rundll32.exe"
            | "rundll32"
            | "cmd.exe"
            | "cmd"
            | "powershell.exe"
            | "powershell"
    ) {
        return !loc.is_empty() && !Path::new(loc).exists();
    }
    let is_abs_path = (exe.len() >= 3 && exe.as_bytes()[1] == b':') || exe.starts_with(r"\\");
    if is_abs_path && (exe.contains('\\') || exe.contains('/')) {
        return !Path::new(&exe).is_file();
    }
    false
}

fn parse_stale_uninstall_key(id: &str) -> Result<(winreg::HKEY, &'static str, String), String> {
    let (scope, key_name) = id
        .split_once('|')
        .ok_or("Invalid installed application registry identifier.")?;
    let key = key_name.trim();
    if key.is_empty() || key.contains('\\') || key.contains('/') || key.contains("..") {
        return Err("Refusing to remove invalid registry key name.".into());
    }
    let (hive, root_path) = match scope {
        "Machine (64-bit)" => (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        "Machine (32-bit)" => (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        "Current User" => (
            HKEY_CURRENT_USER,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        _ => {
            return Err("Only Windows Uninstall registry entries can be removed as stale.".into());
        }
    };
    Ok((hive, root_path, key.to_owned()))
}

fn remove_stale_uninstall_entry(id: &str) -> Result<String, String> {
    let (hive, root_path, key_name) = parse_stale_uninstall_key(id)?;
    let root = RegKey::predef(hive)
        .open_subkey_with_flags(root_path, KEY_WRITE)
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::PermissionDenied {
                "Administrator privileges required to remove a Machine (HKLM) uninstall entry. Restart CoreWatch as Administrator."
                    .to_owned()
            } else {
                format!("Failed opening uninstall registry key: {e}")
            }
        })?;
    root.delete_subkey_all(&key_name).map_err(|e| {
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            "Administrator privileges required to delete this registry entry. Restart CoreWatch as Administrator."
                .to_owned()
        } else {
            format!("Failed removing stale registry entry '{key_name}': {e}")
        }
    })?;
    Ok(format!(
        "Removed stale Windows Uninstall entry '{key_name}'."
    ))
}

fn leftover_allowed_roots() -> Vec<(&'static str, PathBuf)> {
    let candidates = [
        ("AppData Roaming", std::env::var_os("APPDATA")),
        ("AppData Local", std::env::var_os("LOCALAPPDATA")),
        ("ProgramData", std::env::var_os("ProgramData")),
        ("Program Files", std::env::var_os("ProgramFiles")),
        ("Program Files (x86)", std::env::var_os("ProgramFiles(x86)")),
    ];
    candidates
        .into_iter()
        .filter_map(|(label, val)| {
            let p = PathBuf::from(val?);
            p.is_dir().then_some((label, p))
        })
        .collect()
}

fn normalize_leftover_token(raw: &str) -> String {
    let trimmed = raw
        .split(['(', '['])
        .next()
        .unwrap_or(raw)
        .trim()
        .to_ascii_lowercase();
    let mut words: Vec<&str> = trimmed.split_whitespace().collect();
    while words.len() > 1
        && let Some(last) = words.last()
    {
        let stripped = last.trim_start_matches(['v', 'V']);
        let is_ver = !stripped.is_empty()
            && stripped.chars().all(|c| c.is_ascii_digit() || c == '.')
            && stripped.chars().any(|c| c.is_ascii_digit());
        let is_arch = matches!(
            *last,
            "x64" | "x86" | "64-bit" | "32-bit" | "win64" | "win32" | "en-us"
        );
        if is_ver || is_arch {
            words.pop();
        } else {
            break;
        }
    }
    words
        .join(" ")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

fn is_safe_leftover_name(norm_name: &str) -> bool {
    if norm_name.len() < 4 {
        return false;
    }
    !matches!(
        norm_name,
        "windows"
            | "microsoft"
            | "commonfiles"
            | "system32"
            | "syswow64"
            | "temp"
            | "packages"
            | "programs"
            | "corewatch"
            | "rustcorewatch"
            | "windowsapps"
            | "internetexplorer"
            | "dotnet"
            | "nvidiacorporation"
            | "nvidia"
            | "intel"
            | "google"
            | "adobe"
            | "steam"
            | "common"
            | "cache"
            | "logs"
            | "default"
            | "public"
            | "applicationdata"
            | "roaming"
            | "local"
            | "programdata"
            | "programfiles"
            | "programfilesx86"
    )
}

fn capped_dir_size(path: &Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![path.to_path_buf()];
    let mut visited = 0usize;
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            visited += 1;
            if visited > 4000 {
                return total;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push(entry.path());
            } else {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

fn is_strict_child_of_root<'a>(
    candidate: &Path,
    roots: &'a [(&'static str, PathBuf)],
) -> Option<&'a str> {
    let cand_str = candidate.to_string_lossy().to_ascii_lowercase();
    for (label, root) in roots {
        let mut root_str = root.to_string_lossy().to_ascii_lowercase();
        if !root_str.ends_with('\\') {
            root_str.push('\\');
        }
        if cand_str.starts_with(&root_str) && cand_str.len() > root_str.len() {
            return Some(*label);
        }
    }
    None
}

pub fn scan_leftover_folders(
    app_name: &str,
    publisher: &str,
    install_location: &str,
) -> Vec<LeftoverFolder> {
    let norm_app = normalize_leftover_token(app_name);
    if !is_safe_leftover_name(&norm_app) {
        return Vec::new();
    }
    let norm_pub = normalize_leftover_token(publisher);
    let loc_trimmed = install_location.trim().trim_matches('"');
    let loc_low = loc_trimmed.to_ascii_lowercase();
    let still_installed_list = list();
    if still_installed_list.iter().any(|inst| {
        normalize_leftover_token(&inst.name) == norm_app
            || (!loc_low.is_empty()
                && !inst.install_location.trim().is_empty()
                && inst
                    .install_location
                    .trim()
                    .trim_matches('"')
                    .eq_ignore_ascii_case(&loc_low))
    }) {
        return Vec::new();
    }
    let roots = leftover_allowed_roots();
    let mut seen = HashSet::new();
    let mut out = Vec::new();

    let mut push_if_valid = |label: &str, dir: PathBuf| {
        if !dir.is_dir() {
            return;
        }
        let Ok(meta) = std::fs::symlink_metadata(&dir) else {
            return;
        };
        if meta.file_type().is_symlink() {
            return;
        }
        let Some(leaf) = dir.file_name().and_then(|s| s.to_str()) else {
            return;
        };
        if !is_safe_leftover_name(&normalize_leftover_token(leaf)) {
            return;
        }
        let key = dir.to_string_lossy().to_ascii_lowercase();
        if seen.insert(key) {
            let size_bytes = capped_dir_size(&dir);
            out.push(LeftoverFolder {
                path: dir.to_string_lossy().into_owned(),
                size_bytes,
                root_label: label.to_owned(),
            });
        }
    };

    if !loc_trimmed.is_empty() {
        let loc_path = PathBuf::from(loc_trimmed);
        if let Some(label) = is_strict_child_of_root(&loc_path, &roots) {
            push_if_valid(label, loc_path);
        }
    }

    for (label, root) in &roots {
        let Ok(entries) = std::fs::read_dir(root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let dir_name = entry.file_name().to_string_lossy().into_owned();
            let norm_dir = normalize_leftover_token(&dir_name);
            if norm_dir == norm_app {
                push_if_valid(label, path);
                continue;
            }
            if norm_pub.len() >= 3
                && is_safe_leftover_name(&norm_pub)
                && (norm_dir == norm_pub || norm_pub.starts_with(&norm_dir))
                && let Ok(sub_entries) = std::fs::read_dir(&path)
            {
                for sub in sub_entries.flatten() {
                    let sub_path = sub.path();
                    if !sub_path.is_dir() {
                        continue;
                    }
                    let sub_name = sub.file_name().to_string_lossy().into_owned();
                    if normalize_leftover_token(&sub_name) == norm_app {
                        push_if_valid(label, sub_path);
                    }
                }
            }
        }
    }

    out.sort_by_key(|a| std::cmp::Reverse(a.size_bytes));
    out
}

pub fn recycle_leftover_folders(paths: &[String]) -> Result<String, String> {
    if paths.is_empty() {
        return Err("Select at least one leftover folder to move to the Recycle Bin.".into());
    }
    let roots = leftover_allowed_roots();
    let mut recycled = 0usize;
    let mut already_removed = 0usize;
    let mut errors = Vec::new();
    for raw in paths {
        let path = Path::new(raw.trim());
        if is_strict_child_of_root(path, &roots).is_none() {
            errors.push(format!(
                "Refused '{}': outside allowed AppData/ProgramData/Program Files roots.",
                path.display()
            ));
            continue;
        }
        let leaf_ok = path
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|n| is_safe_leftover_name(&normalize_leftover_token(n)));
        if !leaf_ok {
            errors.push(format!(
                "Refused '{}': protected or generic folder name.",
                path.display()
            ));
            continue;
        }
        if std::fs::symlink_metadata(path).is_err() {
            already_removed += 1;
            continue;
        }
        match crate::dashboard_actions::recycle_path(path) {
            Ok(()) => recycled += 1,
            Err(e) => errors.push(format!("{}: {e}", path.display())),
        }
    }
    if recycled == 0 && already_removed == 0 && !errors.is_empty() {
        return Err(errors.join(" | "));
    }
    if errors.is_empty() {
        if recycled == 0 && already_removed > 0 {
            Ok(format!(
                "All {already_removed} selected folder(s) were already removed by the uninstaller."
            ))
        } else if already_removed > 0 {
            Ok(format!(
                "Moved {recycled} leftover folder(s) to Recycle Bin ({already_removed} already removed by uninstaller)."
            ))
        } else {
            Ok(format!(
                "Moved {recycled} leftover folder(s) to the Windows Recycle Bin."
            ))
        }
    } else {
        let extra = if already_removed > 0 {
            format!(", {already_removed} already removed")
        } else {
            String::new()
        };
        Ok(format!(
            "Moved {recycled} folder(s) to Recycle Bin{extra}; {} skipped/failed: {}",
            errors.len(),
            errors.join(" | ")
        ))
    }
}

fn split_windows_command(raw: &str) -> Option<(String, Vec<String>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    for ch in trimmed.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
            }
            c if c.is_whitespace() && !in_quotes => {
                if !current.is_empty() {
                    parts.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        parts.push(current);
    }
    let mut iter = parts.into_iter();
    let exe = iter.next()?;
    let args: Vec<String> = iter.collect();
    Some((exe, args))
}

fn extract_msi_guid(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    for i in 0..bytes.len() {
        if bytes[i] == b'{' && i + 38 <= bytes.len() && bytes[i + 37] == b'}' {
            let candidate = &text[i..i + 38];
            let inner = &candidate[1..37];
            let parts: Vec<&str> = inner.split('-').collect();
            if parts.len() == 5
                && [8, 4, 4, 4, 12]
                    .iter()
                    .zip(parts.iter())
                    .all(|(len, p)| p.len() == *len && p.chars().all(|c| c.is_ascii_hexdigit()))
            {
                return Some(candidate.to_owned());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_exe_filter_blocks_uninstallers_and_helpers() {
        assert!(is_launchable_exe_name("Docker Desktop.exe"));
        assert!(is_launchable_exe_name("EpicGamesLauncher.exe"));
        assert!(!is_launchable_exe_name("unins000.exe"));
        assert!(!is_launchable_exe_name("Uninstall.exe"));
        assert!(!is_launchable_exe_name("setup.exe"));
        assert!(!is_launchable_exe_name("crashpad_handler.exe"));
        assert!(!is_launchable_exe_name("updater.exe"));
        assert!(!is_launchable_exe_name("app.dll"));
    }

    #[test]
    fn splits_msiexec_and_quoted_uninstall_commands() {
        let (exe, args) =
            split_windows_command("MsiExec.exe /X{2E334F2C-291A-46DA-9D05-1697F697E04D}").unwrap();
        assert_eq!(exe, "MsiExec.exe");
        assert_eq!(args, vec!["/X{2E334F2C-291A-46DA-9D05-1697F697E04D}"]);

        let (exe2, args2) =
            split_windows_command(r#""C:\Program Files\My App\unins000.exe" /SILENT /NORESTART"#)
                .unwrap();
        assert_eq!(exe2, r"C:\Program Files\My App\unins000.exe");
        assert_eq!(args2, vec!["/SILENT", "/NORESTART"]);
    }

    #[test]
    fn extracts_msi_guid_from_choco_error() {
        let log = r#"ERROR: Running ["C:\WINDOWS\System32\msiexec.exe" /x {1954B9E4-C410-4545-8D2C-24D931CC6472} /qn /X ] was not successful. Exit code was '1639'."#;
        assert_eq!(
            extract_msi_guid(log).as_deref(),
            Some("{1954B9E4-C410-4545-8D2C-24D931CC6472}")
        );
    }

    #[test]
    fn detects_missing_uninstaller_and_validates_stale_key() {
        assert!(is_uninstaller_missing(
            r#""C:\NonExistentFolder_999\unins000.exe" /SILENT"#,
            "",
            "",
            None
        ));
        assert!(!is_uninstaller_missing(
            "MsiExec.exe /X{2E334F2C-291A-46DA-9D05-1697F697E04D}",
            "",
            "",
            None
        ));
        // Unquoted path with spaces must resolve to the full `.exe`, not split at `C:\Program`
        let tmp = tempfile::tempdir().unwrap();
        let spaced_dir = tmp.path().join("Program Files (x86)").join("My Launcher");
        std::fs::create_dir_all(&spaced_dir).unwrap();
        let uninst = spaced_dir.join("Uninstall.exe");
        std::fs::write(&uninst, b"stub").unwrap();
        let unquoted = format!("{} /S", uninst.display());
        assert!(!is_uninstaller_missing(&unquoted, "", "", None));
        // Existing install_location prevents false positive even if uninstaller string is weird
        assert!(!is_uninstaller_missing(
            r#""C:\NonExistentFolder_999\unins000.exe""#,
            &spaced_dir.to_string_lossy(),
            "",
            None
        ));
        assert!(parse_stale_uninstall_key(r"Machine (64-bit)|Bad\Key").is_err());
        assert!(parse_stale_uninstall_key("Scoop|pwsh").is_err());
        let (_, path, key) = parse_stale_uninstall_key("Current User|MyOldApp").unwrap();
        assert!(path.ends_with("Uninstall"));
        assert_eq!(key, "MyOldApp");
    }

    #[test]
    fn leftover_scanner_normalizes_and_guards_generic_names() {
        assert_eq!(
            normalize_leftover_token("Adobe Creative Cloud (64-bit) v6.9.1.13"),
            "adobecreativecloud"
        );
        assert!(is_safe_leftover_name("adobecreativecloud"));
        assert!(!is_safe_leftover_name("app"));
        assert!(!is_safe_leftover_name("windows"));
        assert!(!is_safe_leftover_name("microsoft"));
        assert!(!is_safe_leftover_name("adobe"));
    }

    #[test]
    fn recycle_leftovers_treats_already_removed_paths_gracefully() {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let fake = PathBuf::from(local).join("CoreWatchNonExistentTestApp_99887766");
            if !fake.exists() {
                let res = recycle_leftover_folders(&[fake.to_string_lossy().into_owned()])
                    .expect("missing leftover path should not error");
                assert!(res.contains("already removed"), "got: {res}");
            }
        }
    }

    #[test]
    fn merges_choco_entries_and_hides_companion_and_internal_packages() {
        let win_app = |id: &str, name: &str, version: &str, pub_name: &str, size_kb: u64| {
            InstalledApp {
                id: id.into(),
                name: name.into(),
                version: version.into(),
                publisher: pub_name.into(),
                install_date: String::new(),
                estimated_size_kb: size_kb,
                install_location: format!(r"C:\Program Files\{name}"),
                uninstall_string: format!(r"C:\Program Files\{name}\uninstall.exe"),
                scope: "Machine (64-bit)".into(),
                source: "Windows".into(),
                is_system: false,
                launch_target: Some(format!(r"C:\Program Files\{name}\{name}.exe")),
                uninstaller_missing: false,
                choco_package: None,
            }
        };

        let mut apps = vec![
            win_app("Machine (64-bit)|RustDesk", "RustDesk", "1.4.0", "RustDesk", 42_000),
            win_app("Machine (64-bit)|Steam", "Steam", "2.10.91.91", "Valve", 500_000),
            win_app(
                "Current User|Rustup",
                "Rustup: the Rust toolchain installer",
                "1.28.1",
                "The Rust Project Developers",
                12_000,
            ),
        ];

        let choco_entries = vec![
            ChocoEntry {
                name: "rustdesk".into(),
                version: "1.4.0.20250101".into(),
                install_location: r"C:\ProgramData\chocolatey\lib\rustdesk".into(),
            },
            ChocoEntry {
                name: "rustdesk.install".into(),
                version: "1.4.0.20250101".into(),
                install_location: r"C:\ProgramData\chocolatey\lib\rustdesk.install".into(),
            },
            ChocoEntry {
                name: "steam".into(),
                version: "2.10.91.91221129".into(),
                install_location: r"C:\ProgramData\chocolatey\lib\steam".into(),
            },
            ChocoEntry {
                name: "steam-client".into(),
                version: "2.10.91.91221129".into(),
                install_location: r"C:\ProgramData\chocolatey\lib\steam-client".into(),
            },
            ChocoEntry {
                name: "rustup.install".into(),
                version: "1.28.1".into(),
                install_location: r"C:\ProgramData\chocolatey\lib\rustup.install".into(),
            },
            ChocoEntry {
                name: "chocolatey".into(),
                version: "2.4.0".into(),
                install_location: r"C:\ProgramData\chocolatey\lib\chocolatey".into(),
            },
            ChocoEntry {
                name: "chocolatey-core.extension".into(),
                version: "1.4.0".into(),
                install_location: r"C:\ProgramData\chocolatey\lib\chocolatey-core.extension".into(),
            },
            ChocoEntry {
                name: ".hidden".into(),
                version: "0.1.0".into(),
                install_location: r"C:\ProgramData\chocolatey\lib\.hidden".into(),
            },
            ChocoEntry {
                name: "jq".into(),
                version: "1.7.1".into(),
                install_location: r"C:\ProgramData\chocolatey\lib\jq".into(),
            },
        ];

        merge_choco_entries(&mut apps, choco_entries);

        assert_eq!(apps.len(), 4);

        let rd = apps.iter().find(|a| a.name == "RustDesk").unwrap();
        assert_eq!(rd.source, "Chocolatey");
        assert_eq!(rd.choco_package.as_deref(), Some("rustdesk"));
        assert_eq!(rd.publisher, "RustDesk");
        assert_eq!(rd.estimated_size_kb, 42_000);
        assert_eq!(rd.install_location, r"C:\Program Files\RustDesk");
        assert!(rd.launch_target.is_some());

        let steam = apps.iter().find(|a| a.name == "Steam").unwrap();
        assert_eq!(steam.source, "Chocolatey");
        assert_eq!(steam.choco_package.as_deref(), Some("steam"));
        assert_eq!(steam.publisher, "Valve");

        let rustup = apps
            .iter()
            .find(|a| a.name == "Rustup: the Rust toolchain installer")
            .unwrap();
        assert_eq!(rustup.source, "Chocolatey");
        assert_eq!(rustup.choco_package.as_deref(), Some("rustup.install"));

        let jq = apps.iter().find(|a| a.name == "jq").unwrap();
        assert_eq!(jq.source, "Chocolatey");
        assert_eq!(jq.choco_package.as_deref(), Some("jq"));
    }
}
