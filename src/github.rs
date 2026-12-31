use crate::{app_settings, dashboard_actions, secrets};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    env, fs,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    thread,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const BUILDS_FILE: &str = "github-builds.json";
const ALLOWED_RUNNERS: &[&str] = &[
    "auto",
    "pwsh",
    "powershell",
    "cmd",
    "cargo",
    "dotnet",
    "npm",
    "python",
    "msbuild",
    "cmake",
    "make",
    "custom",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CustomBuildConfig {
    pub script_path: String,
    pub runner: String,
    #[serde(default)]
    pub custom_executable: Option<String>,
    #[serde(default)]
    pub args: String,
    #[serde(default)]
    pub label: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalRepo {
    pub name: String,
    pub path: String,
    pub branch: String,
    pub remote_url: String,
    pub dirty_files: usize,
    pub ahead: usize,
    pub behind: usize,
    pub last_commit: String,
    pub build_config: Option<CustomBuildConfig>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitHubState {
    pub projects_root: String,
    pub git_available: bool,
    pub repos: Vec<LocalRepo>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GitHubAction {
    OpenEditor {
        path: String,
    },
    OpenTerminal {
        path: String,
    },
    OpenFolder {
        path: String,
    },
    GitPull {
        path: String,
    },
    PullAll,
    Clone {
        url: String,
    },
    OpenRemote {
        url: String,
    },
    FetchReleases {
        owner_repo: String,
    },
    SetBuildConfig {
        path: String,
        config: Option<CustomBuildConfig>,
    },
    RunBuild {
        path: String,
    },
}

pub fn read_git_head_branch(repo_dir: &Path) -> String {
    let head = fs::read_to_string(repo_dir.join(".git").join("HEAD")).unwrap_or_default();
    let trimmed = head.trim();
    if let Some(rest) = trimmed.strip_prefix("ref: refs/heads/") {
        rest.to_owned()
    } else {
        let short: String = trimmed.chars().take(7).collect();
        if short.chars().count() == 7 {
            format!("detached@{short}")
        } else {
            "unknown".into()
        }
    }
}

pub fn read_git_remote(repo_dir: &Path) -> String {
    let cfg = fs::read_to_string(repo_dir.join(".git").join("config")).unwrap_or_default();
    let mut in_origin = false;
    for line in cfg.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            in_origin = t.eq_ignore_ascii_case("[remote \"origin\"]");
            continue;
        }
        if in_origin
            && let Some((k, v)) = t.split_once('=')
            && k.trim().eq_ignore_ascii_case("url")
        {
            return v.trim().to_owned();
        }
    }
    String::new()
}

fn inspect_git_repo(repo_dir: &Path) -> (usize, usize, usize, String) {
    // Single fast `git status --porcelain=v1 -b` gives dirty count + ahead/behind!
    let mut dirty = 0usize;
    let mut ahead = 0usize;
    let mut behind = 0usize;
    if let Ok(out) = Command::new("git.exe")
        .args(["status", "--porcelain=v1", "-b"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .current_dir(repo_dir)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        && out.status.success()
    {
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            if let Some(hdr) = line.strip_prefix("## ") {
                if let Some(bracket) = hdr.find('[') {
                    let inside = &hdr[bracket + 1..].trim_end_matches(']');
                    for part in inside.split(',') {
                        let p = part.trim();
                        if let Some(n) = p.strip_prefix("ahead ") {
                            ahead = n.trim().parse().unwrap_or(0);
                        } else if let Some(n) = p.strip_prefix("behind ") {
                            behind = n.trim().parse().unwrap_or(0);
                        }
                    }
                }
            } else if !line.trim().is_empty() {
                dirty += 1;
            }
        }
    }
    let last_commit = Command::new("git.exe")
        .args(["log", "-1", "--format=%cr · %s"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .current_dir(repo_dir)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .trim()
                .chars()
                .take(80)
                .collect()
        })
        .unwrap_or_default();
    (dirty, ahead, behind, last_commit)
}

fn discover_repo_dirs(projects_root: &str) -> Vec<PathBuf> {
    let root = Path::new(projects_root.trim());
    let mut candidates = Vec::new();
    if root.is_dir() {
        if root.join(".git").exists() {
            candidates.push(root.to_path_buf());
        }
        if let Ok(entries) = fs::read_dir(root) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    if p.join(".git").exists() {
                        candidates.push(p);
                    } else if let Ok(sub) = fs::read_dir(&p) {
                        for child in sub.flatten().take(40) {
                            let cp = child.path();
                            if cp.is_dir() && cp.join(".git").exists() {
                                candidates.push(cp);
                            }
                        }
                    }
                }
            }
        }
    }
    candidates.truncate(60);
    candidates
}

fn normalize_repo_key(path: &Path) -> String {
    let resolved = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let raw = resolved.to_string_lossy();
    let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    stripped.trim_end_matches(['\\', '/']).to_ascii_lowercase()
}

fn load_build_configs(data_dir: Option<&Path>) -> BTreeMap<String, CustomBuildConfig> {
    let Some(dir) = data_dir else {
        return BTreeMap::new();
    };
    let path = dir.join(BUILDS_FILE);
    fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn save_build_configs(
    data_dir: Option<&Path>,
    map: &BTreeMap<String, CustomBuildConfig>,
) -> Result<(), String> {
    let dir = data_dir.ok_or_else(|| "App data directory is unavailable.".to_owned())?;
    fs::create_dir_all(dir).map_err(|e| format!("Failed creating data directory: {e}"))?;
    let path = dir.join(BUILDS_FILE);
    secrets::write_json_atomic(&path, map);
    Ok(())
}

fn validate_no_ctl(s: &str, field: &str) -> Result<(), String> {
    if s.chars().any(|c| matches!(c, '\0' | '\r' | '\n')) {
        return Err(format!("{field} cannot contain control characters."));
    }
    Ok(())
}

fn resolve_script_path(repo_dir: &Path, script_path: &str) -> Result<Option<PathBuf>, String> {
    let trimmed = script_path.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    validate_no_ctl(trimmed, "Build file path")?;
    let p = Path::new(trimmed);
    let candidate = if p.is_absolute() {
        p.to_path_buf()
    } else {
        repo_dir.join(p)
    };
    if !candidate.is_file() {
        return Err(format!(
            "Build file not found: {}",
            candidate.to_string_lossy()
        ));
    }
    Ok(Some(candidate))
}

fn validate_build_config(repo_dir: &Path, cfg: &mut CustomBuildConfig) -> Result<(), String> {
    cfg.script_path = cfg.script_path.trim().to_owned();
    cfg.runner = cfg.runner.trim().to_ascii_lowercase();
    cfg.args = cfg.args.trim().to_owned();
    cfg.custom_executable = cfg
        .custom_executable
        .take()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    cfg.label = cfg
        .label
        .take()
        .map(|s| s.trim().chars().take(32).collect::<String>())
        .filter(|s| !s.is_empty());

    if !ALLOWED_RUNNERS.contains(&cfg.runner.as_str()) {
        return Err(format!("Unsupported build runner '{}'.", cfg.runner));
    }
    validate_no_ctl(&cfg.script_path, "Build file path")?;
    validate_no_ctl(&cfg.args, "Extra arguments")?;
    if let Some(ref exe) = cfg.custom_executable {
        validate_no_ctl(exe, "Custom executable")?;
    }
    if let Some(ref label) = cfg.label {
        validate_no_ctl(label, "Button label")?;
    }
    let _ = split_cli_args(&cfg.args)?;

    if cfg.runner == "auto" && cfg.script_path.is_empty() {
        return Err("Select a build file or choose an explicit Runner / Compiler.".into());
    }
    if cfg.runner == "custom" && cfg.custom_executable.is_none() {
        return Err("Specify a custom compiler/executable path.".into());
    }
    let _ = resolve_script_path(repo_dir, &cfg.script_path)?;
    Ok(())
}

fn split_cli_args(raw: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut in_token = false;

    for ch in raw.chars() {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            } else {
                cur.push(ch);
            }
        } else if ch == '"' || ch == '\'' {
            quote = Some(ch);
            in_token = true;
        } else if ch.is_whitespace() {
            if in_token {
                out.push(std::mem::take(&mut cur));
                in_token = false;
            }
        } else {
            cur.push(ch);
            in_token = true;
        }
    }
    if quote.is_some() {
        return Err("Unclosed quote in build arguments.".into());
    }
    if in_token {
        out.push(cur);
    }
    Ok(out)
}

fn ps_single_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

fn has_on_path(exe: &str) -> bool {
    env::var_os("PATH")
        .map(|paths| env::split_paths(&paths).any(|dir| dir.join(exe).is_file()))
        .unwrap_or(false)
}

fn preferred_powershell() -> &'static str {
    if has_on_path("pwsh.exe") {
        "pwsh.exe"
    } else {
        "powershell.exe"
    }
}

fn build_ps_invocation(tokens: &[String], shell_override: Option<&str>) -> (String, Vec<String>) {
    let exe = shell_override
        .unwrap_or_else(|| preferred_powershell())
        .to_owned();
    let joined = tokens
        .iter()
        .map(|t| ps_single_quote(t))
        .collect::<Vec<_>>()
        .join(" ");
    let ps_cmd = format!("& {joined}");
    (
        exe,
        vec![
            "-NoExit".into(),
            "-NoProfile".into(),
            "-Command".into(),
            ps_cmd,
        ],
    )
}

fn cmd_script_invocation(
    script: &Path,
    extra_args: &[String],
) -> Result<(String, Vec<String>, String), String> {
    let script_str = script.to_string_lossy().into_owned();
    if script_str
        .chars()
        .any(|c| matches!(c, '&' | '|' | '<' | '>'))
    {
        return Err("Batch script path contains unsafe shell characters.".into());
    }
    let mut args = vec!["/K".to_owned(), script_str.clone()];
    args.extend(extra_args.iter().cloned());
    Ok(("cmd.exe".into(), args, format!("cmd /K {script_str}")))
}

fn ps_script_invocation(
    shell: &str,
    script: &Path,
    extra_args: &[String],
) -> (String, Vec<String>, String) {
    let script_str = script.to_string_lossy().into_owned();
    let mut args = vec![
        "-NoExit".into(),
        "-NoProfile".into(),
        "-ExecutionPolicy".into(),
        "Bypass".into(),
        "-File".into(),
        script_str.clone(),
    ];
    args.extend(extra_args.iter().cloned());
    (
        shell.to_owned(),
        args,
        format!("{shell} -File {script_str}"),
    )
}

fn resolve_build_invocation(
    repo_dir: &Path,
    cfg: &CustomBuildConfig,
) -> Result<(String, Vec<String>, String), String> {
    let script = resolve_script_path(repo_dir, &cfg.script_path)?;
    let extra_args = split_cli_args(&cfg.args)?;
    let runner = cfg.runner.trim().to_ascii_lowercase();

    match runner.as_str() {
        "auto" => {
            let script_path = script.as_deref().ok_or_else(|| {
                "Select a build file or choose an explicit Runner / Compiler.".to_owned()
            })?;
            let fname = script_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            let ext = script_path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();

            if ext == "ps1" {
                return Ok(ps_script_invocation(
                    preferred_powershell(),
                    script_path,
                    &extra_args,
                ));
            }
            if ext == "bat" || ext == "cmd" {
                return cmd_script_invocation(script_path, &extra_args);
            }
            if ext == "py" {
                let mut tokens = vec!["python".into(), script_path.to_string_lossy().into_owned()];
                tokens.extend(extra_args);
                let (exe, args) = build_ps_invocation(&tokens, None);
                return Ok((exe, args, tokens.join(" ")));
            }
            if fname == "cargo.toml" {
                let mut tokens = vec!["cargo".into()];
                let has_subcmd = extra_args.first().is_some_and(|a| {
                    matches!(
                        a.as_str(),
                        "build" | "run" | "test" | "check" | "clippy" | "bench" | "doc"
                    )
                });
                if !has_subcmd {
                    tokens.push("build".into());
                }
                tokens.extend(extra_args);
                let (exe, args) = build_ps_invocation(&tokens, None);
                return Ok((exe, args, tokens.join(" ")));
            }
            if fname == "package.json" {
                let mut tokens = vec!["npm".into()];
                if extra_args.is_empty() {
                    tokens.push("run".into());
                    tokens.push("build".into());
                } else {
                    tokens.extend(extra_args);
                }
                let (exe, args) = build_ps_invocation(&tokens, None);
                return Ok((exe, args, tokens.join(" ")));
            }
            if ext == "sln" || ext == "csproj" {
                let mut tokens = vec![
                    "dotnet".into(),
                    "build".into(),
                    script_path.to_string_lossy().into_owned(),
                ];
                tokens.extend(extra_args);
                let (exe, args) = build_ps_invocation(&tokens, None);
                return Ok((exe, args, tokens.join(" ")));
            }
            if fname == "makefile" {
                let mut tokens = vec!["make".into()];
                tokens.extend(extra_args);
                let (exe, args) = build_ps_invocation(&tokens, None);
                return Ok((exe, args, tokens.join(" ")));
            }
            if fname == "cmakelists.txt" {
                let mut tokens = vec!["cmake".into()];
                if extra_args.is_empty() {
                    tokens.push("--build".into());
                    tokens.push(".".into());
                } else {
                    tokens.extend(extra_args);
                }
                let (exe, args) = build_ps_invocation(&tokens, None);
                return Ok((exe, args, tokens.join(" ")));
            }
            if ext == "exe" {
                let mut tokens = vec![script_path.to_string_lossy().into_owned()];
                tokens.extend(extra_args);
                let (exe, args) = build_ps_invocation(&tokens, None);
                return Ok((exe, args, tokens.join(" ")));
            }
            Err(format!(
                "Cannot auto-detect runner for '{}'. Choose an explicit Runner / Compiler in build settings.",
                script_path.display()
            ))
        }
        "pwsh" => {
            let script_path = script
                .as_deref()
                .ok_or_else(|| "PowerShell 7 runner requires a .ps1 build file.".to_owned())?;
            Ok(ps_script_invocation("pwsh.exe", script_path, &extra_args))
        }
        "powershell" => {
            let script_path = script.as_deref().ok_or_else(|| {
                "Windows PowerShell runner requires a .ps1 build file.".to_owned()
            })?;
            Ok(ps_script_invocation(
                "powershell.exe",
                script_path,
                &extra_args,
            ))
        }
        "cmd" => {
            let script_path = script
                .as_deref()
                .ok_or_else(|| "CMD runner requires a .bat or .cmd build file.".to_owned())?;
            cmd_script_invocation(script_path, &extra_args)
        }
        "cargo" | "dotnet" | "npm" | "python" | "msbuild" | "cmake" | "make" | "custom" => {
            let tool = if runner == "custom" {
                cfg.custom_executable
                    .clone()
                    .ok_or_else(|| "Specify a custom compiler/executable path.".to_owned())?
            } else {
                runner.clone()
            };
            let mut tokens = vec![tool];
            if runner == "cargo" && extra_args.is_empty() && script.is_none() {
                tokens.push("build".into());
            } else if runner == "dotnet" && extra_args.is_empty() {
                tokens.push("build".into());
                if let Some(ref s) = script {
                    tokens.push(s.to_string_lossy().into_owned());
                }
            } else if runner == "npm" && extra_args.is_empty() {
                tokens.push("run".into());
                tokens.push("build".into());
            } else {
                if let Some(ref s) = script {
                    tokens.push(s.to_string_lossy().into_owned());
                }
                tokens.extend(extra_args);
            }
            let (exe, args) = build_ps_invocation(&tokens, None);
            Ok((exe, args, tokens.join(" ")))
        }
        _ => Err(format!("Unsupported build runner '{runner}'.")),
    }
}

fn launch_visible_build(repo_dir: &Path, program: &str, args: &[String]) -> Result<(), String> {
    if has_on_path("wt.exe")
        && Command::new("wt.exe")
            .arg("-d")
            .arg(repo_dir)
            .arg("--")
            .arg(program)
            .args(args)
            .spawn()
            .is_ok()
    {
        return Ok(());
    }
    Command::new(program)
        .args(args)
        .current_dir(repo_dir)
        .spawn()
        .map_err(|e| format!("Failed launching build process '{program}': {e}"))?;
    Ok(())
}

pub fn scan_repos(projects_root: &str, data_dir: Option<&Path>) -> GitHubState {
    let git_available = Command::new("git.exe")
        .arg("--version")
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .is_ok_and(|o| o.status.success());

    let build_configs = load_build_configs(data_dir);
    let candidates = discover_repo_dirs(projects_root);
    // Parallelize per-repo git status & last commit inspection across worker pool!
    let queue = std::sync::Mutex::new(candidates);
    let out = std::sync::Mutex::new(Vec::new());
    let workers = thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(1, 8);
    thread::scope(|s| {
        for _ in 0..workers {
            let q = &queue;
            let o = &out;
            let cfgs = &build_configs;
            s.spawn(move || {
                loop {
                    let next = q.lock().unwrap_or_else(|e| e.into_inner()).pop();
                    let Some(repo_dir) = next else { break };
                    let name = repo_dir
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("repo")
                        .to_owned();
                    let branch = read_git_head_branch(&repo_dir);
                    let remote_url = read_git_remote(&repo_dir);
                    let (dirty_files, ahead, behind, last_commit) = if git_available {
                        inspect_git_repo(&repo_dir)
                    } else {
                        (0, 0, 0, String::new())
                    };
                    let key = normalize_repo_key(&repo_dir);
                    let build_config = cfgs.get(&key).cloned();
                    o.lock().unwrap_or_else(|e| e.into_inner()).push(LocalRepo {
                        name,
                        path: repo_dir.to_string_lossy().into_owned(),
                        branch,
                        remote_url,
                        dirty_files,
                        ahead,
                        behind,
                        last_commit,
                        build_config,
                    });
                }
            });
        }
    });
    let mut repos: Vec<LocalRepo> = out.into_inner().unwrap_or_else(|e| e.into_inner());

    repos.sort_by_key(|r| r.name.to_ascii_lowercase());
    GitHubState {
        projects_root: projects_root.to_owned(),
        git_available,
        repos,
    }
}

pub fn execute(
    action: GitHubAction,
    projects_root: &str,
    editor_path: &str,
    data_dir: Option<&Path>,
) -> Result<String, String> {
    match action {
        GitHubAction::OpenFolder { path } => {
            let p = Path::new(path.trim());
            dashboard_actions::open_directory(p)?;
            Ok(format!("Opened {}", p.display()))
        }
        GitHubAction::OpenEditor { path } => {
            let p = Path::new(path.trim());
            if !p.is_dir() {
                return Err("Repository directory does not exist.".into());
            }
            let editor = (!editor_path.trim().is_empty())
                .then(|| PathBuf::from(editor_path.trim()))
                .filter(|e| e.is_file())
                .or_else(|| app_settings::detect_editor(app_settings::Editor::VsCode))
                .or_else(|| app_settings::detect_editor(app_settings::Editor::Cursor))
                .ok_or("No code editor configured or detected. Set Editor Path in Settings → Directories.")?;
            Command::new(&editor)
                .arg(p)
                .spawn()
                .map_err(|e| format!("Failed launching editor: {e}"))?;
            Ok(format!(
                "Opened {} in {}",
                p.display(),
                editor.file_name().unwrap_or_default().to_string_lossy()
            ))
        }
        GitHubAction::OpenTerminal { path } => {
            let p = Path::new(path.trim());
            if !p.is_dir() {
                return Err("Repository directory does not exist.".into());
            }
            if Command::new("wt.exe")
                .args(["-d", &p.to_string_lossy()])
                .spawn()
                .is_ok()
            {
                return Ok(format!("Opened Windows Terminal at {}", p.display()));
            }
            Command::new("cmd.exe")
                .args(["/C", "start", "cmd"])
                .current_dir(p)
                .spawn()
                .map_err(|e| e.to_string())?;
            Ok(format!("Opened terminal at {}", p.display()))
        }
        GitHubAction::GitPull { path } => {
            let p = Path::new(path.trim());
            if !p.join(".git").exists() {
                return Err("Target folder is not a Git repository.".into());
            }
            let out = Command::new("git.exe")
                .args(["pull", "--ff-only"])
                .env("GIT_TERMINAL_PROMPT", "0")
                .current_dir(p)
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map_err(|e| format!("git pull failed: {e}"))?;
            let msg = format!(
                "{}\n{}",
                String::from_utf8_lossy(&out.stdout).trim(),
                String::from_utf8_lossy(&out.stderr).trim()
            )
            .trim()
            .to_owned();
            if out.status.success() {
                Ok(if msg.is_empty() {
                    "Already up to date.".into()
                } else {
                    msg
                })
            } else {
                Err(msg)
            }
        }
        GitHubAction::PullAll => {
            let dirs = discover_repo_dirs(projects_root);
            if dirs.is_empty() {
                return Err("No Git repositories found in Projects root.".into());
            }
            let results: Vec<(String, bool, String)> = thread::scope(|s| {
                let handles: Vec<_> = dirs
                    .into_iter()
                    .map(|p| {
                        s.spawn(move || {
                            let name = p
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("repo")
                                .to_owned();
                            let out = Command::new("git.exe")
                                .args(["pull", "--ff-only"])
                                .env("GIT_TERMINAL_PROMPT", "0")
                                .current_dir(&p)
                                .creation_flags(CREATE_NO_WINDOW)
                                .output();
                            match out {
                                Ok(o) if o.status.success() => (
                                    name,
                                    true,
                                    String::from_utf8_lossy(&o.stdout)
                                        .lines()
                                        .next()
                                        .unwrap_or("OK")
                                        .trim()
                                        .to_owned(),
                                ),
                                Ok(o) => (
                                    name,
                                    false,
                                    String::from_utf8_lossy(&o.stderr)
                                        .lines()
                                        .next()
                                        .unwrap_or("Failed")
                                        .trim()
                                        .to_owned(),
                                ),
                                Err(e) => (name, false, e.to_string()),
                            }
                        })
                    })
                    .collect();
                handles.into_iter().filter_map(|h| h.join().ok()).collect()
            });
            let ok_cnt = results.iter().filter(|r| r.1).count();
            let lines: Vec<String> = results
                .iter()
                .map(|(n, ok, m)| format!("[{}] {n}: {m}", if *ok { "OK" } else { "SKIP" }))
                .collect();
            Ok(format!(
                "Pull All: {ok_cnt}/{} repositories updated.\n{}",
                results.len(),
                lines.join("\n")
            ))
        }
        GitHubAction::Clone { url } => {
            let clean = url.trim();
            if !(clean.starts_with("https://") || clean.starts_with("git@")) || clean.contains(' ')
            {
                return Err("Enter a valid HTTPS or SSH Git repository URL.".into());
            }
            let root = Path::new(projects_root.trim());
            fs::create_dir_all(root).map_err(|e| e.to_string())?;
            let out = Command::new("git.exe")
                .args(["clone", clean])
                .env("GIT_TERMINAL_PROMPT", "0")
                .current_dir(root)
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map_err(|e| format!("git clone failed: {e}"))?;
            if out.status.success() {
                Ok(format!("Cloned {clean} into {}", root.display()))
            } else {
                Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
            }
        }
        GitHubAction::OpenRemote { url } => {
            let clean = url.trim();
            let web_url = if let Some(rest) = clean.strip_prefix("git@github.com:") {
                format!("https://github.com/{}", rest.trim_end_matches(".git"))
            } else if clean.starts_with("https://") {
                clean.trim_end_matches(".git").to_owned()
            } else {
                return Err("Remote URL is not a supported HTTPS/GitHub URL.".into());
            };
            dashboard_actions::shell_open(&web_url, None, false)?;
            Ok(format!("Opened {web_url}"))
        }
        GitHubAction::FetchReleases { owner_repo } => {
            let slug = owner_repo.trim().trim_matches('/');
            let valid = slug.split('/').count() == 2
                && slug
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.'));
            if !valid {
                return Err(
                    "Enter repository as owner/repo (e.g. jonathan820612/RustCoreWatch-Host-Engine)."
                        .into(),
                );
            }
            let url = format!("https://api.github.com/repos/{slug}/releases?per_page=8");
            let resp = secrets::http_request(
                "GET",
                &url,
                &[("Accept", "application/vnd.github+json")],
                None,
                15_000,
                false,
                512 * 1024,
            )?;
            if resp.status >= 400 {
                return Err(format!("GitHub API returned HTTP {}.", resp.status));
            }
            #[derive(Deserialize)]
            struct Rel {
                tag_name: String,
                name: Option<String>,
                published_at: Option<String>,
                prerelease: bool,
            }
            let list: Vec<Rel> = serde_json::from_slice(&resp.body).map_err(|e| e.to_string())?;
            if list.is_empty() {
                return Ok(format!("No published releases found for {slug}."));
            }
            let lines: Vec<String> = list
                .into_iter()
                .map(|r| {
                    format!(
                        "{}  {}  [{}]{}",
                        r.tag_name,
                        r.name.unwrap_or_default(),
                        r.published_at.unwrap_or_default().get(..10).unwrap_or(""),
                        if r.prerelease { " (pre-release)" } else { "" }
                    )
                })
                .collect();
            Ok(lines.join("\n"))
        }
        GitHubAction::SetBuildConfig { path, config } => {
            let repo_dir = Path::new(path.trim());
            if !repo_dir.is_dir() {
                return Err("Repository directory does not exist.".into());
            }
            let key = normalize_repo_key(repo_dir);
            let mut map = load_build_configs(data_dir);
            match config {
                Some(mut cfg) => {
                    validate_build_config(repo_dir, &mut cfg)?;
                    map.insert(key, cfg);
                    save_build_configs(data_dir, &map)?;
                    Ok(format!(
                        "Saved build configuration for {}.",
                        repo_dir.display()
                    ))
                }
                None => {
                    map.remove(&key);
                    save_build_configs(data_dir, &map)?;
                    Ok(format!(
                        "Cleared build configuration for {}.",
                        repo_dir.display()
                    ))
                }
            }
        }
        GitHubAction::RunBuild { path } => {
            let repo_dir = Path::new(path.trim());
            if !repo_dir.is_dir() {
                return Err("Repository directory does not exist.".into());
            }
            let key = normalize_repo_key(repo_dir);
            let map = load_build_configs(data_dir);
            let cfg = map.get(&key).ok_or_else(|| {
                "No build configuration set for this repository. Click Set Build first.".to_owned()
            })?;
            let (program, args, summary) = resolve_build_invocation(repo_dir, cfg)?;
            launch_visible_build(repo_dir, &program, &args)?;
            Ok(format!("Launched build in terminal: {summary}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_git_head_and_origin_remote_from_repo_files() {
        let dir = tempfile::tempdir().unwrap();
        let git = dir.path().join(".git");
        fs::create_dir_all(&git).unwrap();
        fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(
            git.join("config"),
            "[remote \"origin\"]\n\turl = https://github.com/jonathan820612/CoreWatch-Host-Engine.git\n",
        )
        .unwrap();
        assert_eq!(read_git_head_branch(dir.path()), "main");
        assert!(read_git_remote(dir.path()).contains("CoreWatch-Host-Engine"));
    }

    #[test]
    fn split_cli_args_handles_quotes_and_rejects_unclosed() {
        let parsed = split_cli_args(r#"-SkipInstaller --name "My App" 'single quoted'"#).unwrap();
        assert_eq!(
            parsed,
            vec!["-SkipInstaller", "--name", "My App", "single quoted"]
        );
        assert!(split_cli_args(r#"--broken "unclosed"#).is_err());
    }

    #[test]
    fn ps_single_quote_neutralizes_injection() {
        let q = ps_single_quote("it's $(Calc.exe); Remove-Item");
        assert_eq!(q, "'it''s $(Calc.exe); Remove-Item'");
    }

    #[test]
    fn build_config_save_and_load_roundtrip() {
        let data_dir = tempfile::tempdir().unwrap();
        let repo_dir = tempfile::tempdir().unwrap();
        let script = repo_dir.path().join("build.ps1");
        fs::write(&script, "Write-Host 'hi'\n").unwrap();

        let cfg = CustomBuildConfig {
            script_path: "build.ps1".into(),
            runner: "auto".into(),
            custom_executable: None,
            args: "-SkipInstaller".into(),
            label: Some("Build Beta".into()),
        };
        let msg = execute(
            GitHubAction::SetBuildConfig {
                path: repo_dir.path().to_string_lossy().into_owned(),
                config: Some(cfg.clone()),
            },
            repo_dir.path().to_str().unwrap(),
            "",
            Some(data_dir.path()),
        )
        .unwrap();
        assert!(msg.contains("Saved build configuration"));

        let loaded = load_build_configs(Some(data_dir.path()));
        let key = normalize_repo_key(repo_dir.path());
        assert_eq!(loaded.get(&key), Some(&cfg));

        let cleared = execute(
            GitHubAction::SetBuildConfig {
                path: repo_dir.path().to_string_lossy().into_owned(),
                config: None,
            },
            repo_dir.path().to_str().unwrap(),
            "",
            Some(data_dir.path()),
        )
        .unwrap();
        assert!(cleared.contains("Cleared build configuration"));
        assert!(load_build_configs(Some(data_dir.path())).is_empty());
    }

    #[test]
    fn resolve_build_invocation_handles_auto_and_compilers() {
        let repo_dir = tempfile::tempdir().unwrap();
        let ps1 = repo_dir.path().join("build.ps1");
        let bat = repo_dir.path().join("build.bat");
        fs::write(&ps1, "Write-Host 'ok'\n").unwrap();
        fs::write(&bat, "@echo off\n").unwrap();

        let (prog_ps, args_ps, _) = resolve_build_invocation(
            repo_dir.path(),
            &CustomBuildConfig {
                script_path: "build.ps1".into(),
                runner: "auto".into(),
                custom_executable: None,
                args: "-Release".into(),
                label: None,
            },
        )
        .unwrap();
        assert!(prog_ps.ends_with(".exe"));
        assert!(args_ps.contains(&"-File".to_owned()));
        assert!(args_ps.contains(&"-Release".to_owned()));

        let (prog_bat, args_bat, _) = resolve_build_invocation(
            repo_dir.path(),
            &CustomBuildConfig {
                script_path: "build.bat".into(),
                runner: "auto".into(),
                custom_executable: None,
                args: "/q".into(),
                label: None,
            },
        )
        .unwrap();
        assert_eq!(prog_bat, "cmd.exe");
        assert_eq!(args_bat[0], "/K");
        assert_eq!(args_bat[2], "/q");

        let (_prog_cargo, args_cargo, summary_cargo) = resolve_build_invocation(
            repo_dir.path(),
            &CustomBuildConfig {
                script_path: String::new(),
                runner: "cargo".into(),
                custom_executable: None,
                args: "build --release".into(),
                label: None,
            },
        )
        .unwrap();
        assert!(summary_cargo.contains("cargo build --release"));
        assert!(
            args_cargo
                .last()
                .unwrap()
                .contains("'cargo' 'build' '--release'")
        );

        let (_prog_custom, args_custom, summary_custom) = resolve_build_invocation(
            repo_dir.path(),
            &CustomBuildConfig {
                script_path: "build.ps1".into(),
                runner: "custom".into(),
                custom_executable: Some("ninja".into()),
                args: "-j8".into(),
                label: None,
            },
        )
        .unwrap();
        assert!(summary_custom.contains("ninja"));
        assert!(args_custom.last().unwrap().contains("'ninja'"));
    }
}
