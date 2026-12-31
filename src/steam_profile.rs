//! Steam Profile & Library Telemetry + Launcher Actions
//!
//! - Zero-config local Steam detection via Windows Registry (`HKCU\Software\Valve\Steam`),
//!   `config\loginusers.vdf`, `steamapps\libraryfolders.vdf`, and `appmanifest_*.acf`.
//! - Supports any-account lookup by SteamID64, Vanity URL, or full Steam Community URL:
//!   uses the optional Steam Web API key (DPAPI-encrypted in `steam_profile.json`) when
//!   configured, or falls back to public Steam Community XML feeds.
//! - Provides 1-click `steam://rungameid/<appid>`, `steam://install/<appid>`,
//!   `steam://validate/<appid>`, and `steam://uninstall/<appid>` actions.

use crate::{dashboard_actions, secrets};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CONFIG_FILE: &str = "steam_profile.json";
const MAX_HTTP_BYTES: usize = 4 * 1024 * 1024;
const HTTP_TIMEOUT_MS: i32 = 8000;
const STALE_DAYS_SECS: u64 = 180 * 86_400;
const STEAM_ID64_BASE: u64 = 76_561_197_960_265_728;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SteamLocalAccount {
    pub steam_id: String,
    pub account_name: String,
    pub persona_name: String,
    pub most_recent: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SteamBookmark {
    pub steam_id: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SteamProfileInfo {
    pub steam_id: String,
    pub persona_name: String,
    pub profile_url: String,
    pub avatar_url: Option<String>,
    pub online_state: String,
    pub current_game: Option<String>,
    pub steam_level: Option<u32>,
    pub member_since: Option<String>,
    pub vac_banned: Option<bool>,
    pub community_banned: Option<bool>,
    pub visibility: String,
    pub is_local_account: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SteamGameEntry {
    pub app_id: u64,
    pub name: String,
    pub installed: bool,
    pub needs_update: bool,
    pub size_on_disk: u64,
    pub library_drive: Option<String>,
    pub install_path: Option<String>,
    pub playtime_minutes: u64,
    pub playtime_2weeks_minutes: u64,
    pub last_played: u64,
    pub header_image: String,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SteamLibraryMetrics {
    pub total_owned: usize,
    pub installed_count: usize,
    pub not_installed_count: usize,
    pub unplayed_count: usize,
    pub unplayed_pct: f64,
    pub total_playtime_hours: f64,
    pub recent_2weeks_hours: f64,
    pub total_installed_bytes: u64,
    pub stale_installed_count: usize,
    pub stale_installed_bytes: u64,
    pub most_played_name: Option<String>,
    pub most_played_hours: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SteamSnapshot {
    pub provider: String,
    pub steam_installed: bool,
    pub steam_path: Option<String>,
    pub has_api_key: bool,
    pub data_source: String,
    pub warning: Option<String>,
    pub local_accounts: Vec<SteamLocalAccount>,
    pub bookmarks: Vec<SteamBookmark>,
    pub profile: Option<SteamProfileInfo>,
    pub metrics: SteamLibraryMetrics,
    pub games: Vec<SteamGameEntry>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SteamAction {
    SaveApiKey { api_key: String },
    ClearApiKey,
    OpenApiKeyPage,
    LaunchGame { app_id: u64 },
    InstallGame { app_id: u64 },
    UninstallGame { app_id: u64 },
    VerifyGame { app_id: u64 },
    OpenStorePage { app_id: u64 },
    OpenProfileUrl { url: String },
    OpenInstallFolder { path: String },
    ToggleBookmark { steam_id: String, label: String },
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
struct SteamConfig {
    #[serde(default)]
    api_key: String,
    #[serde(default)]
    last_query: String,
    #[serde(default)]
    bookmarks: Vec<SteamBookmark>,
}

fn config_path(dir: Option<&Path>) -> Option<PathBuf> {
    dir.map(|d| d.join(CONFIG_FILE))
}

fn load_config(dir: Option<&Path>) -> SteamConfig {
    let Some(path) = config_path(dir) else {
        return SteamConfig::default();
    };
    let Ok(raw) = fs::read_to_string(path) else {
        return SteamConfig::default();
    };
    let mut cfg: SteamConfig = serde_json::from_str(&raw).unwrap_or_default();
    if !cfg.api_key.is_empty() {
        cfg.api_key = secrets::unprotect_secret(&cfg.api_key).unwrap_or_default();
    }
    cfg
}

fn save_config(dir: Option<&Path>, cfg: &SteamConfig) -> Result<(), String> {
    let Some(path) = config_path(dir) else {
        return Err("Preferences directory is unavailable.".into());
    };
    let mut disk = cfg.clone();
    if !disk.api_key.is_empty() {
        disk.api_key = secrets::protect_secret(&disk.api_key)?;
    }
    secrets::write_json_atomic(&path, &disk);
    Ok(())
}

// =========================================================================
// 1. LOCAL STEAM DETECTION & VDF / ACF PARSING
// =========================================================================

pub fn detect_steam_path() -> Option<PathBuf> {
    use winreg::{
        RegKey,
        enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE},
    };
    let mut cands: Vec<PathBuf> = Vec::new();
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok(key) = hkcu.open_subkey(r"Software\Valve\Steam") {
        for val_name in ["SteamPath", "InstallPath"] {
            if let Ok(raw) = key.get_value::<String, _>(val_name) {
                let trimmed = raw.trim().replace('/', "\\");
                if !trimmed.is_empty() {
                    cands.push(PathBuf::from(trimmed));
                }
            }
        }
    }
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    for sub in [r"SOFTWARE\WOW6432Node\Valve\Steam", r"SOFTWARE\Valve\Steam"] {
        if let Ok(key) = hklm.open_subkey(sub)
            && let Ok(raw) = key.get_value::<String, _>("InstallPath")
        {
            let trimmed = raw.trim().replace('/', "\\");
            if !trimmed.is_empty() {
                cands.push(PathBuf::from(trimmed));
            }
        }
    }
    for drive in ["C:", "D:", "E:", "F:"] {
        for rel in [
            r"Program Files (x86)\Steam",
            r"Program Files\Steam",
            r"Steam",
            r"Programs\Steam",
            r"Games\Steam",
        ] {
            cands.push(PathBuf::from(format!(r"{drive}\{rel}")));
        }
    }
    let mut first_dir: Option<PathBuf> = None;
    let mut seen = HashSet::new();
    for p in cands {
        let key = p.to_string_lossy().to_ascii_lowercase();
        if !seen.insert(key) || !p.is_dir() {
            continue;
        }
        if p.join("config").join("loginusers.vdf").is_file()
            || p.join("steamapps").join("libraryfolders.vdf").is_file()
        {
            return Some(p);
        }
        if first_dir.is_none() {
            first_dir = Some(p);
        }
    }
    first_dir
}

/// Parses quoted VDF key-value tokens on a single line (handles `"key"  "value"` or `"section"`).
fn parse_vdf_line_tokens(line: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '"' {
            let mut buf = String::new();
            while let Some(ch) = chars.next() {
                if ch == '\\' {
                    if let Some(esc) = chars.next() {
                        match esc {
                            'n' => buf.push('\n'),
                            't' => buf.push('\t'),
                            _ => buf.push(esc),
                        }
                    }
                } else if ch == '"' {
                    break;
                } else {
                    buf.push(ch);
                }
            }
            tokens.push(buf);
        } else if c == '/' && chars.peek() == Some(&'/') {
            break;
        }
    }
    tokens
}

fn is_steam_id64(s: &str) -> bool {
    s.len() == 17 && s.bytes().all(|b| b.is_ascii_digit()) && s.starts_with("7656")
}

fn is_likely_api_key(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn steam_id64_from_account_id(account_id: u32) -> Option<String> {
    if account_id == 0 {
        None
    } else {
        Some((STEAM_ID64_BASE + u64::from(account_id)).to_string())
    }
}

fn sanitize_saved_query(last_query: &str, api_key: &str) -> Option<String> {
    let trimmed = last_query.trim();
    if trimmed.is_empty() || is_likely_api_key(trimmed) {
        return None;
    }
    let key = api_key.trim();
    if !key.is_empty() && trimmed.eq_ignore_ascii_case(key) {
        return None;
    }
    Some(trimmed.to_owned())
}

fn detect_registry_accounts() -> Vec<SteamLocalAccount> {
    use winreg::{RegKey, enums::HKEY_CURRENT_USER};
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let auto_login = hkcu
        .open_subkey(r"Software\Valve\Steam")
        .ok()
        .and_then(|k| k.get_value::<String, _>("AutoLoginUser").ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());

    let mut out = Vec::new();
    let mut seen = HashSet::new();

    if let Ok(active_key) = hkcu.open_subkey(r"Software\Valve\Steam\ActiveProcess")
        && let Ok(active_user) = active_key.get_value::<u32, _>("ActiveUser")
        && let Some(sid) = steam_id64_from_account_id(active_user)
        && seen.insert(sid.clone())
    {
        let label = auto_login.clone().unwrap_or_else(|| "Steam User".into());
        out.push(SteamLocalAccount {
            steam_id: sid,
            account_name: label.clone(),
            persona_name: label,
            most_recent: true,
        });
    }

    if let Ok(users_key) = hkcu.open_subkey(r"Software\Valve\Steam\Users") {
        for sub_name in users_key.enum_keys().flatten() {
            if let Ok(account_id) = sub_name.parse::<u32>()
                && let Some(sid) = steam_id64_from_account_id(account_id)
                && seen.insert(sid.clone())
            {
                let label = format!("Steam User ({account_id})");
                out.push(SteamLocalAccount {
                    steam_id: sid,
                    account_name: label.clone(),
                    persona_name: label,
                    most_recent: false,
                });
            }
        }
    }

    out
}

pub fn parse_login_users(steam_path: &Path) -> Vec<SteamLocalAccount> {
    let path = steam_path.join("config").join("loginusers.vdf");
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut current_id: Option<String> = None;
    let mut acct_name = String::new();
    let mut persona = String::new();
    let mut most_recent = false;
    let mut pending_key: Option<String> = None;

    for line in raw.lines() {
        let t = line.trim();
        if t == "{" {
            depth += 1;
            if depth == 2
                && let Some(k) = pending_key.take()
                && is_steam_id64(&k)
            {
                current_id = Some(k);
                acct_name.clear();
                persona.clear();
                most_recent = false;
            }
            continue;
        }
        if t == "}" {
            if depth == 2
                && let Some(id) = current_id.take()
            {
                out.push(SteamLocalAccount {
                    steam_id: id,
                    account_name: acct_name.clone(),
                    persona_name: if persona.is_empty() {
                        acct_name.clone()
                    } else {
                        persona.clone()
                    },
                    most_recent,
                });
            }
            depth = depth.saturating_sub(1);
            pending_key = None;
            continue;
        }
        let tokens = parse_vdf_line_tokens(t);
        if tokens.len() == 1 {
            pending_key = Some(tokens[0].clone());
        } else if tokens.len() >= 2 && depth == 2 && current_id.is_some() {
            match tokens[0].to_ascii_lowercase().as_str() {
                "accountname" => acct_name = tokens[1].clone(),
                "personaname" => persona = tokens[1].clone(),
                "mostrecent" => most_recent = tokens[1] == "1",
                _ => {}
            }
        }
    }

    out.sort_by(|a, b| {
        b.most_recent
            .cmp(&a.most_recent)
            .then(a.persona_name.cmp(&b.persona_name))
    });
    out
}

#[derive(Debug, Clone)]
struct LocalInstalledGame {
    app_id: u64,
    name: String,
    size_on_disk: u64,
    needs_update: bool,
    last_played: u64,
    library_drive: Option<String>,
    install_path: Option<String>,
}

fn collect_library_roots(steam_path: Option<&Path>) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let mut seen = HashSet::new();
    let push_root = |p: PathBuf, roots: &mut Vec<PathBuf>, seen: &mut HashSet<String>| {
        let key = p.to_string_lossy().to_ascii_lowercase();
        if p.is_dir() && seen.insert(key) {
            roots.push(p);
        }
    };
    if let Some(sp) = steam_path {
        push_root(sp.to_path_buf(), &mut roots, &mut seen);

        let vdf_path = sp.join("steamapps").join("libraryfolders.vdf");
        if let Ok(raw) = fs::read_to_string(vdf_path) {
            for line in raw.lines() {
                let tokens = parse_vdf_line_tokens(line.trim());
                if tokens.len() >= 2 && tokens[0].eq_ignore_ascii_case("path") {
                    let p = PathBuf::from(tokens[1].replace("\\\\", "\\").replace('/', "\\"));
                    push_root(p, &mut roots, &mut seen);
                }
            }
        }
    }
    for drive in ["C:", "D:", "E:", "F:", "G:", "H:", "I:"] {
        for rel in [
            "SteamLibrary",
            r"Games\SteamLibrary",
            r"Programs\SteamLibrary",
        ] {
            let p = PathBuf::from(format!(r"{drive}\{rel}"));
            if p.join("steamapps").is_dir() {
                push_root(p, &mut roots, &mut seen);
            }
        }
    }
    roots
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

fn scan_local_installed_games(steam_path: Option<&Path>) -> HashMap<u64, LocalInstalledGame> {
    let mut map = HashMap::new();
    for root in collect_library_roots(steam_path) {
        let steamapps = root.join("steamapps");
        let Ok(entries) = fs::read_dir(&steamapps) else {
            continue;
        };
        let drive = drive_label(&root);
        for entry in entries.flatten() {
            let file_name = entry.file_name().to_string_lossy().to_string();
            if !file_name.starts_with("appmanifest_") || !file_name.ends_with(".acf") {
                continue;
            }
            let Ok(raw) = fs::read_to_string(entry.path()) else {
                continue;
            };
            let mut app_id: Option<u64> = None;
            let mut name = String::new();
            let mut install_dir = String::new();
            let mut size_on_disk: u64 = 0;
            let mut state_flags: u64 = 0;
            let mut last_played: u64 = 0;

            for line in raw.lines() {
                let tokens = parse_vdf_line_tokens(line.trim());
                if tokens.len() < 2 {
                    continue;
                }
                match tokens[0].to_ascii_lowercase().as_str() {
                    "appid" => app_id = tokens[1].parse::<u64>().ok(),
                    "name" => name = tokens[1].clone(),
                    "installdir" => install_dir = tokens[1].clone(),
                    "sizeondisk" => size_on_disk = tokens[1].parse::<u64>().unwrap_or(0),
                    "stateflags" => state_flags = tokens[1].parse::<u64>().unwrap_or(0),
                    "lastplayed" => last_played = tokens[1].parse::<u64>().unwrap_or(0),
                    _ => {}
                }
            }

            let Some(id) = app_id else {
                continue;
            };
            if name.trim().is_empty() {
                name = format!("Steam App {id}");
            }
            let install_path = (!install_dir.trim().is_empty())
                .then(|| steamapps.join("common").join(install_dir.trim()))
                .filter(|p| p.is_dir())
                .map(|p| p.to_string_lossy().into_owned());
            // StateFlags: 2 = UpdateRequired, 256 = UpdateRunning, 1024 = UpdateStarted
            let needs_update =
                (state_flags & 2) != 0 || (state_flags & 256) != 0 || (state_flags & 1024) != 0;

            map.insert(
                id,
                LocalInstalledGame {
                    app_id: id,
                    name,
                    size_on_disk,
                    needs_update,
                    last_played,
                    library_drive: drive.clone(),
                    install_path,
                },
            );
        }
    }
    map
}

// =========================================================================
// 2. REMOTE STEAM LOOKUP (STEAM WEB API + PUBLIC XML FALLBACK)
// =========================================================================

pub fn normalize_steam_query(raw: &str) -> (Option<String>, Option<String>) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return (None, None);
    }
    if is_steam_id64(trimmed) {
        return (Some(trimmed.to_owned()), None);
    }
    let clean_path = trimmed
        .split('?')
        .next()
        .unwrap_or(trimmed)
        .trim_end_matches('/');
    if let Some(pos) = clean_path.to_ascii_lowercase().find("/profiles/") {
        let tail = clean_path[pos + "/profiles/".len()..]
            .split('/')
            .next()
            .unwrap_or("");
        if is_steam_id64(tail) {
            return (Some(tail.to_owned()), None);
        }
    }
    if let Some(pos) = clean_path.to_ascii_lowercase().find("/id/") {
        let slug = clean_path[pos + "/id/".len()..]
            .split('/')
            .next()
            .unwrap_or("")
            .trim();
        if !slug.is_empty() {
            return (None, Some(slug.to_owned()));
        }
    }
    let vanity: String = trimmed
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        .collect();
    if vanity.is_empty() {
        (None, None)
    } else {
        (None, Some(vanity))
    }
}

fn http_get_text(url: &str) -> Result<String, String> {
    let resp = secrets::http_request(
        "GET",
        url,
        &[],
        None,
        HTTP_TIMEOUT_MS,
        false,
        MAX_HTTP_BYTES,
    )?;
    if !(200..300).contains(&resp.status) {
        return Err(format!("Steam returned HTTP {}", resp.status));
    }
    Ok(String::from_utf8_lossy(&resp.body).into_owned())
}

fn xml_tag(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)? + start;
    let inner = xml[start..end].trim();
    let stripped = inner
        .strip_prefix("<![CDATA[")
        .and_then(|s| s.strip_suffix("]]>"))
        .unwrap_or(inner)
        .trim();
    Some(
        stripped
            .replace("&amp;", "&")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&#39;", "'"),
    )
}

#[derive(Debug, Clone)]
struct RemoteGame {
    app_id: u64,
    name: String,
    playtime_minutes: u64,
    playtime_2weeks_minutes: u64,
    last_played: u64,
}

fn is_steam_cdn_avatar_url(url: &str) -> bool {
    let low = url.trim().to_ascii_lowercase();
    let Some(rest) = low.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split('/').next().unwrap_or("");
    host.ends_with(".steamstatic.com")
        || host == "steamstatic.com"
        || host.ends_with(".akamaihd.net")
        || host.ends_with(".steamcommunity.com")
        || host.ends_with(".steamusercontent.com")
}

fn detect_image_mime(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else {
        "image/jpeg"
    }
}

fn fetch_avatar_data_url(raw_url: &str) -> Option<String> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return None;
    }
    let https_url = if let Some(rest) = trimmed.strip_prefix("http://") {
        format!("https://{rest}")
    } else {
        trimmed.to_owned()
    };
    if !is_steam_cdn_avatar_url(&https_url) {
        return None;
    }
    match secrets::http_request("GET", &https_url, &[], None, 5000, false, 512 * 1024) {
        Ok(resp) if (200..300).contains(&resp.status) && resp.body.len() >= 32 => {
            let mime = detect_image_mime(&resp.body);
            let b64 = secrets::base64_encode(&resp.body);
            Some(format!("data:{mime};base64,{b64}"))
        }
        _ => Some(https_url),
    }
}

fn fetch_via_api_key(
    api_key: &str,
    steam_id_opt: Option<&str>,
    vanity_opt: Option<&str>,
    local_ids: &HashSet<String>,
) -> Result<(SteamProfileInfo, Vec<RemoteGame>), String> {
    let steam_id = if let Some(id) = steam_id_opt {
        id.to_owned()
    } else if let Some(vanity) = vanity_opt {
        let url = format!(
            "https://api.steampowered.com/ISteamUser/ResolveVanityURL/v1/?key={api_key}&vanityurl={vanity}"
        );
        let text = http_get_text(&url)?;
        let val: serde_json::Value =
            serde_json::from_str(&text).map_err(|e| format!("Invalid Steam API response: {e}"))?;
        let success = val["response"]["success"].as_u64().unwrap_or(0);
        let resolved = val["response"]["steamid"].as_str().unwrap_or("");
        if success != 1 || !is_steam_id64(resolved) {
            return Err(format!("Could not resolve Steam vanity ID '{vanity}'."));
        }
        resolved.to_owned()
    } else {
        return Err("Enter a SteamID64, vanity name, or Steam profile URL.".into());
    };

    let sum_url = format!(
        "https://api.steampowered.com/ISteamUser/GetPlayerSummaries/v2/?key={api_key}&steamids={steam_id}"
    );
    let sum_val: serde_json::Value = serde_json::from_str(&http_get_text(&sum_url)?)
        .map_err(|e| format!("Failed parsing Steam profile: {e}"))?;
    let player = sum_val["response"]["players"]
        .as_array()
        .and_then(|arr| arr.first())
        .ok_or_else(|| format!("No Steam profile found for ID {steam_id}."))?;

    let persona_name = player["personaname"]
        .as_str()
        .unwrap_or("Steam User")
        .to_owned();
    let profile_url = player["profileurl"]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| format!("https://steamcommunity.com/profiles/{steam_id}/"));
    let avatar_url = ["avatarfull", "avatarmedium", "avatar"]
        .iter()
        .find_map(|k| {
            player[*k]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .and_then(fetch_avatar_data_url);
    let current_game = player["gameextrainfo"].as_str().map(str::to_owned);
    let persona_state = player["personastate"].as_u64().unwrap_or(0);
    let online_state = if let Some(ref g) = current_game {
        format!("In-Game: {g}")
    } else {
        match persona_state {
            1 => "Online".into(),
            2 => "Busy".into(),
            3 => "Away".into(),
            4 => "Snooze".into(),
            5 => "Looking to Trade".into(),
            6 => "Looking to Play".into(),
            _ => "Offline".into(),
        }
    };
    let visibility = match player["communityvisibilitystate"].as_u64().unwrap_or(1) {
        3 => "Public".into(),
        2 => "Friends Only".into(),
        _ => "Private".into(),
    };
    let member_since = player["timecreated"].as_u64().map(|ts| {
        let years = (SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(ts)
            .saturating_sub(ts))
            / 31_557_600;
        format!("{years} yr(s) on Steam")
    });

    let level_url = format!(
        "https://api.steampowered.com/IPlayerService/GetSteamLevel/v1/?key={api_key}&steamid={steam_id}"
    );
    let steam_level = http_get_text(&level_url)
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v["response"]["player_level"].as_u64())
        .map(|n| n as u32);

    let bans_url = format!(
        "https://api.steampowered.com/ISteamUser/GetPlayerBans/v1/?key={api_key}&steamids={steam_id}"
    );
    let (vac_banned, community_banned) = http_get_text(&bans_url)
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| {
            let b = v["players"].as_array()?.first()?.clone();
            Some((b["VACBanned"].as_bool(), b["CommunityBanned"].as_bool()))
        })
        .unwrap_or((None, None));

    let games_url = format!(
        "https://api.steampowered.com/IPlayerService/GetOwnedGames/v1/?key={api_key}&steamid={steam_id}&include_appinfo=1&include_played_free_games=1&skip_unvetted_apps=0"
    );
    let mut games = Vec::new();
    if let Ok(text) = http_get_text(&games_url)
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(&text)
        && let Some(arr) = val["response"]["games"].as_array()
    {
        for g in arr {
            let Some(app_id) = g["appid"].as_u64() else {
                continue;
            };
            let name = g["name"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| format!("Steam App {app_id}"));
            games.push(RemoteGame {
                app_id,
                name,
                playtime_minutes: g["playtime_forever"].as_u64().unwrap_or(0),
                playtime_2weeks_minutes: g["playtime_2weeks"].as_u64().unwrap_or(0),
                last_played: g["rtime_last_played"].as_u64().unwrap_or(0),
            });
        }
    }

    let profile = SteamProfileInfo {
        steam_id: steam_id.clone(),
        persona_name,
        profile_url,
        avatar_url,
        online_state,
        current_game,
        steam_level,
        member_since,
        vac_banned,
        community_banned,
        visibility,
        is_local_account: local_ids.contains(&steam_id),
    };
    Ok((profile, games))
}

fn fetch_via_public_xml(
    steam_id_opt: Option<&str>,
    vanity_opt: Option<&str>,
    local_ids: &HashSet<String>,
) -> Result<(SteamProfileInfo, Vec<RemoteGame>), String> {
    let base_url = if let Some(id) = steam_id_opt {
        format!("https://steamcommunity.com/profiles/{id}/")
    } else if let Some(vanity) = vanity_opt {
        format!("https://steamcommunity.com/id/{vanity}/")
    } else {
        return Err("Enter a SteamID64, vanity name, or Steam profile URL.".into());
    };

    let profile_xml = http_get_text(&format!("{base_url}?xml=1"))?;
    let steam_id = xml_tag(&profile_xml, "steamID64")
        .filter(|s| is_steam_id64(s))
        .ok_or("Steam profile not found or unavailable.")?;
    let persona_name = xml_tag(&profile_xml, "steamID").unwrap_or_else(|| steam_id.clone());
    let avatar_url = ["avatarFull", "avatarMedium", "avatarIcon"]
        .iter()
        .find_map(|tag| xml_tag(&profile_xml, tag).filter(|s| !s.is_empty()))
        .and_then(|u| fetch_avatar_data_url(&u));
    let online_state = xml_tag(&profile_xml, "stateMessage")
        .or_else(|| xml_tag(&profile_xml, "onlineState"))
        .unwrap_or_else(|| "Unknown".into());
    let member_since = xml_tag(&profile_xml, "memberSince").filter(|s| !s.is_empty());
    let vac_banned = xml_tag(&profile_xml, "vacBanned").map(|v| v == "1");
    let visibility = xml_tag(&profile_xml, "privacyState")
        .map(|s| match s.to_ascii_lowercase().as_str() {
            "public" => "Public".into(),
            "friendsonly" => "Friends Only".into(),
            _ => "Private".into(),
        })
        .unwrap_or_else(|| "Unknown".into());

    // Valve now gates /games?tab=all&xml=1 behind Sign-In even on public profiles;
    // complete owned-game lists require the official Steam Web API GetOwnedGames endpoint.
    let profile = SteamProfileInfo {
        steam_id: steam_id.clone(),
        persona_name,
        profile_url: format!("https://steamcommunity.com/profiles/{steam_id}/"),
        avatar_url,
        online_state,
        current_game: None,
        steam_level: None,
        member_since,
        vac_banned,
        community_banned: None,
        visibility,
        is_local_account: local_ids.contains(&steam_id),
    };
    Ok((profile, Vec::new()))
}

fn scan_local_playtime(steam_path: &Path, steam_id64: &str) -> HashMap<u64, (u64, u64)> {
    let mut map = HashMap::new();
    let Ok(id64) = steam_id64.trim().parse::<u64>() else {
        return map;
    };
    let Some(account_id) = id64.checked_sub(STEAM_ID64_BASE) else {
        return map;
    };
    let path = steam_path
        .join("userdata")
        .join(account_id.to_string())
        .join("config")
        .join("localconfig.vdf");
    let Ok(raw) = fs::read_to_string(path) else {
        return map;
    };

    let mut depth = 0usize;
    let mut in_apps_depth: Option<usize> = None;
    let mut current_app_depth: Option<usize> = None;
    let mut current_app_id: Option<u64> = None;
    let mut playtime: u64 = 0;
    let mut last_played: u64 = 0;
    let mut pending_key: Option<String> = None;

    for line in raw.lines() {
        let t = line.trim();
        if t == "{" {
            depth += 1;
            if let Some(k) = pending_key.take() {
                if in_apps_depth.is_none() && k.eq_ignore_ascii_case("apps") {
                    in_apps_depth = Some(depth);
                } else if in_apps_depth.is_some_and(|ad| depth == ad + 1)
                    && let Ok(app_id) = k.parse::<u64>()
                {
                    current_app_depth = Some(depth);
                    current_app_id = Some(app_id);
                    playtime = 0;
                    last_played = 0;
                }
            }
            continue;
        }
        if t == "}" {
            if current_app_depth == Some(depth)
                && let Some(app_id) = current_app_id.take()
            {
                if playtime > 0 || last_played > 0 {
                    map.insert(app_id, (playtime, last_played));
                }
                current_app_depth = None;
            } else if in_apps_depth == Some(depth) {
                in_apps_depth = None;
            }
            depth = depth.saturating_sub(1);
            pending_key = None;
            continue;
        }
        let tokens = parse_vdf_line_tokens(t);
        if tokens.len() == 1 {
            pending_key = Some(tokens[0].clone());
        } else if tokens.len() >= 2 && current_app_depth == Some(depth) {
            match tokens[0].to_ascii_lowercase().as_str() {
                "playtime" => playtime = tokens[1].parse::<u64>().unwrap_or(0),
                "lastplayed" => last_played = tokens[1].parse::<u64>().unwrap_or(0),
                _ => {}
            }
        }
    }
    map
}

// =========================================================================
// 3. SNAPSHOT BUILDER & ACTIONS
// =========================================================================

pub fn load_snapshot(dir: Option<&Path>, query: Option<&str>) -> SteamSnapshot {
    let mut cfg = load_config(dir);
    let has_api_key = !cfg.api_key.trim().is_empty();
    let steam_path = detect_steam_path();

    let mut local_accounts = steam_path
        .as_deref()
        .map(parse_login_users)
        .unwrap_or_default();
    let mut local_ids: HashSet<String> =
        local_accounts.iter().map(|a| a.steam_id.clone()).collect();
    for reg_acc in detect_registry_accounts() {
        if local_ids.insert(reg_acc.steam_id.clone()) {
            local_accounts.push(reg_acc);
        }
    }

    let local_installed = scan_local_installed_games(steam_path.as_deref());

    // Self-heal poisoned saved queries (e.g. a 32-char API key saved as last_query).
    if !cfg.last_query.is_empty() && sanitize_saved_query(&cfg.last_query, &cfg.api_key).is_none()
    {
        cfg.last_query.clear();
        let _ = save_config(dir, &cfg);
    }

    let explicit_raw = query.map(str::trim).filter(|s| !s.is_empty());
    let mut api_key_hint: Option<String> = None;
    let explicit_query = match explicit_raw {
        Some(q)
            if is_likely_api_key(q)
                || (has_api_key && q.eq_ignore_ascii_case(cfg.api_key.trim())) =>
        {
            api_key_hint = Some(
                "That looks like a 32-character Steam Web API key. Click '🔑 API Key' to save it there — Lookup expects a SteamID64, vanity name, or profile URL."
                    .into(),
            );
            None
        }
        other => other.map(str::to_owned),
    };

    let saved_query = sanitize_saved_query(&cfg.last_query, &cfg.api_key);
    let used_saved_query = explicit_query.is_none() && saved_query.is_some();
    let effective_query = explicit_query
        .clone()
        .or(saved_query)
        .or_else(|| local_accounts.first().map(|a| a.steam_id.clone()));

    let mut warning: Option<String> = api_key_hint.clone();
    let mut data_source = "Local Steam Library Only".to_owned();
    let mut profile: Option<SteamProfileInfo> = None;
    let mut remote_games: Vec<RemoteGame> = Vec::new();

    if let Some(ref q) = effective_query {
        let (sid, vanity) = normalize_steam_query(q);
        if sid.is_some() || vanity.is_some() {
            let run_lookup = |sid_opt: Option<&str>, vanity_opt: Option<&str>| {
                if has_api_key {
                    fetch_via_api_key(cfg.api_key.trim(), sid_opt, vanity_opt, &local_ids)
                } else {
                    fetch_via_public_xml(sid_opt, vanity_opt, &local_ids)
                }
            };
            data_source = if has_api_key {
                "Steam Web API + Local Manifests".into()
            } else {
                "Public Steam Community + Local Manifests".into()
            };

            let mut remote_res = run_lookup(sid.as_deref(), vanity.as_deref());
            if remote_res.is_err()
                && used_saved_query
                && let Some(first_local) = local_accounts.first()
                && first_local.steam_id != *q
            {
                cfg.last_query.clear();
                let _ = save_config(dir, &cfg);
                remote_res = run_lookup(Some(first_local.steam_id.as_str()), None);
            }

            match remote_res {
                Ok((p, rg)) => {
                    if let Some(ref eq) = explicit_query {
                        let persisted = if is_steam_id64(eq) {
                            p.steam_id.clone()
                        } else {
                            eq.clone()
                        };
                        if cfg.last_query != persisted {
                            cfg.last_query = persisted;
                            let _ = save_config(dir, &cfg);
                        }
                    }
                    if !has_api_key {
                        warning = Some(
                            "Steam requires a free Steam Web API key to load your complete owned library (uninstalled games & full playtime). Click '🔑 API Key' above to connect yours — currently showing locally installed games only.".into()
                        );
                    } else if rg.is_empty() {
                        warning = Some(format!(
                            "Steam Web API returned 0 owned games for {} ({}) — verify 'Game details' is set to Public in Steam Privacy Settings.",
                            p.persona_name, p.visibility
                        ));
                    } else {
                        warning = api_key_hint;
                    }
                    profile = Some(p);
                    remote_games = rg;
                }
                Err(err) => {
                    data_source = "Local Steam Manifests (Offline / Lookup Failed)".into();
                    warning = Some(err);
                }
            }
        }
    } else if has_api_key && warning.is_none() {
        data_source = "Steam Web API (Waiting for SteamID / Vanity Name)".into();
        warning = Some(
            "Steam Web API key is saved! Enter your SteamID64, custom Steam vanity name, or Steam profile URL in Lookup above (or sign into Steam on this PC once so CoreWatch auto-detects your account)."
                .into(),
        );
    } else if local_accounts.is_empty() && warning.is_none() {
        warning = Some(
            "No signed-in local Steam account was detected in loginusers.vdf. Enter your SteamID64, vanity name, or profile URL in Lookup above, or sign into Steam on this PC."
                .into(),
        );
    }

    let local_playtime = match (&steam_path, &profile, &effective_query) {
        (Some(sp), Some(p), _) if p.is_local_account => scan_local_playtime(sp, &p.steam_id),
        (Some(sp), None, Some(q)) if is_steam_id64(q) => scan_local_playtime(sp, q),
        _ => HashMap::new(),
    };

    let mut games: Vec<SteamGameEntry> = Vec::new();
    let mut seen_apps = HashSet::new();
    let is_local_or_none = profile.as_ref().is_none_or(|p| p.is_local_account);

    for rg in remote_games {
        if !seen_apps.insert(rg.app_id) {
            continue;
        }
        let loc = local_installed.get(&rg.app_id);
        games.push(SteamGameEntry {
            app_id: rg.app_id,
            name: rg.name,
            installed: loc.is_some(),
            needs_update: loc.is_some_and(|l| l.needs_update),
            size_on_disk: loc.map_or(0, |l| l.size_on_disk),
            library_drive: loc.and_then(|l| l.library_drive.clone()),
            install_path: loc.and_then(|l| l.install_path.clone()),
            playtime_minutes: rg.playtime_minutes,
            playtime_2weeks_minutes: rg.playtime_2weeks_minutes,
            last_played: rg.last_played.max(loc.map_or(0, |l| l.last_played)),
            header_image: format!(
                "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/{}/header.jpg",
                rg.app_id
            ),
        });
    }

    if is_local_or_none || games.is_empty() {
        for loc in local_installed.values() {
            if !seen_apps.insert(loc.app_id) {
                continue;
            }
            let (loc_pt, loc_lp) = local_playtime.get(&loc.app_id).copied().unwrap_or((0, 0));
            games.push(SteamGameEntry {
                app_id: loc.app_id,
                name: loc.name.clone(),
                installed: true,
                needs_update: loc.needs_update,
                size_on_disk: loc.size_on_disk,
                library_drive: loc.library_drive.clone(),
                install_path: loc.install_path.clone(),
                playtime_minutes: loc_pt,
                playtime_2weeks_minutes: 0,
                last_played: loc.last_played.max(loc_lp),
                header_image: format!(
                    "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/{}/header.jpg",
                    loc.app_id
                ),
            });
        }
    }

    games.sort_by(|a, b| {
        b.playtime_minutes
            .cmp(&a.playtime_minutes)
            .then(b.installed.cmp(&a.installed))
            .then_with(|| {
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase())
            })
    });

    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let total_owned = games.len();
    let installed_count = games.iter().filter(|g| g.installed).count();
    let not_installed_count = total_owned.saturating_sub(installed_count);
    let unplayed_count = games.iter().filter(|g| g.playtime_minutes == 0).count();
    let unplayed_pct = if total_owned > 0 {
        (unplayed_count as f64 / total_owned as f64) * 100.0
    } else {
        0.0
    };
    let total_playtime_hours = games.iter().map(|g| g.playtime_minutes).sum::<u64>() as f64 / 60.0;
    let recent_2weeks_hours =
        games.iter().map(|g| g.playtime_2weeks_minutes).sum::<u64>() as f64 / 60.0;
    let total_installed_bytes = games
        .iter()
        .filter(|g| g.installed)
        .map(|g| g.size_on_disk)
        .sum();
    let stale_games: Vec<&SteamGameEntry> = games
        .iter()
        .filter(|g| {
            g.installed
                && g.last_played > 0
                && now_secs.saturating_sub(g.last_played) > STALE_DAYS_SECS
        })
        .collect();
    let stale_installed_count = stale_games.len();
    let stale_installed_bytes = stale_games.iter().map(|g| g.size_on_disk).sum();
    let most_played = games.iter().max_by_key(|g| g.playtime_minutes);

    let metrics = SteamLibraryMetrics {
        total_owned,
        installed_count,
        not_installed_count,
        unplayed_count,
        unplayed_pct: (unplayed_pct * 10.0).round() / 10.0,
        total_playtime_hours: (total_playtime_hours * 10.0).round() / 10.0,
        recent_2weeks_hours: (recent_2weeks_hours * 10.0).round() / 10.0,
        total_installed_bytes,
        stale_installed_count,
        stale_installed_bytes,
        most_played_name: most_played
            .filter(|g| g.playtime_minutes > 0)
            .map(|g| g.name.clone()),
        most_played_hours: most_played
            .map(|g| ((g.playtime_minutes as f64 / 60.0) * 10.0).round() / 10.0)
            .unwrap_or(0.0),
    };

    SteamSnapshot {
        provider: "steam".into(),
        steam_installed: steam_path.is_some(),
        steam_path: steam_path.map(|p| p.to_string_lossy().into_owned()),
        has_api_key,
        data_source,
        warning,
        local_accounts,
        bookmarks: cfg.bookmarks,
        profile,
        metrics,
        games,
    }
}

pub fn execute(dir: Option<&Path>, action: SteamAction) -> Result<String, String> {
    match action {
        SteamAction::SaveApiKey { api_key } => {
            let trimmed = api_key.trim();
            if trimmed.len() < 16 || !trimmed.chars().all(|c| c.is_ascii_alphanumeric()) {
                return Err(
                    "Enter a valid Steam Web API key (32-character alphanumeric string).".into(),
                );
            }
            let mut cfg = load_config(dir);
            cfg.api_key = trimmed.to_owned();
            save_config(dir, &cfg)?;
            Ok("Saved encrypted Steam Web API key.".into())
        }
        SteamAction::ClearApiKey => {
            let mut cfg = load_config(dir);
            cfg.api_key.clear();
            save_config(dir, &cfg)?;
            Ok("Cleared stored Steam Web API key.".into())
        }
        SteamAction::OpenApiKeyPage => {
            dashboard_actions::shell_open("https://steamcommunity.com/dev/apikey", None, false)?;
            Ok("Opened Steam Web API Key registration page.".into())
        }
        SteamAction::LaunchGame { app_id } => {
            dashboard_actions::shell_open(&format!("steam://rungameid/{app_id}"), None, false)?;
            Ok(format!("Launching Steam App {app_id}…"))
        }
        SteamAction::InstallGame { app_id } => {
            dashboard_actions::shell_open(&format!("steam://install/{app_id}"), None, false)?;
            Ok(format!("Opened Steam installer for App {app_id}."))
        }
        SteamAction::UninstallGame { app_id } => {
            dashboard_actions::shell_open(&format!("steam://uninstall/{app_id}"), None, false)?;
            Ok(format!("Opened Steam uninstall prompt for App {app_id}."))
        }
        SteamAction::VerifyGame { app_id } => {
            dashboard_actions::shell_open(&format!("steam://validate/{app_id}"), None, false)?;
            Ok(format!("Started Steam file verification for App {app_id}."))
        }
        SteamAction::OpenStorePage { app_id } => {
            dashboard_actions::shell_open(
                &format!("https://store.steampowered.com/app/{app_id}/"),
                None,
                false,
            )?;
            Ok(format!("Opened Steam Store page for App {app_id}."))
        }
        SteamAction::OpenProfileUrl { url } => {
            let clean = url.trim();
            if !clean.starts_with("https://steamcommunity.com/") {
                return Err("Refusing to open non-Steam Community URL.".into());
            }
            dashboard_actions::shell_open(clean, None, false)?;
            Ok("Opened Steam Community profile in browser.".into())
        }
        SteamAction::OpenInstallFolder { path } => {
            let p = Path::new(path.trim());
            let low = path.to_ascii_lowercase();
            if !p.is_dir() || !low.contains("steamapps") {
                return Err("Invalid or missing Steam game install directory.".into());
            }
            Command::new("explorer.exe")
                .arg(p)
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .map_err(|e| format!("Failed opening Explorer: {e}"))?;
            Ok(format!("Opened folder {}", p.display()))
        }
        SteamAction::ToggleBookmark { steam_id, label } => {
            if !is_steam_id64(steam_id.trim()) {
                return Err("Invalid SteamID64 for bookmark.".into());
            }
            let mut cfg = load_config(dir);
            if let Some(idx) = cfg
                .bookmarks
                .iter()
                .position(|b| b.steam_id == steam_id.trim())
            {
                cfg.bookmarks.remove(idx);
                save_config(dir, &cfg)?;
                Ok(format!(
                    "Removed {} from saved Steam accounts.",
                    label.trim()
                ))
            } else {
                cfg.bookmarks.push(SteamBookmark {
                    steam_id: steam_id.trim().to_owned(),
                    label: label.trim().to_owned(),
                });
                save_config(dir, &cfg)?;
                Ok(format!("Bookmarked Steam account {}.", label.trim()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_steam_cdn_avatar_urls_and_image_mime() {
        assert!(is_steam_cdn_avatar_url(
            "https://avatars.steamstatic.com/abc_full.jpg"
        ));
        assert!(is_steam_cdn_avatar_url(
            "https://avatars.fastly.steamstatic.com/abc_full.jpg"
        ));
        assert!(is_steam_cdn_avatar_url(
            "https://steamcdn-a.akamaihd.net/steamcommunity/public/images/avatars/ab/abc.jpg"
        ));
        assert!(!is_steam_cdn_avatar_url("http://avatars.steamstatic.com/abc.jpg"));
        assert!(!is_steam_cdn_avatar_url("https://evil.example.com/abc.jpg"));

        assert_eq!(detect_image_mime(&[0x89, b'P', b'N', b'G', 0x0d]), "image/png");
        assert_eq!(detect_image_mime(b"RIFF\x00\x00\x00\x00WEBPVP8 "), "image/webp");
        assert_eq!(detect_image_mime(&[0xff, 0xd8, 0xff, 0xe0]), "image/jpeg");
    }

    #[test]
    fn detects_api_keys_and_sanitizes_saved_queries() {
        assert!(is_likely_api_key("91BE974C5B5566AD43632D5586057EED"));
        assert!(is_likely_api_key("91be974c5b5566ad43632d5586057eed"));
        assert!(!is_likely_api_key("76561197972443239"));
        assert!(!is_likely_api_key("mikuroyuki"));

        assert_eq!(
            sanitize_saved_query("91BE974C5B5566AD43632D5586057EED", ""),
            None
        );
        assert_eq!(
            sanitize_saved_query("76561197972443239", "91BE974C5B5566AD43632D5586057EED"),
            Some("76561197972443239".into())
        );
        assert_eq!(
            sanitize_saved_query("mikuroyuki", "91BE974C5B5566AD43632D5586057EED"),
            Some("mikuroyuki".into())
        );
        assert_eq!(
            steam_id64_from_account_id(12_177_511),
            Some("76561197972443239".into())
        );
        assert_eq!(steam_id64_from_account_id(0), None);
    }
}
