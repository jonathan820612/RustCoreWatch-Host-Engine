//! Power-User Utilities (Roadmap Section 6):
//! - **File Locksmith**: Native Win32 Restart Manager API (`rstrtmgr.dll`) to find processes
//!   locking a file or folder, with protected OS & anti-cheat termination guards.
//! - **Safe Disk & Cache Cleaner**: Fixed allowlist of 10 real GB-level caches with dry-run
//!   scanning and Recycle Bin-first cleanup.
//! - **Hosts File Editor**: Structured parser/editor with automatic timestamped backups and
//!   DNS flush.
//! - **Environment Variables (`PATH`) Editor**: User/Machine `PATH` inspector highlighting
//!   missing and duplicate entries with `WM_SETTINGCHANGE` broadcast on save.

use crate::{dashboard_actions, native, system_controls, tasks};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    ffi::OsStr,
    fs,
    net::IpAddr,
    os::windows::{ffi::OsStrExt, process::CommandExt},
    path::{Path, PathBuf},
    process::Command,
    ptr,
    time::{SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, FILETIME, HANDLE},
    System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    },
    UI::WindowsAndMessaging::{HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE},
};
use winreg::{
    RegKey, RegValue,
    enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, RegType},
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const ERROR_MORE_DATA: u32 = 234;
const CCH_RM_SESSION_KEY: usize = 32;
const CCH_RM_MAX_APP_NAME: usize = 255;
const CCH_RM_MAX_SVC_NAME: usize = 63;

fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PowerToolsAction {
    FindFileLockers {
        path: String,
    },
    EndLockerProcess {
        pid: u32,
        token: String,
    },
    ScanSafeCaches,
    CleanSafeCaches {
        ids: Vec<String>,
        #[serde(default = "default_true")]
        to_recycle_bin: bool,
    },
    ReadHosts,
    SaveHosts {
        entries: Vec<HostsEntry>,
    },
    RestoreHostsBackup {
        filename: String,
    },
    ReadPathEntries,
    SavePathEntries {
        scope: String,
        entries: Vec<String>,
    },
}

pub fn execute(
    action: PowerToolsAction,
    prefs_dir: Option<&Path>,
) -> Result<serde_json::Value, String> {
    match action {
        PowerToolsAction::FindFileLockers { path } => {
            let lockers = find_file_lockers(&path)?;
            serde_json::to_value(lockers).map_err(|e| e.to_string())
        }
        PowerToolsAction::EndLockerProcess { pid, token } => {
            let msg = end_locker_process(pid, &token)?;
            Ok(serde_json::json!({ "ok": true, "message": msg }))
        }
        PowerToolsAction::ScanSafeCaches => {
            let caches = scan_safe_caches();
            serde_json::to_value(caches).map_err(|e| e.to_string())
        }
        PowerToolsAction::CleanSafeCaches {
            ids,
            to_recycle_bin,
        } => {
            let res = clean_safe_caches(&ids, to_recycle_bin)?;
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        PowerToolsAction::ReadHosts => {
            let backup_dir = hosts_backup_dir(prefs_dir);
            let data = read_hosts(backup_dir.as_deref())?;
            serde_json::to_value(data).map_err(|e| e.to_string())
        }
        PowerToolsAction::SaveHosts { entries } => {
            let backup_dir = hosts_backup_dir(prefs_dir);
            let msg = save_hosts(&entries, backup_dir.as_deref())?;
            Ok(serde_json::json!({ "ok": true, "message": msg }))
        }
        PowerToolsAction::RestoreHostsBackup { filename } => {
            let backup_dir = hosts_backup_dir(prefs_dir);
            let msg = restore_hosts_backup(&filename, backup_dir.as_deref())?;
            Ok(serde_json::json!({ "ok": true, "message": msg }))
        }
        PowerToolsAction::ReadPathEntries => {
            let data = read_path_entries()?;
            serde_json::to_value(data).map_err(|e| e.to_string())
        }
        PowerToolsAction::SavePathEntries { scope, entries } => {
            let msg = save_path_entries(&scope, &entries)?;
            Ok(serde_json::json!({ "ok": true, "message": msg }))
        }
    }
}

// =========================================================================
// 1. FILE LOCKSMITH (Native Win32 Restart Manager API — Zero Drivers)
// =========================================================================

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RmUniqueProcess {
    dw_process_id: u32,
    process_start_time: FILETIME,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RmProcessInfo {
    process: RmUniqueProcess,
    str_app_name: [u16; CCH_RM_MAX_APP_NAME + 1],
    str_service_short_name: [u16; CCH_RM_MAX_SVC_NAME + 1],
    application_type: i32,
    app_status: u32,
    ts_session_id: u32,
    b_restartable: i32,
}

impl Default for RmProcessInfo {
    fn default() -> Self {
        Self {
            process: RmUniqueProcess::default(),
            str_app_name: [0; CCH_RM_MAX_APP_NAME + 1],
            str_service_short_name: [0; CCH_RM_MAX_SVC_NAME + 1],
            application_type: 0,
            app_status: 0,
            ts_session_id: 0,
            b_restartable: 0,
        }
    }
}

#[link(name = "rstrtmgr")]
unsafe extern "system" {
    fn RmStartSession(p_session_handle: *mut u32, dw_session_flags: u32, str_session_key: *mut u16) -> u32;
    fn RmRegisterResources(
        dw_session_handle: u32,
        n_files: u32,
        rgs_file_names: *const *const u16,
        n_applications: u32,
        rg_applications: *const RmUniqueProcess,
        n_services: u32,
        rgs_service_names: *const *const u16,
    ) -> u32;
    fn RmGetList(
        dw_session_handle: u32,
        pn_proc_info_needed: *mut u32,
        pn_proc_info: *mut u32,
        rg_affected_apps: *mut RmProcessInfo,
        lpdw_reboot_reasons: *mut u32,
    ) -> u32;
    fn RmEndSession(dw_session_handle: u32) -> u32;
}

struct RmSessionGuard(u32);
impl Drop for RmSessionGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = RmEndSession(self.0);
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LockerProcess {
    pub pid: u32,
    pub name: String,
    pub service_name: String,
    pub app_type: String,
    pub exe_path: Option<String>,
    pub protected: bool,
    pub protected_reason: Option<String>,
    pub token: Option<String>,
}

fn wide_nul(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

fn utf16_slice_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end]).trim().to_owned()
}

fn rm_app_type_label(code: i32) -> &'static str {
    match code {
        1 => "Main Window",
        2 => "Other Window",
        3 => "Service",
        4 => "Explorer",
        5 => "Console",
        1000 => "Critical",
        _ => "Process",
    }
}

fn is_protected_locker_process(pid: u32, name: &str, exe_path: Option<&str>) -> Option<String> {
    if pid == 0 || pid == 4 {
        return Some("Windows kernel/system process".into());
    }
    if pid == std::process::id() {
        return Some("CoreWatch itself".into());
    }
    let low = name.trim().to_ascii_lowercase();
    let exe_low = exe_path
        .and_then(|p| Path::new(p).file_name().and_then(|n| n.to_str()))
        .unwrap_or("")
        .to_ascii_lowercase();
    let is_match = |needles: &[&str]| {
        needles
            .iter()
            .any(|n| low.contains(n) || exe_low.contains(n))
    };
    if is_match(&[
        "vgc",
        "vgk",
        "vgtray",
        "easyanticheat",
        "beservice",
        "bedaisy",
        "eaanticheat",
        "faceit",
        "ace-",
        "sguard64",
        "ricochet",
    ]) {
        return Some("Protected anti-cheat component".into());
    }
    if is_match(&[
        "csrss",
        "lsass",
        "smss",
        "wininit",
        "winlogon",
        "services.exe",
        "dwm.exe",
        "svchost",
        "memory compression",
    ]) || low == "system"
        || low == "registry"
        || low == "services"
        || low == "dwm"
    {
        return Some("Critical Windows OS process".into());
    }
    None
}

fn query_process_path_and_token(pid: u32) -> (Option<String>, Option<String>) {
    if pid == 0 || pid == 4 {
        return (None, None);
    }
    let handle: HANDLE = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return (None, None);
    }
    struct HandleGuard(HANDLE);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
    let _guard = HandleGuard(handle);

    let mut path_len = 2048u32;
    let mut path_buf = vec![0u16; path_len as usize];
    let exe_path = unsafe {
        if QueryFullProcessImageNameW(handle, 0, path_buf.as_mut_ptr(), &mut path_len) != 0 {
            Some(String::from_utf16_lossy(&path_buf[..path_len as usize]))
        } else {
            None
        }
    };

    let mut creation = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    let token = unsafe {
        if GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user) != 0 {
            let ticks = ((creation.dwHighDateTime as u64) << 32) | (creation.dwLowDateTime as u64);
            Some(ticks.to_string())
        } else {
            None
        }
    };
    (exe_path, token)
}

fn collect_target_files(target: &Path, max_files: usize, max_depth: usize) -> Vec<PathBuf> {
    if target.is_file() {
        return vec![target.to_path_buf()];
    }
    let mut out = Vec::new();
    let mut stack = vec![(target.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        if out.len() >= max_files {
            break;
        }
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            if out.len() >= max_files {
                break;
            }
            let Ok(meta) = fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                if depth < max_depth {
                    stack.push((entry.path(), depth + 1));
                }
            } else if meta.is_file() {
                out.push(entry.path());
            }
        }
    }
    out
}

pub fn find_file_lockers(raw_path: &str) -> Result<Vec<LockerProcess>, String> {
    let trimmed = raw_path.trim().trim_matches('"');
    if trimmed.is_empty() {
        return Err("Enter a file or folder path to inspect.".into());
    }
    let target = Path::new(trimmed);
    if !target.exists() {
        return Err(format!("Path does not exist: {trimmed}"));
    }

    let files = collect_target_files(target, 200, 3);
    if files.is_empty() {
        return Ok(Vec::new());
    }

    let mut session_handle = 0u32;
    let mut session_key = [0u16; CCH_RM_SESSION_KEY + 1];
    let rc_start = unsafe { RmStartSession(&mut session_handle, 0, session_key.as_mut_ptr()) };
    if rc_start != 0 {
        return Err(format!("RmStartSession failed (Win32 error {rc_start})."));
    }
    let _guard = RmSessionGuard(session_handle);

    let wide_files: Vec<Vec<u16>> = files
        .iter()
        .map(|p| wide_nul(&p.to_string_lossy()))
        .collect();
    let ptrs: Vec<*const u16> = wide_files.iter().map(|w| w.as_ptr()).collect();

    let rc_reg = unsafe {
        RmRegisterResources(
            session_handle,
            ptrs.len() as u32,
            ptrs.as_ptr(),
            0,
            ptr::null(),
            0,
            ptr::null(),
        )
    };
    if rc_reg != 0 {
        return Err(format!("RmRegisterResources failed (Win32 error {rc_reg})."));
    }

    let mut needed = 0u32;
    let mut count = 0u32;
    let mut reasons = 0u32;
    let rc_probe = unsafe {
        RmGetList(
            session_handle,
            &mut needed,
            &mut count,
            ptr::null_mut(),
            &mut reasons,
        )
    };
    if rc_probe == 0 && needed == 0 {
        return Ok(Vec::new());
    }
    if rc_probe != ERROR_MORE_DATA && rc_probe != 0 {
        return Err(format!("RmGetList failed (Win32 error {rc_probe})."));
    }

    let mut infos = vec![RmProcessInfo::default(); needed.max(1) as usize];
    count = infos.len() as u32;
    let rc_list = unsafe {
        RmGetList(
            session_handle,
            &mut needed,
            &mut count,
            infos.as_mut_ptr(),
            &mut reasons,
        )
    };
    if rc_list != 0 && rc_list != ERROR_MORE_DATA {
        return Err(format!("RmGetList failed (Win32 error {rc_list})."));
    }

    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for info in infos.into_iter().take(count as usize) {
        let pid = info.process.dw_process_id;
        if !seen.insert(pid) {
            continue;
        }
        let name = utf16_slice_to_string(&info.str_app_name);
        let service_name = utf16_slice_to_string(&info.str_service_short_name);
        let (exe_path, token) = query_process_path_and_token(pid);
        let protected_reason = is_protected_locker_process(pid, &name, exe_path.as_deref());
        let protected = protected_reason.is_some();
        out.push(LockerProcess {
            pid,
            name: if name.is_empty() {
                exe_path
                    .as_deref()
                    .and_then(|p| Path::new(p).file_name().and_then(|n| n.to_str()))
                    .unwrap_or("Unknown")
                    .to_owned()
            } else {
                name
            },
            service_name,
            app_type: rm_app_type_label(info.application_type).to_owned(),
            exe_path,
            protected,
            protected_reason,
            token,
        });
    }
    out.sort_by_key(|p| (p.protected, p.pid));
    Ok(out)
}

pub fn end_locker_process(pid: u32, token: &str) -> Result<String, String> {
    let (exe_path, _) = query_process_path_and_token(pid);
    let label = exe_path
        .as_deref()
        .and_then(|p| Path::new(p).file_name().and_then(|n| n.to_str()))
        .unwrap_or("");
    if let Some(reason) = is_protected_locker_process(pid, label, exe_path.as_deref()) {
        return Err(format!("Refused to end PID {pid}: {reason}."));
    }
    tasks::terminate(pid, token)?;
    Ok(format!("Ended locking process PID {pid}."))
}

// =========================================================================
// 2. SAFE DISK & CACHE CLEANER (Fixed Allowlist — Zero Arbitrary Deletes)
// =========================================================================

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SafeCacheItem {
    pub id: String,
    pub label: String,
    pub category: String,
    pub description: String,
    pub paths: Vec<String>,
    pub size_bytes: u64,
    pub file_count: u64,
    pub requires_admin: bool,
    pub exists: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheCleanResult {
    pub freed_bytes: u64,
    pub removed_count: u64,
    pub skipped_count: u64,
    pub to_recycle_bin: bool,
    pub message: String,
}

struct CacheSpec {
    id: &'static str,
    label: &'static str,
    category: &'static str,
    description: &'static str,
    requires_admin: bool,
    dirs: fn() -> Vec<PathBuf>,
}

fn env_path(var: &str, rel: &str) -> Option<PathBuf> {
    let base = std::env::var_os(var)?;
    let p = if rel.is_empty() {
        PathBuf::from(base)
    } else {
        PathBuf::from(base).join(rel)
    };
    Some(p)
}

fn cache_specs() -> Vec<CacheSpec> {
    vec![
        CacheSpec {
            id: "user_temp",
            label: "User Temp Files",
            category: "System",
            description: "Temporary files left by apps & installers (%TEMP%).",
            requires_admin: false,
            dirs: || env_path("TEMP", "").into_iter().collect(),
        },
        CacheSpec {
            id: "win_temp",
            label: "Windows Temp Files",
            category: "System",
            description: "System-wide temporary files (%SystemRoot%\\Temp).",
            requires_admin: true,
            dirs: || env_path("SystemRoot", "Temp").into_iter().collect(),
        },
        CacheSpec {
            id: "wu_download",
            label: "Windows Update Download Cache",
            category: "System",
            description: "Downloaded Windows Update installers already applied or superseded.",
            requires_admin: true,
            dirs: || {
                env_path("SystemRoot", r"SoftwareDistribution\Download")
                    .into_iter()
                    .collect()
            },
        },
        CacheSpec {
            id: "crash_dumps",
            label: "Crash Minidumps",
            category: "Diagnostics",
            description: "Old BSOD minidumps and user-mode app crash dumps.",
            requires_admin: true,
            dirs: || {
                [
                    env_path("SystemRoot", "Minidump"),
                    env_path("LOCALAPPDATA", "CrashDumps"),
                ]
                .into_iter()
                .flatten()
                .collect()
            },
        },
        CacheSpec {
            id: "d3d_cache",
            label: "DirectX Shader Cache",
            category: "GPU Shaders",
            description: "Compiled DirectX shaders (rebuilt automatically on demand).",
            requires_admin: false,
            dirs: || env_path("LOCALAPPDATA", "D3DSCache").into_iter().collect(),
        },
        CacheSpec {
            id: "nvidia_cache",
            label: "NVIDIA Shader Cache",
            category: "GPU Shaders",
            description: "NVIDIA DXCache, GLCache & NV_Cache shader files.",
            requires_admin: false,
            dirs: || {
                [
                    env_path("LOCALAPPDATA", r"NVIDIA\DXCache"),
                    env_path("LOCALAPPDATA", r"NVIDIA\GLCache"),
                    env_path("LOCALAPPDATA", r"NVIDIA Corporation\NV_Cache"),
                ]
                .into_iter()
                .flatten()
                .collect()
            },
        },
        CacheSpec {
            id: "amd_cache",
            label: "AMD Shader Cache",
            category: "GPU Shaders",
            description: "AMD DxCache, GLCache & VkCache shader files.",
            requires_admin: false,
            dirs: || {
                [
                    env_path("LOCALAPPDATA", r"AMD\DxCache"),
                    env_path("LOCALAPPDATA", r"AMD\GLCache"),
                    env_path("LOCALAPPDATA", r"AMD\VkCache"),
                ]
                .into_iter()
                .flatten()
                .collect()
            },
        },
        CacheSpec {
            id: "discord_cache",
            label: "Discord Cache",
            category: "Apps",
            description: "Discord media, JS code & GPU caches (keeps logins intact).",
            requires_admin: false,
            dirs: || {
                [
                    env_path("APPDATA", r"discord\Cache"),
                    env_path("APPDATA", r"discord\Code Cache"),
                    env_path("APPDATA", r"discord\GPUCache"),
                ]
                .into_iter()
                .flatten()
                .collect()
            },
        },
        CacheSpec {
            id: "steam_cache",
            label: "Steam Browser & HTTP Cache",
            category: "Apps",
            description: "Steam embedded browser and HTTP download cache (keeps games intact).",
            requires_admin: false,
            dirs: || {
                [
                    env_path("LOCALAPPDATA", r"Steam\htmlcache"),
                    env_path("ProgramFiles(x86)", r"Steam\appcache\httpcache"),
                ]
                .into_iter()
                .flatten()
                .collect()
            },
        },
        CacheSpec {
            id: "vscode_cache",
            label: "VS Code Cache",
            category: "Apps",
            description: "VS Code Electron Cache, CachedData & GPUCache (keeps settings/extensions).",
            requires_admin: false,
            dirs: || {
                [
                    env_path("APPDATA", r"Code\Cache"),
                    env_path("APPDATA", r"Code\CachedData"),
                    env_path("APPDATA", r"Code\GPUCache"),
                ]
                .into_iter()
                .flatten()
                .collect()
            },
        },
    ]
}

fn dir_size_capped(dir: &Path, max_entries: usize) -> (u64, u64) {
    if !dir.is_dir() {
        return (0, 0);
    }
    let mut total_bytes = 0u64;
    let mut file_count = 0u64;
    let mut seen = 0usize;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let Ok(rd) = fs::read_dir(&cur) else {
            continue;
        };
        for entry in rd.flatten() {
            seen += 1;
            if seen > max_entries {
                return (total_bytes, file_count);
            }
            let Ok(meta) = fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push(entry.path());
            } else {
                total_bytes = total_bytes.saturating_add(meta.len());
                file_count = file_count.saturating_add(1);
            }
        }
    }
    (total_bytes, file_count)
}

pub fn scan_safe_caches() -> Vec<SafeCacheItem> {
    let mut items = Vec::new();
    for spec in cache_specs() {
        let existing: Vec<PathBuf> = (spec.dirs)().into_iter().filter(|p| p.is_dir()).collect();
        let mut size_bytes = 0u64;
        let mut file_count = 0u64;
        for dir in &existing {
            let (b, c) = dir_size_capped(dir, 50_000);
            size_bytes = size_bytes.saturating_add(b);
            file_count = file_count.saturating_add(c);
        }
        items.push(SafeCacheItem {
            id: spec.id.into(),
            label: spec.label.into(),
            category: spec.category.into(),
            description: spec.description.into(),
            paths: existing
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect(),
            size_bytes,
            file_count,
            requires_admin: spec.requires_admin,
            exists: !existing.is_empty(),
        });
    }
    items.sort_by_key(|a| std::cmp::Reverse(a.size_bytes));
    items
}

pub fn clean_safe_caches(ids: &[String], to_recycle_bin: bool) -> Result<CacheCleanResult, String> {
    if ids.is_empty() {
        return Err("Select at least one cache category to clean.".into());
    }
    let specs = cache_specs();
    let wanted: HashSet<&str> = ids.iter().map(|s| s.trim()).collect();
    let mut freed_bytes = 0u64;
    let mut removed_count = 0u64;
    let mut skipped_count = 0u64;

    for spec in specs.iter().filter(|s| wanted.contains(s.id)) {
        for dir in (spec.dirs)().into_iter().filter(|p| p.is_dir()) {
            let Ok(rd) = fs::read_dir(&dir) else {
                skipped_count += 1;
                continue;
            };
            for entry in rd.flatten() {
                let p = entry.path();
                let Ok(meta) = fs::symlink_metadata(&p) else {
                    skipped_count += 1;
                    continue;
                };
                if meta.file_type().is_symlink() {
                    skipped_count += 1;
                    continue;
                }
                let item_bytes = if meta.is_dir() {
                    dir_size_capped(&p, 20_000).0
                } else {
                    meta.len()
                };
                let ok = if to_recycle_bin {
                    dashboard_actions::recycle_path(&p).is_ok()
                } else if meta.is_dir() {
                    fs::remove_dir_all(&p).is_ok()
                } else {
                    fs::remove_file(&p).is_ok()
                };
                if ok {
                    freed_bytes = freed_bytes.saturating_add(item_bytes);
                    removed_count = removed_count.saturating_add(1);
                } else {
                    skipped_count = skipped_count.saturating_add(1);
                }
            }
        }
    }

    let mode = if to_recycle_bin {
        "moved to Recycle Bin"
    } else {
        "removed"
    };
    let message = format!(
        "Cleaned {removed_count} item(s) ({mode}), {skipped_count} locked/skipped."
    );
    Ok(CacheCleanResult {
        freed_bytes,
        removed_count,
        skipped_count,
        to_recycle_bin,
        message,
    })
}

// =========================================================================
// 3. HOSTS FILE EDITOR (Automatic Backup + Validation + DNS Flush)
// =========================================================================

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HostsEntry {
    pub enabled: bool,
    pub ip: String,
    pub hostnames: String,
    pub comment: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostsFileData {
    pub path: String,
    pub entries: Vec<HostsEntry>,
    pub raw_line_count: usize,
    pub backups: Vec<String>,
    pub is_admin: bool,
}

fn hosts_file_path() -> PathBuf {
    env_path("SystemRoot", r"System32\drivers\etc\hosts")
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows\System32\drivers\etc\hosts"))
}

fn hosts_backup_dir(prefs_dir: Option<&Path>) -> Option<PathBuf> {
    prefs_dir
        .map(|d| d.join("hosts-backups"))
        .or_else(|| env_path("LOCALAPPDATA", r"com.corewatch.rust.dashboard\hosts-backups"))
}

fn parse_hosts_line(line: &str) -> Option<HostsEntry> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (enabled, body) = if let Some(rest) = trimmed.strip_prefix('#') {
        (false, rest.trim())
    } else {
        (true, trimmed)
    };
    if body.is_empty() {
        return None;
    }
    let (mapping, comment) = match body.split_once('#') {
        Some((m, c)) => (m.trim(), c.trim().to_owned()),
        None => (body, String::new()),
    };
    let mut parts = mapping.split_whitespace();
    let ip_tok = parts.next()?;
    if ip_tok.parse::<IpAddr>().is_err() {
        return None;
    }
    let hosts: Vec<&str> = parts.collect();
    if hosts.is_empty() {
        return None;
    }
    Some(HostsEntry {
        enabled,
        ip: ip_tok.to_owned(),
        hostnames: hosts.join(" "),
        comment,
    })
}

fn parse_hosts_text(raw: &str) -> Vec<HostsEntry> {
    raw.lines().filter_map(parse_hosts_line).collect()
}

fn validate_hosts_entry(e: &HostsEntry) -> Result<(), String> {
    let ip = e.ip.trim();
    if ip.parse::<IpAddr>().is_err() {
        return Err(format!("Invalid IP address in hosts entry: '{ip}'."));
    }
    let hosts: Vec<&str> = e.hostnames.split_whitespace().collect();
    if hosts.is_empty() {
        return Err(format!("Missing hostname(s) for IP '{ip}'."));
    }
    for h in hosts {
        if h.len() > 253
            || !h
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
        {
            return Err(format!("Invalid hostname in hosts entry: '{h}'."));
        }
    }
    Ok(())
}

fn render_hosts_entries(entries: &[HostsEntry], preserved_header: &[String]) -> Result<String, String> {
    let mut out = String::new();
    for line in preserved_header {
        out.push_str(line);
        out.push_str("\r\n");
    }
    if !preserved_header.is_empty() && !entries.is_empty() {
        out.push_str("\r\n");
    }
    for e in entries {
        validate_hosts_entry(e)?;
        if !e.enabled {
            out.push_str("# ");
        }
        out.push_str(e.ip.trim());
        out.push(' ');
        out.push_str(&e.hostnames.split_whitespace().collect::<Vec<_>>().join(" "));
        let comment = e.comment.trim();
        if !comment.is_empty() {
            out.push_str(" # ");
            out.push_str(comment);
        }
        out.push_str("\r\n");
    }
    Ok(out)
}

fn list_hosts_backups(backup_dir: Option<&Path>) -> Vec<String> {
    let Some(dir) = backup_dir else {
        return Vec::new();
    };
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut list: Vec<String> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            (name.starts_with("hosts-") && name.ends_with(".bak")).then_some(name)
        })
        .collect();
    list.sort();
    list.reverse();
    list
}

fn flush_dns_quiet() {
    let _ = Command::new("ipconfig")
        .arg("/flushdns")
        .creation_flags(CREATE_NO_WINDOW)
        .output();
}

pub fn read_hosts(backup_dir: Option<&Path>) -> Result<HostsFileData, String> {
    let path = hosts_file_path();
    let raw = fs::read_to_string(&path).unwrap_or_default();
    Ok(HostsFileData {
        path: path.to_string_lossy().into_owned(),
        entries: parse_hosts_text(&raw),
        raw_line_count: raw.lines().count(),
        backups: list_hosts_backups(backup_dir),
        is_admin: native::elevated(),
    })
}

pub fn save_hosts(entries: &[HostsEntry], backup_dir: Option<&Path>) -> Result<String, String> {
    system_controls::require_admin()?;
    let path = hosts_file_path();
    let prev = fs::read_to_string(&path).unwrap_or_default();
    // Preserve pure comment lines (lines that aren't blank and aren't parsed host entries)
    let header: Vec<String> = prev
        .lines()
        .filter(|l| {
            let t = l.trim();
            !t.is_empty() && t.starts_with('#') && parse_hosts_line(t).is_none()
        })
        .map(str::to_owned)
        .collect();
    let rendered = render_hosts_entries(entries, &header)?;

    let mut backup_note = String::new();
    if let Some(dir) = backup_dir {
        let _ = fs::create_dir_all(dir);
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let bname = format!("hosts-{ts}.bak");
        let bpath = dir.join(&bname);
        if fs::write(&bpath, &prev).is_ok() {
            backup_note = format!(" Backup saved as {bname}.");
            let all = list_hosts_backups(Some(dir));
            for old in all.into_iter().skip(20) {
                let _ = fs::remove_file(dir.join(old));
            }
        }
    }

    fs::write(&path, rendered)
        .map_err(|e| format!("Failed writing {}: {e}", path.display()))?;
    flush_dns_quiet();
    Ok(format!(
        "Saved {} hosts entry(s) and flushed DNS.{backup_note}",
        entries.len()
    ))
}

pub fn restore_hosts_backup(filename: &str, backup_dir: Option<&Path>) -> Result<String, String> {
    system_controls::require_admin()?;
    let clean = filename.trim();
    if clean.is_empty()
        || !clean.starts_with("hosts-")
        || !clean.ends_with(".bak")
        || clean.contains('/')
        || clean.contains('\\')
        || clean.contains("..")
    {
        return Err("Invalid hosts backup filename.".into());
    }
    let dir = backup_dir.ok_or("Hosts backup directory is unavailable.")?;
    let src = dir.join(clean);
    if !src.is_file() {
        return Err(format!("Backup not found: {clean}"));
    }
    let dst = hosts_file_path();
    fs::copy(&src, &dst).map_err(|e| format!("Failed restoring hosts backup: {e}"))?;
    flush_dns_quiet();
    Ok(format!("Restored hosts file from {clean} and flushed DNS."))
}

// =========================================================================
// 4. ENVIRONMENT VARIABLES (`PATH`) EDITOR (Duplicates + Missing + Broadcast)
// =========================================================================

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PathEntryInfo {
    pub raw: String,
    pub expanded: String,
    pub exists: bool,
    pub is_duplicate: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PathEditorData {
    pub user: Vec<PathEntryInfo>,
    pub machine: Vec<PathEntryInfo>,
    pub is_admin: bool,
}

fn expand_env_vars(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        if let Some(end) = after.find('%') {
            let name = &after[..end];
            if !name.is_empty()
                && !name.contains(' ')
                && let Ok(val) = std::env::var(name)
            {
                out.push_str(&val);
            } else {
                out.push('%');
                out.push_str(name);
                out.push('%');
            }
            rest = &after[end + 1..];
        } else {
            out.push('%');
            rest = after;
            break;
        }
    }
    out.push_str(rest);
    out
}

fn normalize_path_key(raw: &str) -> String {
    expand_env_vars(raw)
        .trim()
        .trim_end_matches(['\\', '/'])
        .to_ascii_lowercase()
}

fn analyze_path_entries(raw_entries: &[String]) -> Vec<PathEntryInfo> {
    let mut seen = HashSet::new();
    raw_entries
        .iter()
        .map(|raw| raw.trim())
        .filter(|s| !s.is_empty())
        .map(|s| {
            let expanded = expand_env_vars(s);
            let exists = Path::new(&expanded).is_dir();
            let norm = normalize_path_key(s);
            let is_duplicate = !seen.insert(norm);
            PathEntryInfo {
                raw: s.to_owned(),
                expanded,
                exists,
                is_duplicate,
            }
        })
        .collect()
}

fn decode_reg_string(val: &RegValue) -> String {
    let u16s: Vec<u16> = val
        .bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&[lo, hi]| u16::from_le_bytes([lo, hi]))
        .collect();
    utf16_slice_to_string(&u16s)
}

fn read_scope_path(scope: &str) -> Vec<String> {
    let open = if scope == "machine" {
        RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(
            r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
            KEY_READ,
        )
    } else {
        RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags("Environment", KEY_READ)
    };
    let Ok(key) = open else {
        return Vec::new();
    };
    let Ok(val) = key.get_raw_value("Path") else {
        return Vec::new();
    };
    decode_reg_string(&val)
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

fn validate_machine_path_guard(entries: &[String]) -> Result<(), String> {
    if entries.is_empty() {
        return Err("Refusing to save an empty System PATH.".into());
    }
    let has_system32 = entries.iter().any(|e| {
        let low = normalize_path_key(e);
        low.ends_with(r"\windows\system32") || low == "%systemroot%\\system32"
    });
    if !has_system32 {
        return Err(
            "Refusing to remove Windows System32 from the System PATH (required by Windows).".into(),
        );
    }
    Ok(())
}

pub fn read_path_entries() -> Result<PathEditorData, String> {
    Ok(PathEditorData {
        user: analyze_path_entries(&read_scope_path("user")),
        machine: analyze_path_entries(&read_scope_path("machine")),
        is_admin: native::elevated(),
    })
}

pub fn save_path_entries(scope: &str, entries: &[String]) -> Result<String, String> {
    let sc = scope.trim().to_ascii_lowercase();
    if sc != "user" && sc != "machine" {
        return Err("PATH scope must be 'user' or 'machine'.".into());
    }
    let cleaned: Vec<String> = entries
        .iter()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty() && !s.contains(';'))
        .collect();
    if sc == "machine" {
        system_controls::require_admin()?;
        validate_machine_path_guard(&cleaned)?;
    }

    let joined = cleaned.join(";");
    let wide_val = wide_nul(&joined);
    let bytes: Vec<u8> = wide_val.into_iter().flat_map(u16::to_le_bytes).collect();
    let reg_val = RegValue {
        bytes: bytes.into(),
        vtype: RegType::REG_EXPAND_SZ,
    };

    let key = if sc == "machine" {
        RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(
            r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
            KEY_WRITE,
        )
    } else {
        RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags("Environment", KEY_WRITE)
    }
    .map_err(|e| format!("Failed opening {sc} Environment registry key: {e}"))?;

    key.set_raw_value("Path", &reg_val)
        .map_err(|e| format!("Failed writing {sc} PATH: {e}"))?;

    let env_w = wide_nul("Environment");
    let mut res = 0usize;
    unsafe {
        let _ = SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            env_w.as_ptr() as isize,
            SMTO_ABORTIFHUNG,
            2000,
            &mut res,
        );
    }
    Ok(format!(
        "Saved {} {sc} PATH entry(s) and broadcast WM_SETTINGCHANGE.",
        cleaned.len()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locker_protection_blocks_anticheat_and_os_processes() {
        assert!(is_protected_locker_process(0, "System Idle Process", None).is_some());
        assert!(is_protected_locker_process(4, "System", None).is_some());
        assert!(is_protected_locker_process(std::process::id(), "RustCoreWatch.exe", None).is_some());
        assert!(is_protected_locker_process(1234, "vgc.exe", Some(r"C:\Program Files\Riot Vanguard\vgc.exe")).is_some());
        assert!(is_protected_locker_process(2345, "EasyAntiCheat_EOS.exe", None).is_some());
        assert!(is_protected_locker_process(3456, "lsass.exe", None).is_some());
        assert!(is_protected_locker_process(4567, "csrss.exe", None).is_some());
        assert!(is_protected_locker_process(9999, "notepad.exe", Some(r"C:\Windows\notepad.exe")).is_none());
    }

    #[test]
    fn hosts_parser_and_renderer_roundtrip_and_validate() {
        let sample = "# Header comment\r\n127.0.0.1 localhost # local\r\n# 192.168.1.50 nas.home # disabled\r\n";
        let entries = parse_hosts_text(sample);
        assert_eq!(entries.len(), 2);
        assert!(entries[0].enabled);
        assert_eq!(entries[0].ip, "127.0.0.1");
        assert_eq!(entries[0].hostnames, "localhost");
        assert_eq!(entries[0].comment, "local");
        assert!(!entries[1].enabled);
        assert_eq!(entries[1].ip, "192.168.1.50");
        assert_eq!(entries[1].hostnames, "nas.home");

        let rendered = render_hosts_entries(&entries, &["# Header comment".into()]).unwrap();
        assert!(rendered.contains("127.0.0.1 localhost # local"));
        assert!(rendered.contains("# 192.168.1.50 nas.home # disabled"));

        let bad = vec![HostsEntry {
            enabled: true,
            ip: "not-an-ip".into(),
            hostnames: "example.com".into(),
            comment: String::new(),
        }];
        assert!(render_hosts_entries(&bad, &[]).is_err());
    }

    #[test]
    fn path_analyzer_detects_duplicates_missing_and_protects_system32() {
        let tmp = tempfile::tempdir().unwrap();
        let existing = tmp.path().to_string_lossy().into_owned();
        let existing_slash = format!("{existing}\\");
        let missing = tmp.path().join("does-not-exist-xyz").to_string_lossy().into_owned();
        let analyzed = analyze_path_entries(&[existing.clone(), existing_slash, missing]);
        assert_eq!(analyzed.len(), 3);
        assert!(analyzed[0].exists && !analyzed[0].is_duplicate);
        assert!(analyzed[1].exists && analyzed[1].is_duplicate);
        assert!(!analyzed[2].exists && !analyzed[2].is_duplicate);

        assert!(validate_machine_path_guard(&[]).is_err());
        assert!(validate_machine_path_guard(&[r"C:\Tools".into()]).is_err());
        assert!(validate_machine_path_guard(&[r"C:\Windows\System32".into()]).is_ok());
    }
}
