//! Multi-Store Game Library Detection & Launcher Actions (Epic Games, GOG, EA, Ubisoft)
//!
//! - Completely isolated from `src/steam_profile.rs` (zero touches to Steam Profile & Library).
//! - Native Windows registry, launcher config, `.info`/`.egstore` metadata, shallow fixed-drive
//!   discovery, and user-managed custom library folders (`game_stores_config.json`).
//! - Direct DRM-free `.exe` launch for GOG (and local exe when available); validated store
//!   protocol URIs for Epic (`com.epicgames.launcher://`), EA (`origin2://`), and Ubisoft (`uplay://`).
//! - In-app WinGet installation for missing store clients (`EpicGames.EpicGamesLauncher`,
//!   `GOG.Galaxy`, `ElectronicArts.EADesktop`, `Ubisoft.Connect`).

use crate::{dashboard_actions, secrets};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
};
use winreg::{
    RegKey,
    enums::{HKEY_LOCAL_MACHINE, KEY_READ},
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const MAX_SIZE_WALK_FILES: usize = 4000;
const CONFIG_FILE: &str = "game_stores_config.json";

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
struct GameStoresConfig {
    #[serde(default)]
    custom_dirs: HashMap<String, Vec<String>>,
}

fn config_path(dir: Option<&Path>) -> Option<PathBuf> {
    dir.map(|d| d.join(CONFIG_FILE))
}

fn load_config(dir: Option<&Path>) -> GameStoresConfig {
    let Some(path) = config_path(dir) else {
        return GameStoresConfig::default();
    };
    let Ok(raw) = fs::read_to_string(path) else {
        return GameStoresConfig::default();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

fn save_config(dir: Option<&Path>, cfg: &GameStoresConfig) -> Result<(), String> {
    let Some(path) = config_path(dir) else {
        return Err("Preferences directory is unavailable.".into());
    };
    secrets::write_json_atomic(&path, cfg);
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreGameEntry {
    pub store_id: String,
    pub store_name: String,
    pub game_id: String,
    pub name: String,
    pub installed: bool,
    pub size_on_disk: u64,
    pub version: Option<String>,
    pub install_path: Option<String>,
    pub exe_path: Option<String>,
    pub launch_uri: Option<String>,
    pub library_drive: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreProviderInfo {
    pub id: String,
    pub name: String,
    pub installed: bool,
    pub client_path: Option<String>,
    pub winget_id: String,
    pub custom_dirs: Vec<String>,
    pub games: Vec<StoreGameEntry>,
    pub total_installed_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameStoresSnapshot {
    pub stores: Vec<StoreProviderInfo>,
    pub total_installed: usize,
    pub total_installed_bytes: u64,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GameStoreAction {
    InstallStore {
        store_id: String,
    },
    OpenStoreClient {
        store_id: String,
    },
    AddLibraryFolder {
        store_id: String,
        path: String,
    },
    RemoveLibraryFolder {
        store_id: String,
        path: String,
    },
    LaunchGame {
        store_id: String,
        game_id: String,
        exe_path: Option<String>,
        launch_uri: Option<String>,
    },
    OpenInstallFolder {
        path: String,
    },
}

fn drive_label(path: &Path) -> Option<String> {
    let s = path.to_string_lossy();
    let bytes = s.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' {
        Some(format!("{}:", (bytes[0] as char).to_ascii_uppercase()))
    } else {
        None
    }
}

fn mounted_drive_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for letter in b'C'..=b'Z' {
        let p = PathBuf::from(format!("{}:\\", letter as char));
        if p.is_dir() {
            roots.push(p);
        }
    }
    roots
}

fn collect_drive_candidates(rel_paths: &[&str]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for drive in mounted_drive_roots() {
        for rel in rel_paths {
            let p = drive.join(rel);
            if p.is_dir() {
                out.push(p);
            }
        }
    }
    out
}

fn is_ignored_exe_name(name_low: &str) -> bool {
    name_low.contains("unins")
        || name_low.contains("crash")
        || name_low.contains("redist")
        || name_low.contains("vc_redist")
        || name_low.contains("dxsetup")
        || name_low.contains("ue4prereq")
        || name_low.contains("setup")
        || name_low.contains("unitycrashhandler")
        || name_low.contains("easyanticheat")
        || name_low.contains("battleye")
}

fn find_primary_exe(dir: &Path) -> Option<String> {
    let search_dirs = [
        dir.to_path_buf(),
        dir.join("Bin"),
        dir.join("bin"),
        dir.join("Binaries").join("Win64"),
        dir.join("Game"),
    ];
    let mut best: Option<(u64, PathBuf)> = None;
    for sd in search_dirs {
        let Ok(entries) = fs::read_dir(&sd) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            if !p
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
            {
                continue;
            }
            let name_low = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if is_ignored_exe_name(&name_low) {
                continue;
            }
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            let score = if name_low == "launcher.exe" {
                size.saturating_add(1)
            } else {
                size
            };
            if best.as_ref().is_none_or(|(b, _)| score > *b) {
                best = Some((score, p));
            }
        }
        if best.is_some() {
            break;
        }
    }
    best.map(|(_, p)| p.to_string_lossy().into_owned())
}

fn dir_size_bounded(root: &Path) -> u64 {
    if !root.is_dir() {
        return 0;
    }
    let mut total: u64 = 0;
    let mut seen_files: usize = 0;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if seen_files >= MAX_SIZE_WALK_FILES {
                return total;
            }
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_dir() {
                stack.push(entry.path());
            } else if ft.is_file() {
                seen_files += 1;
                if let Ok(meta) = entry.metadata() {
                    total = total.saturating_add(meta.len());
                }
            }
        }
    }
    total
}

fn store_winget_id(store_id: &str) -> Option<(&'static str, &'static str)> {
    match store_id.trim().to_ascii_lowercase().as_str() {
        "epic" => Some(("Epic Games Launcher", "EpicGames.EpicGamesLauncher")),
        "gog" => Some(("GOG GALAXY", "GOG.Galaxy")),
        "ea" => Some(("EA app", "ElectronicArts.EADesktop")),
        "ubisoft" => Some(("Ubisoft Connect", "Ubisoft.Connect")),
        _ => None,
    }
}

fn store_launcher_meta(store_id: &str) -> Option<(&'static str, &'static str)> {
    match store_id.trim().to_ascii_lowercase().as_str() {
        "steam" => Some(("Steam", "steam://open/main")),
        "epic" => Some(("Epic Games Launcher", "com.epicgames.launcher://")),
        "gog" => Some(("GOG Galaxy", "goggalaxy://")),
        "ea" => Some(("EA app", "origin2://")),
        "ubisoft" => Some(("Ubisoft Connect", "uplay://")),
        _ => None,
    }
}

fn open_store_client(store_id: &str) -> Result<String, String> {
    let key = store_id.trim().to_ascii_lowercase();
    let (label, fallback_uri) =
        store_launcher_meta(&key).ok_or_else(|| format!("Unsupported game store: {store_id}"))?;
    let exe_candidate: Option<PathBuf> = match key.as_str() {
        "steam" => crate::steam_profile::detect_steam_path().map(|p| p.join("steam.exe")),
        "epic" => scan_epic_store(&[]).client_path.map(PathBuf::from),
        "gog" => scan_gog_store(&[]).client_path.map(PathBuf::from),
        "ea" => scan_ea_store(&[]).client_path.map(PathBuf::from),
        "ubisoft" => scan_ubisoft_store(&[]).client_path.map(PathBuf::from),
        _ => None,
    };
    if let Some(exe) = exe_candidate.filter(|p| p.is_file()) {
        let mut cmd = Command::new(&exe);
        if let Some(parent) = exe.parent() {
            cmd.current_dir(parent);
        }
        cmd.spawn()
            .map_err(|e| format!("Failed opening {label}: {e}"))?;
        return Ok(format!("Opened {label}."));
    }
    dashboard_actions::shell_open(fallback_uri, None, false)?;
    Ok(format!("Opened {label}."))
}

fn is_allowed_launch_uri(uri: &str) -> bool {
    let low = uri.trim().to_ascii_lowercase();
    low.starts_with("com.epicgames.launcher://")
        || low.starts_with("origin2://")
        || low.starts_with("uplay://")
}

fn reg_get_string(root: &RegKey, subkey: &str, value_name: &str) -> Option<String> {
    root.open_subkey_with_flags(subkey, KEY_READ)
        .ok()
        .and_then(|k| k.get_value::<String, _>(value_name).ok())
        .map(|s| s.trim().trim_matches('"').to_owned())
        .filter(|s| !s.is_empty())
}

fn norm_path_key(p: &Path) -> String {
    p.to_string_lossy()
        .trim_end_matches(['\\', '/'])
        .to_ascii_lowercase()
}

fn folder_display_name(dir: &Path) -> String {
    dir.file_name()
        .and_then(|n| n.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Unknown Game")
        .to_owned()
}

fn is_custom_dir_match(path: &Path, custom_dirs: &[String]) -> bool {
    let key = norm_path_key(path);
    custom_dirs
        .iter()
        .any(|d| norm_path_key(Path::new(d)) == key)
}

fn dedup_roots(roots: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for p in roots {
        if p.is_dir() && seen.insert(norm_path_key(&p)) {
            out.push(p);
        }
    }
    out
}

// =========================================================================
// 1. EPIC GAMES
// =========================================================================

fn parse_epic_manifest_json(raw: &str) -> Option<StoreGameEntry> {
    let val: serde_json::Value = serde_json::from_str(raw).ok()?;
    if val["bIsIncompleteInstall"].as_bool() == Some(true) {
        return None;
    }
    let name = val["DisplayName"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_owned();
    let app_name = val["AppName"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&name)
        .to_owned();
    let ns = val["CatalogNamespace"].as_str().unwrap_or("").trim();
    let item_id = val["CatalogItemId"].as_str().unwrap_or("").trim();
    let install_loc = val["InstallLocation"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    let size_on_disk = val["InstallSize"].as_u64().unwrap_or(0);
    let version = val["AppVersionString"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let launch_uri = if !ns.is_empty() && !item_id.is_empty() {
        format!("com.epicgames.launcher://apps/{ns}%3A{item_id}%3A{app_name}?action=launch&silent=true")
    } else {
        format!("com.epicgames.launcher://apps/{app_name}?action=launch&silent=true")
    };
    let library_drive = install_loc.as_deref().and_then(drive_label);
    let install_path = install_loc.map(|p| p.to_string_lossy().into_owned());

    Some(StoreGameEntry {
        store_id: "epic".into(),
        store_name: "Epic Games".into(),
        game_id: app_name,
        name,
        installed: true,
        size_on_disk,
        version,
        install_path,
        exe_path: None,
        launch_uri: Some(launch_uri),
        library_drive,
    })
}

fn scan_epic_store(custom_dirs: &[String]) -> StoreProviderInfo {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let mut manifests_dir = PathBuf::from(r"C:\ProgramData\Epic\EpicGamesLauncher\Data\Manifests");
    if let Some(app_data) = reg_get_string(
        &hklm,
        r"SOFTWARE\WOW6432Node\Epic Games\EpicGamesLauncher",
        "AppDataPath",
    ) {
        let cand = PathBuf::from(app_data).join("Manifests");
        if cand.is_dir() {
            manifests_dir = cand;
        }
    }

    let client_candidates = [
        r"C:\Program Files (x86)\Epic Games\Launcher\Portal\Binaries\Win64\EpicGamesLauncher.exe",
        r"C:\Program Files (x86)\Epic Games\Launcher\Portal\Binaries\Win32\EpicGamesLauncher.exe",
        r"C:\Program Files\Epic Games\Launcher\Portal\Binaries\Win64\EpicGamesLauncher.exe",
    ];
    let client_path = client_candidates
        .iter()
        .map(PathBuf::from)
        .find(|p| p.is_file())
        .map(|p| p.to_string_lossy().into_owned());

    let mut games = Vec::new();
    let mut seen_ids = HashSet::new();
    let mut seen_paths = HashSet::new();
    if let Ok(entries) = fs::read_dir(&manifests_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("item"))
                && let Ok(raw) = fs::read_to_string(&p)
                && let Some(mut game) = parse_epic_manifest_json(&raw)
                && seen_ids.insert(game.game_id.to_ascii_lowercase())
            {
                if let Some(ref loc) = game.install_path {
                    seen_paths.insert(norm_path_key(Path::new(loc)));
                    if game.size_on_disk == 0 {
                        game.size_on_disk = dir_size_bounded(Path::new(loc));
                    }
                }
                games.push(game);
            }
        }
    }

    // Fallback shallow scan for orphaned Epic game folders (e.g. after Windows reset) and custom dirs.
    let mut roots = collect_drive_candidates(&[
        "Epic Games",
        r"Program Files\Epic Games",
        r"Program Files (x86)\Epic Games",
        r"Games\Epic Games",
    ]);
    for d in custom_dirs {
        roots.push(PathBuf::from(d));
    }
    let mut inspect_epic_dir = |dir: &Path, allow_without_marker: bool| {
        if !dir.is_dir() {
            return;
        }
        let low_name = folder_display_name(dir).to_ascii_lowercase();
        if low_name == "launcher" || low_name == "directxredist" || low_name == ".egstore" {
            return;
        }
        let has_egstore = dir.join(".egstore").is_dir();
        if !has_egstore && !allow_without_marker {
            return;
        }
        let pkey = norm_path_key(dir);
        if !seen_paths.insert(pkey) {
            return;
        }
        let exe_path = find_primary_exe(dir);
        if !has_egstore && exe_path.is_none() {
            return;
        }
        let name = folder_display_name(dir);
        games.push(StoreGameEntry {
            store_id: "epic".into(),
            store_name: "Epic Games".into(),
            game_id: name.clone(),
            name,
            installed: true,
            size_on_disk: dir_size_bounded(dir),
            version: None,
            install_path: Some(dir.to_string_lossy().into_owned()),
            exe_path,
            launch_uri: None,
            library_drive: drive_label(dir),
        });
    };
    for root in dedup_roots(roots) {
        let is_custom = is_custom_dir_match(&root, custom_dirs);
        inspect_epic_dir(&root, false);
        if let Ok(children) = fs::read_dir(&root) {
            for child in children.flatten() {
                let p = child.path();
                if p.is_dir() {
                    inspect_epic_dir(&p, is_custom);
                }
            }
        }
    }

    games.sort_by_key(|g| g.name.to_ascii_lowercase());
    let total_installed_bytes = games.iter().map(|g| g.size_on_disk).sum();
    let installed = client_path.is_some() || manifests_dir.is_dir() || !games.is_empty();

    StoreProviderInfo {
        id: "epic".into(),
        name: "Epic Games".into(),
        installed,
        client_path,
        winget_id: "EpicGames.EpicGamesLauncher".into(),
        custom_dirs: custom_dirs.to_vec(),
        games,
        total_installed_bytes,
    }
}

// =========================================================================
// 2. GOG (Registry + Galaxy config.json + goggame-*.info + Custom Folders)
// =========================================================================

fn parse_gog_galaxy_config_dirs(raw: &str) -> Vec<PathBuf> {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(raw) else {
        return Vec::new();
    };
    let mut dirs = Vec::new();
    if let Some(lib) = val["libraryPath"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        dirs.push(PathBuf::from(lib));
    }
    if let Some(arr) = val["installationPaths"].as_array() {
        for item in arr {
            if let Some(s) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                dirs.push(PathBuf::from(s));
            }
        }
    }
    dirs
}

fn normalize_rel_task_path(game_dir: &Path, raw: &str) -> PathBuf {
    let cleaned = raw.trim().replace('/', "\\");
    let mut parts = Vec::new();
    for seg in cleaned.split('\\') {
        if !seg.is_empty() && seg != "." {
            parts.push(seg);
        }
    }
    let mut out = game_dir.to_path_buf();
    for seg in parts {
        out.push(seg);
    }
    out
}

fn parse_gog_info_json(raw: &str, game_dir: &Path) -> Option<StoreGameEntry> {
    let val: serde_json::Value = serde_json::from_str(raw).ok()?;
    let name = val["name"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_owned();
    let game_id = val["gameId"]
        .as_str()
        .or_else(|| val["rootGameId"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&name)
        .to_owned();

    let mut primary_exe: Option<String> = None;
    let mut game_cat_exe: Option<String> = None;
    let mut any_exe: Option<String> = None;
    if let Some(tasks) = val["playTasks"].as_array() {
        for task in tasks {
            let task_type = task["type"].as_str().unwrap_or("");
            if !task_type.eq_ignore_ascii_case("FileTask") {
                continue;
            }
            let Some(rel_path) = task["path"].as_str().map(str::trim).filter(|s| !s.is_empty())
            else {
                continue;
            };
            if !rel_path.to_ascii_lowercase().ends_with(".exe") {
                continue;
            }
            let resolved = normalize_rel_task_path(game_dir, rel_path);
            let resolved_str = resolved.to_string_lossy().into_owned();
            if task["isPrimary"].as_bool() == Some(true) && primary_exe.is_none() {
                primary_exe = Some(resolved_str.clone());
            }
            if task["category"]
                .as_str()
                .is_some_and(|c| c.eq_ignore_ascii_case("game"))
                && game_cat_exe.is_none()
            {
                game_cat_exe = Some(resolved_str.clone());
            }
            if any_exe.is_none() {
                any_exe = Some(resolved_str);
            }
        }
    }

    let exe_path = [primary_exe, game_cat_exe, any_exe]
        .into_iter()
        .flatten()
        .find(|p| Path::new(p).is_file())
        .or_else(|| find_primary_exe(game_dir));

    let version = val["version"].as_u64().map(|v| format!("v{v}"));
    let size_on_disk = dir_size_bounded(game_dir);
    let library_drive = drive_label(game_dir);

    Some(StoreGameEntry {
        store_id: "gog".into(),
        store_name: "GOG".into(),
        game_id,
        name,
        installed: true,
        size_on_disk,
        version,
        install_path: Some(game_dir.to_string_lossy().into_owned()),
        exe_path,
        launch_uri: None,
        library_drive,
    })
}

fn find_gog_info_file(dir: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if name.starts_with("goggame-") && name.ends_with(".info") && entry.path().is_file() {
            return Some(entry.path());
        }
    }
    None
}

fn scan_gog_store(custom_dirs: &[String]) -> StoreProviderInfo {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let client_path = reg_get_string(
        &hklm,
        r"SOFTWARE\WOW6432Node\GOG.com\GalaxyClient\paths",
        "client",
    )
    .map(|dir| PathBuf::from(dir).join("GalaxyClient.exe"))
    .filter(|p| p.is_file())
    .or_else(|| {
        [
            r"C:\Program Files (x86)\GOG Galaxy\GalaxyClient.exe",
            r"C:\Program Files\GOG Galaxy\GalaxyClient.exe",
        ]
        .iter()
        .map(PathBuf::from)
        .find(|p| p.is_file())
    })
    .map(|p| p.to_string_lossy().into_owned());

    let mut games = Vec::new();
    let mut seen_ids = HashSet::new();
    let mut seen_paths = HashSet::new();

    for root_key in [
        r"SOFTWARE\WOW6432Node\GOG.com\Games",
        r"SOFTWARE\GOG.com\Games",
    ] {
        let Ok(games_key) = hklm.open_subkey_with_flags(root_key, KEY_READ) else {
            continue;
        };
        for sub_name in games_key.enum_keys().flatten() {
            let Ok(k) = games_key.open_subkey_with_flags(&sub_name, KEY_READ) else {
                continue;
            };
            let game_id = k
                .get_value::<String, _>("gameID")
                .ok()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| sub_name.clone());
            if !seen_ids.insert(game_id.to_ascii_lowercase()) {
                continue;
            }
            let name = k
                .get_value::<String, _>("gameName")
                .or_else(|_| k.get_value::<String, _>("GAMENAME"))
                .ok()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| format!("GOG Game {game_id}"));
            let path = k
                .get_value::<String, _>("path")
                .or_else(|_| k.get_value::<String, _>("PATH"))
                .ok()
                .map(|s| s.trim().trim_matches('"').to_owned())
                .filter(|s| !s.is_empty());
            let exe = k
                .get_value::<String, _>("exe")
                .or_else(|_| k.get_value::<String, _>("EXE"))
                .ok()
                .map(|s| s.trim().trim_matches('"').to_owned())
                .filter(|s| !s.is_empty())
                .filter(|s| Path::new(s).is_file());
            let version = k
                .get_value::<String, _>("ver")
                .ok()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty());

            let install_exists = path.as_deref().is_some_and(|p| Path::new(p).is_dir());
            if !install_exists && exe.is_none() {
                continue;
            }
            if let Some(ref p) = path {
                seen_paths.insert(norm_path_key(Path::new(p)));
            }
            let size_on_disk = path
                .as_deref()
                .map(|p| dir_size_bounded(Path::new(p)))
                .unwrap_or(0);
            let library_drive = path.as_deref().and_then(|p| drive_label(Path::new(p)));

            games.push(StoreGameEntry {
                store_id: "gog".into(),
                store_name: "GOG".into(),
                game_id,
                name,
                installed: true,
                size_on_disk,
                version,
                install_path: path,
                exe_path: exe,
                launch_uri: None,
                library_drive,
            });
        }
    }

    // Collect roots from GOG Galaxy config.json, common fixed-drive folders, and user custom dirs.
    let mut roots = Vec::new();
    if let Ok(raw_cfg) = fs::read_to_string(r"C:\ProgramData\GOG.com\Galaxy\config.json") {
        roots.extend(parse_gog_galaxy_config_dirs(&raw_cfg));
    }
    roots.extend(collect_drive_candidates(&[
        "GOG Games",
        r"Program Files\GOG Games",
        r"Program Files (x86)\GOG Games",
        r"Games\GOG Games",
        r"Program Files\GOG Galaxy\Games",
        r"Program Files (x86)\GOG Galaxy\Games",
    ]));
    for d in custom_dirs {
        roots.push(PathBuf::from(d));
    }

    let mut inspect_gog_dir = |dir: &Path, allow_without_info: bool| {
        if !dir.is_dir() {
            return;
        }
        let pkey = norm_path_key(dir);
        if seen_paths.contains(&pkey) {
            return;
        }
        if let Some(info_path) = find_gog_info_file(dir)
            && let Ok(raw) = fs::read_to_string(&info_path)
            && let Some(game) = parse_gog_info_json(&raw, dir)
            && seen_ids.insert(game.game_id.to_ascii_lowercase())
        {
            seen_paths.insert(pkey);
            games.push(game);
            return;
        }
        if allow_without_info && let Some(exe_path) = find_primary_exe(dir) {
            let name = folder_display_name(dir);
            if seen_ids.insert(format!("custom:{pkey}")) {
                seen_paths.insert(pkey);
                games.push(StoreGameEntry {
                    store_id: "gog".into(),
                    store_name: "GOG".into(),
                    game_id: name.clone(),
                    name,
                    installed: true,
                    size_on_disk: dir_size_bounded(dir),
                    version: None,
                    install_path: Some(dir.to_string_lossy().into_owned()),
                    exe_path: Some(exe_path),
                    launch_uri: None,
                    library_drive: drive_label(dir),
                });
            }
        }
    };

    for root in dedup_roots(roots) {
        let is_custom = is_custom_dir_match(&root, custom_dirs);
        inspect_gog_dir(&root, false);
        if let Ok(children) = fs::read_dir(&root) {
            for child in children.flatten() {
                let p = child.path();
                if p.is_dir() {
                    inspect_gog_dir(&p, is_custom);
                }
            }
        }
    }

    games.sort_by_key(|g| g.name.to_ascii_lowercase());
    let total_installed_bytes = games.iter().map(|g| g.size_on_disk).sum();
    let installed = client_path.is_some() || !games.is_empty();

    StoreProviderInfo {
        id: "gog".into(),
        name: "GOG".into(),
        installed,
        client_path,
        winget_id: "GOG.Galaxy".into(),
        custom_dirs: custom_dirs.to_vec(),
        games,
        total_installed_bytes,
    }
}

// =========================================================================
// 3. EA APP / ORIGIN
// =========================================================================

fn scan_ea_store(custom_dirs: &[String]) -> StoreProviderInfo {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let client_path = reg_get_string(
        &hklm,
        r"SOFTWARE\WOW6432Node\Electronic Arts\EA Desktop",
        "ClientPath",
    )
    .filter(|p| Path::new(p).is_file())
    .or_else(|| {
        reg_get_string(
            &hklm,
            r"SOFTWARE\WOW6432Node\Electronic Arts\EA Desktop",
            "InstallLocation",
        )
        .map(|d| PathBuf::from(d).join("EA Desktop").join("EADesktop.exe"))
        .filter(|p| p.is_file())
        .map(|p| p.to_string_lossy().into_owned())
    })
    .or_else(|| {
        [
            r"C:\Program Files\Electronic Arts\EA Desktop\EA Desktop\EADesktop.exe",
            r"C:\Program Files (x86)\Origin\Origin.exe",
        ]
        .iter()
        .map(PathBuf::from)
        .find(|p| p.is_file())
        .map(|p| p.to_string_lossy().into_owned())
    });

    let mut games = Vec::new();
    let mut seen_paths = HashSet::new();

    for root_key in [
        r"SOFTWARE\WOW6432Node\EA Games",
        r"SOFTWARE\EA Games",
        r"SOFTWARE\WOW6432Node\Origin Games",
    ] {
        let Ok(ea_key) = hklm.open_subkey_with_flags(root_key, KEY_READ) else {
            continue;
        };
        for sub_name in ea_key.enum_keys().flatten() {
            let Ok(k) = ea_key.open_subkey_with_flags(&sub_name, KEY_READ) else {
                continue;
            };
            let Some(install_dir) = k
                .get_value::<String, _>("Install Dir")
                .or_else(|_| k.get_value::<String, _>("InstallDir"))
                .ok()
                .map(|s| s.trim().trim_matches('"').trim_end_matches('\\').to_owned())
                .filter(|s| !s.is_empty() && Path::new(s).is_dir())
            else {
                continue;
            };
            if !seen_paths.insert(norm_path_key(Path::new(&install_dir))) {
                continue;
            }
            let name = k
                .get_value::<String, _>("DisplayName")
                .ok()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| sub_name.clone());
            let content_id = k
                .get_value::<String, _>("ContentId")
                .or_else(|_| k.get_value::<String, _>("OfferId"))
                .ok()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty());
            let launch_uri = content_id
                .as_deref()
                .map(|cid| format!("origin2://game/launch?offerIds={cid}"));
            let game_id = content_id.unwrap_or_else(|| sub_name.clone());
            let size_on_disk = dir_size_bounded(Path::new(&install_dir));
            let library_drive = drive_label(Path::new(&install_dir));

            games.push(StoreGameEntry {
                store_id: "ea".into(),
                store_name: "EA".into(),
                game_id,
                name,
                installed: true,
                size_on_disk,
                version: None,
                install_path: Some(install_dir),
                exe_path: None,
                launch_uri,
                library_drive,
            });
        }
    }

    for un_root in [
        r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
    ] {
        let Ok(uk) = hklm.open_subkey_with_flags(un_root, KEY_READ) else {
            continue;
        };
        for sub_name in uk.enum_keys().flatten() {
            let Ok(k) = uk.open_subkey_with_flags(&sub_name, KEY_READ) else {
                continue;
            };
            let pub_str = k.get_value::<String, _>("Publisher").unwrap_or_default();
            if !pub_str.to_ascii_lowercase().contains("electronic arts") {
                continue;
            }
            let name = k
                .get_value::<String, _>("DisplayName")
                .unwrap_or_default()
                .trim()
                .to_owned();
            if name.is_empty()
                || name.eq_ignore_ascii_case("EA app")
                || name.eq_ignore_ascii_case("Origin")
                || name.to_ascii_lowercase().contains("ea anticheat")
            {
                continue;
            }
            let Some(install_dir) = k
                .get_value::<String, _>("InstallLocation")
                .ok()
                .map(|s| s.trim().trim_matches('"').trim_end_matches('\\').to_owned())
                .filter(|s| !s.is_empty() && Path::new(s).is_dir())
            else {
                continue;
            };
            if !seen_paths.insert(norm_path_key(Path::new(&install_dir))) {
                continue;
            }
            let version = k
                .get_value::<String, _>("DisplayVersion")
                .ok()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty());
            let size_on_disk = dir_size_bounded(Path::new(&install_dir));
            let library_drive = drive_label(Path::new(&install_dir));
            games.push(StoreGameEntry {
                store_id: "ea".into(),
                store_name: "EA".into(),
                game_id: sub_name,
                name,
                installed: true,
                size_on_disk,
                version,
                install_path: Some(install_dir),
                exe_path: None,
                launch_uri: None,
                library_drive,
            });
        }
    }

    let mut roots = collect_drive_candidates(&[
        "EA Games",
        r"Program Files\EA Games",
        r"Games\EA Games",
        "Origin Games",
    ]);
    for d in custom_dirs {
        roots.push(PathBuf::from(d));
    }
    for root in dedup_roots(roots) {
        let is_custom = is_custom_dir_match(&root, custom_dirs);
        if let Ok(children) = fs::read_dir(&root) {
            for child in children.flatten() {
                let p = child.path();
                if !p.is_dir() {
                    continue;
                }
                let has_marker = p.join("__Installer").is_dir();
                let exe_path = find_primary_exe(&p);
                if !has_marker && !(is_custom && exe_path.is_some()) {
                    continue;
                }
                let pkey = norm_path_key(&p);
                if !seen_paths.insert(pkey) {
                    continue;
                }
                let name = folder_display_name(&p);
                games.push(StoreGameEntry {
                    store_id: "ea".into(),
                    store_name: "EA".into(),
                    game_id: name.clone(),
                    name,
                    installed: true,
                    size_on_disk: dir_size_bounded(&p),
                    version: None,
                    install_path: Some(p.to_string_lossy().into_owned()),
                    exe_path,
                    launch_uri: None,
                    library_drive: drive_label(&p),
                });
            }
        }
    }

    games.sort_by_key(|g| g.name.to_ascii_lowercase());
    let total_installed_bytes = games.iter().map(|g| g.size_on_disk).sum();
    let installed = client_path.is_some() || !games.is_empty();

    StoreProviderInfo {
        id: "ea".into(),
        name: "EA".into(),
        installed,
        client_path,
        winget_id: "ElectronicArts.EADesktop".into(),
        custom_dirs: custom_dirs.to_vec(),
        games,
        total_installed_bytes,
    }
}

// =========================================================================
// 4. UBISOFT CONNECT
// =========================================================================

fn scan_ubisoft_store(custom_dirs: &[String]) -> StoreProviderInfo {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let client_path = reg_get_string(&hklm, r"SOFTWARE\WOW6432Node\Ubisoft\Launcher", "InstallDir")
        .map(|d| PathBuf::from(d).join("UbisoftConnect.exe"))
        .filter(|p| p.is_file())
        .or_else(|| {
            [
                r"C:\Program Files (x86)\Ubisoft\Ubisoft Game Launcher\UbisoftConnect.exe",
                r"C:\Program Files\Ubisoft\Ubisoft Game Launcher\UbisoftConnect.exe",
            ]
            .iter()
            .map(PathBuf::from)
            .find(|p| p.is_file())
        })
        .map(|p| p.to_string_lossy().into_owned());

    let mut games = Vec::new();
    let mut seen = HashSet::new();
    let mut seen_paths = HashSet::new();
    if let Ok(inst_key) =
        hklm.open_subkey_with_flags(r"SOFTWARE\WOW6432Node\Ubisoft\Launcher\Installs", KEY_READ)
    {
        for id in inst_key.enum_keys().flatten() {
            if !seen.insert(id.clone()) {
                continue;
            }
            let Ok(k) = inst_key.open_subkey_with_flags(&id, KEY_READ) else {
                continue;
            };
            let Some(install_dir) = k
                .get_value::<String, _>("InstallDir")
                .ok()
                .map(|s| {
                    s.trim()
                        .replace('/', "\\")
                        .trim_matches('"')
                        .trim_end_matches('\\')
                        .to_owned()
                })
                .filter(|s| !s.is_empty() && Path::new(s).is_dir())
            else {
                continue;
            };
            seen_paths.insert(norm_path_key(Path::new(&install_dir)));
            let un_sub = format!(
                r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\Uplay Install {id}"
            );
            let name = reg_get_string(&hklm, &un_sub, "DisplayName")
                .or_else(|| {
                    Path::new(&install_dir)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(str::to_owned)
                })
                .unwrap_or_else(|| format!("Ubisoft Game {id}"));
            let version = reg_get_string(&hklm, &un_sub, "DisplayVersion");
            let size_on_disk = dir_size_bounded(Path::new(&install_dir));
            let library_drive = drive_label(Path::new(&install_dir));

            games.push(StoreGameEntry {
                store_id: "ubisoft".into(),
                store_name: "Ubisoft".into(),
                game_id: id.clone(),
                name,
                installed: true,
                size_on_disk,
                version,
                install_path: Some(install_dir),
                exe_path: None,
                launch_uri: Some(format!("uplay://launch/{id}/0")),
                library_drive,
            });
        }
    }

    let mut roots = collect_drive_candidates(&[
        "Ubisoft",
        r"Ubisoft Game Launcher\games",
        r"Program Files (x86)\Ubisoft\Ubisoft Game Launcher\games",
        r"Games\Ubisoft",
    ]);
    for d in custom_dirs {
        roots.push(PathBuf::from(d));
    }
    for root in dedup_roots(roots) {
        let is_custom = is_custom_dir_match(&root, custom_dirs);
        if let Ok(children) = fs::read_dir(&root) {
            for child in children.flatten() {
                let p = child.path();
                if !p.is_dir() {
                    continue;
                }
                let has_marker = p.join("uplay_install.state").is_file();
                let exe_path = find_primary_exe(&p);
                if !has_marker && !(is_custom && exe_path.is_some()) {
                    continue;
                }
                let pkey = norm_path_key(&p);
                if !seen_paths.insert(pkey) {
                    continue;
                }
                let name = folder_display_name(&p);
                games.push(StoreGameEntry {
                    store_id: "ubisoft".into(),
                    store_name: "Ubisoft".into(),
                    game_id: name.clone(),
                    name,
                    installed: true,
                    size_on_disk: dir_size_bounded(&p),
                    version: None,
                    install_path: Some(p.to_string_lossy().into_owned()),
                    exe_path,
                    launch_uri: None,
                    library_drive: drive_label(&p),
                });
            }
        }
    }

    games.sort_by_key(|g| g.name.to_ascii_lowercase());
    let total_installed_bytes = games.iter().map(|g| g.size_on_disk).sum();
    let installed = client_path.is_some() || !games.is_empty();

    StoreProviderInfo {
        id: "ubisoft".into(),
        name: "Ubisoft".into(),
        installed,
        client_path,
        winget_id: "Ubisoft.Connect".into(),
        custom_dirs: custom_dirs.to_vec(),
        games,
        total_installed_bytes,
    }
}

// =========================================================================
// 5. SNAPSHOT & ACTIONS
// =========================================================================

pub fn load_snapshot(dir: Option<&Path>) -> GameStoresSnapshot {
    let cfg = load_config(dir);
    let dirs_for = |id: &str| cfg.custom_dirs.get(id).map(Vec::as_slice).unwrap_or(&[]);
    let stores = vec![
        scan_epic_store(dirs_for("epic")),
        scan_gog_store(dirs_for("gog")),
        scan_ea_store(dirs_for("ea")),
        scan_ubisoft_store(dirs_for("ubisoft")),
    ];
    let total_installed = stores.iter().map(|s| s.games.len()).sum();
    let total_installed_bytes = stores.iter().map(|s| s.total_installed_bytes).sum();
    GameStoresSnapshot {
        stores,
        total_installed,
        total_installed_bytes,
    }
}

pub fn execute(dir: Option<&Path>, action: GameStoreAction) -> Result<String, String> {
    match action {
        GameStoreAction::InstallStore { store_id } => {
            let (label, winget_id) = store_winget_id(&store_id)
                .ok_or_else(|| format!("Unsupported game store: {store_id}"))?;
            let out = Command::new("winget.exe")
                .args([
                    "install",
                    "--id",
                    winget_id,
                    "--source",
                    "winget",
                    "--accept-package-agreements",
                    "--accept-source-agreements",
                    "--silent",
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map_err(|e| format!("Failed starting winget.exe: {e}"))?;
            if out.status.success() {
                Ok(format!("Installed {label} ({winget_id})."))
            } else {
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
                let stdout = String::from_utf8_lossy(&out.stdout).trim().to_owned();
                let detail = if !stderr.is_empty() { stderr } else { stdout };
                Err(if detail.is_empty() {
                    format!("WinGet failed installing {label} ({}).", out.status)
                } else {
                    format!("WinGet failed installing {label}: {detail}")
                })
            }
        }
        GameStoreAction::OpenStoreClient { store_id } => open_store_client(&store_id),
        GameStoreAction::AddLibraryFolder { store_id, path } => {
            let key = store_id.trim().to_ascii_lowercase();
            let (label, _) = store_winget_id(&key)
                .ok_or_else(|| format!("Unsupported game store: {store_id}"))?;
            let clean = path.trim().trim_matches('"').trim_end_matches(['\\', '/']);
            let p = Path::new(clean);
            if clean.is_empty() || !p.is_dir() {
                return Err("Selected library folder does not exist.".into());
            }
            let mut cfg = load_config(dir);
            let list = cfg.custom_dirs.entry(key).or_default();
            let pkey = norm_path_key(p);
            if list.iter().any(|existing| norm_path_key(Path::new(existing)) == pkey) {
                return Ok(format!("Folder already added for {label}."));
            }
            list.push(p.to_string_lossy().into_owned());
            save_config(dir, &cfg)?;
            Ok(format!("Added {label} library folder: {}", p.display()))
        }
        GameStoreAction::RemoveLibraryFolder { store_id, path } => {
            let key = store_id.trim().to_ascii_lowercase();
            let pkey = norm_path_key(Path::new(path.trim()));
            let mut cfg = load_config(dir);
            if let Some(list) = cfg.custom_dirs.get_mut(&key) {
                list.retain(|existing| norm_path_key(Path::new(existing)) != pkey);
                save_config(dir, &cfg)?;
            }
            Ok("Removed library folder.".into())
        }
        GameStoreAction::LaunchGame {
            store_id,
            game_id,
            exe_path,
            launch_uri,
        } => {
            if let Some(exe_raw) = exe_path.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                let p = Path::new(exe_raw);
                let is_exe = p
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("exe"));
                if is_exe && p.is_file() {
                    let mut cmd = Command::new(p);
                    if let Some(parent) = p.parent() {
                        cmd.current_dir(parent);
                    }
                    cmd.spawn()
                        .map_err(|e| format!("Failed launching {}: {e}", p.display()))?;
                    return Ok(format!("Launched {game_id} directly."));
                }
            }
            if let Some(uri) = launch_uri.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                if !is_allowed_launch_uri(uri) {
                    return Err(format!("Refusing unsupported launch URI for {store_id}."));
                }
                dashboard_actions::shell_open(uri, None, false)?;
                return Ok(format!("Launching {game_id} via {store_id}…"));
            }
            Err(format!("No runnable executable or launch URI found for {game_id}."))
        }
        GameStoreAction::OpenInstallFolder { path } => {
            let p = Path::new(path.trim());
            if !p.is_dir() {
                return Err("Game install folder was not found on disk.".into());
            }
            Command::new("explorer.exe")
                .arg(p)
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .map_err(|e| format!("Failed opening Explorer: {e}"))?;
            Ok(format!("Opened folder {}", p.display()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_epic_manifest_and_skips_incomplete_installs() {
        let valid = r#"{
            "DisplayName": "Alan Wake 2",
            "AppName": "AW2App",
            "CatalogNamespace": "ns123",
            "CatalogItemId": "item456",
            "InstallLocation": "D:\\Games\\AlanWake2",
            "InstallSize": 95000000000,
            "AppVersionString": "1.2.0",
            "bIsIncompleteInstall": false
        }"#;
        let game = parse_epic_manifest_json(valid).expect("expected parsed Epic game");
        assert_eq!(game.store_id, "epic");
        assert_eq!(game.name, "Alan Wake 2");
        assert_eq!(game.game_id, "AW2App");
        assert_eq!(game.size_on_disk, 95_000_000_000);
        assert_eq!(game.library_drive.as_deref(), Some("D:"));
        assert_eq!(
            game.launch_uri.as_deref(),
            Some("com.epicgames.launcher://apps/ns123%3Aitem456%3AAW2App?action=launch&silent=true")
        );

        let incomplete = r#"{
            "DisplayName": "Half Downloaded",
            "AppName": "HD",
            "bIsIncompleteInstall": true
        }"#;
        assert!(parse_epic_manifest_json(incomplete).is_none());
    }

    #[test]
    fn parses_gog_info_and_galaxy_config_dirs() {
        let cfg_raw = r#"{
            "libraryPath": "C:\\Program Files\\GOG Galaxy\\Games",
            "installationPaths": ["D:\\Program Files\\GoG Games", "E:\\GOG"]
        }"#;
        let dirs = parse_gog_galaxy_config_dirs(cfg_raw);
        assert_eq!(dirs.len(), 3);
        assert_eq!(dirs[0], PathBuf::from(r"C:\Program Files\GOG Galaxy\Games"));
        assert_eq!(dirs[1], PathBuf::from(r"D:\Program Files\GoG Games"));
        assert_eq!(dirs[2], PathBuf::from(r"E:\GOG"));

        let info_raw = r#"{
            "gameId": "1207658930",
            "name": "The Witcher 2 - Assassins of Kings Enhanced Edition",
            "version": 1,
            "playTasks": [
                { "category": "document", "path": "manual_en.pdf", "type": "FileTask" },
                { "category": "game", "path": "Bin//witcher2.exe", "type": "FileTask" },
                { "category": "launcher", "isPrimary": true, "path": "Launcher.exe", "type": "FileTask" }
            ]
        }"#;
        let game = parse_gog_info_json(info_raw, Path::new(r"D:\Program Files\GoG Games\The Witcher 2"))
            .expect("expected parsed GOG game");
        assert_eq!(game.store_id, "gog");
        assert_eq!(game.game_id, "1207658930");
        assert_eq!(
            game.name,
            "The Witcher 2 - Assassins of Kings Enhanced Edition"
        );
        assert_eq!(game.library_drive.as_deref(), Some("D:"));
        assert_eq!(
            normalize_rel_task_path(Path::new(r"D:\GOG\TW2"), "Bin//witcher2.exe"),
            PathBuf::from(r"D:\GOG\TW2\Bin\witcher2.exe")
        );
    }

    #[test]
    fn validates_store_winget_ids_and_launch_uri_schemes() {
        assert_eq!(
            store_winget_id("epic"),
            Some(("Epic Games Launcher", "EpicGames.EpicGamesLauncher"))
        );
        assert_eq!(store_winget_id("gog"), Some(("GOG GALAXY", "GOG.Galaxy")));
        assert_eq!(
            store_winget_id("ea"),
            Some(("EA app", "ElectronicArts.EADesktop"))
        );
        assert_eq!(
            store_winget_id("ubisoft"),
            Some(("Ubisoft Connect", "Ubisoft.Connect"))
        );
        assert_eq!(store_winget_id("unknown"), None);

        assert!(is_allowed_launch_uri("com.epicgames.launcher://apps/test"));
        assert!(is_allowed_launch_uri("origin2://game/launch?offerIds=123"));
        assert!(is_allowed_launch_uri("uplay://launch/456/0"));
        assert!(!is_allowed_launch_uri("https://evil.example.com/run"));
        assert!(!is_allowed_launch_uri("cmd://calc"));

        assert_eq!(
            store_launcher_meta("steam"),
            Some(("Steam", "steam://open/main"))
        );
        assert_eq!(
            store_launcher_meta("epic"),
            Some(("Epic Games Launcher", "com.epicgames.launcher://"))
        );
        assert_eq!(
            store_launcher_meta("gog"),
            Some(("GOG Galaxy", "goggalaxy://"))
        );
        assert_eq!(
            store_launcher_meta("ea"),
            Some(("EA app", "origin2://"))
        );
        assert_eq!(
            store_launcher_meta("ubisoft"),
            Some(("Ubisoft Connect", "uplay://"))
        );
        assert_eq!(store_launcher_meta("unknown"), None);
    }
}
