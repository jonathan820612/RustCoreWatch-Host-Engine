use crate::{dashboard_actions, dashboard_runtimes, native, preferences::Directories};
use serde::{Deserialize, Serialize};
use std::{
    io::{Read, Write},
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
};
use tauri::{
    AppHandle, Emitter, Manager,
    menu::{Menu, MenuItem, PredefinedMenuItem, Submenu},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};
use windows::{
    Win32::{
        Foundation::HWND,
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoTaskMemFree, CoUninitialize,
        },
        UI::Shell::{
            FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS,
            FileOpenDialog, FileSaveDialog, IFileDialog, IShellItem, SHCreateItemFromParsingName,
            SIGDN_FILESYSPATH,
        },
    },
    core::PCWSTR,
};
use winreg::{
    RegKey,
    enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE},
};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const STARTUP_NAME: &str = "RustCoreWatch";
const STARTUP_TASK_NAME: &str = "RustCoreWatch_AutoStart";
const TASK_CACHE_TREE: &str =
    r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\TaskCache\Tree\RustCoreWatch_AutoStart";
const RELEASES: &str = "https://github.com/jonathan820612/RustCoreWatch-Host-Engine/releases";
const OFFICIAL_RELEASE_PREFIXES: &[&str] = &[
    "https://github.com/jonathan820612/RustCoreWatch-Host-Engine/releases/download/",
    "https://github.com/jonathan820612/CoreWatch-Host-Engine/releases/download/",
];

fn is_official_release_download_url(url: &str) -> bool {
    OFFICIAL_RELEASE_PREFIXES
        .iter()
        .any(|prefix| url.starts_with(prefix))
}
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Serialize)]
pub struct Startup {
    pub enabled: bool,
    detail: &'static str,
}

fn launch_command_for(exe: &Path) -> String {
    format!("\"{}\" --autostart", exe.display())
}

fn extract_run_exe(value: &str) -> &str {
    let trimmed = value.trim();
    if let Some(rest) = trimmed.strip_prefix('"') {
        rest.split('"').next().unwrap_or(rest)
    } else {
        trimmed.split_whitespace().next().unwrap_or(trimmed)
    }
}

/// Fast, zero-subprocess check whether a legacy elevated logon Scheduled Task exists (v2.0–v2.2).
pub fn has_startup_task() -> bool {
    RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(TASK_CACHE_TREE)
        .is_ok()
}

fn delete_startup_task() -> Result<(), String> {
    if !has_startup_task() {
        return Ok(());
    }
    use std::os::windows::process::CommandExt;
    let output = std::process::Command::new("schtasks.exe")
        .args(["/Delete", "/TN", STARTUP_TASK_NAME, "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|error| format!("Could not invoke Task Scheduler: {error}"))?;
    if !output.status.success() && has_startup_task() {
        if !native::elevated() {
            return Err(
                "Administrator access is required to remove the legacy logon task. Restart as Administrator first."
                    .into(),
            );
        }
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(if stderr.is_empty() {
            "Windows Task Scheduler could not remove the legacy logon task.".into()
        } else {
            stderr
        });
    }
    Ok(())
}

pub fn startup() -> Result<Startup, String> {
    if has_startup_task() {
        return Ok(Startup {
            enabled: true,
            detail: "Enabled (Administrator logon task)",
        });
    }
    let user = RegKey::predef(HKEY_CURRENT_USER);
    let value = user
        .open_subkey(RUN)
        .and_then(|key| key.get_value::<String, _>(STARTUP_NAME));
    let current_exe = std::env::current_exe()
        .map_err(|error| error.to_string())?
        .to_string_lossy()
        .into_owned();
    match value {
        Ok(value) if extract_run_exe(&value).eq_ignore_ascii_case(&current_exe) => {
            let disabled = user
                .open_subkey(APPROVED)
                .and_then(|key| key.get_raw_value(STARTUP_NAME))
                .ok()
                .and_then(|record| record.bytes.first().copied())
                .is_some_and(|value| value & 1 != 0);
            Ok(Startup {
                enabled: !disabled,
                detail: if disabled {
                    "Disabled in Windows Startup Apps"
                } else {
                    "Enabled for this Windows user"
                },
            })
        }
        Ok(_) => Ok(Startup {
            enabled: false,
            detail: "Startup entry points to another installation",
        }),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Startup {
            enabled: false,
            detail: "Disabled",
        }),
        Err(error) => Err(error.to_string()),
    }
}

pub fn set_startup_with_mode(exe: &Path, enabled: bool, _run_as_admin: bool) -> Result<(), String> {
    let user = RegKey::predef(HKEY_CURRENT_USER);
    let (run, _) = user.create_subkey(RUN).map_err(|error| error.to_string())?;
    // Clean up any legacy elevated Scheduled Task from v2.0-v2.2 if present (best-effort when non-elevated).
    if has_startup_task() && native::elevated() {
        let _ = delete_startup_task();
    }
    if !enabled {
        ignore_missing(run.delete_value(STARTUP_NAME)).map_err(|error| error.to_string())?;
        delete_startup_task()?;
        return Ok(());
    }
    // Always use standard per-user HKCU Run startup (never hidden schtasks.exe /RL HIGHEST).
    // When "Start as Administrator" is enabled, RustCoreWatch requests standard UAC elevation on launch.
    if let Ok((approved, _)) = user.create_subkey(APPROVED) {
        ignore_missing(approved.delete_value(STARTUP_NAME)).map_err(|error| error.to_string())?;
    }
    run.set_value(STARTUP_NAME, &launch_command_for(exe))
        .map_err(|error| error.to_string())
}

pub fn set_startup_for_current(enabled: bool, run_as_admin: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    set_startup_with_mode(&exe, enabled, run_as_admin)
}

fn ignore_missing(result: std::io::Result<()>) -> std::io::Result<()> {
    result.or_else(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            Ok(())
        } else {
            Err(error)
        }
    })
}

pub fn tray(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "restore", "Open RustCoreWatch", true, None::<&str>)?;
    let mode_normal = MenuItem::with_id(app, "mode:normal", "Normal", true, None::<&str>)?;
    let mode_work = MenuItem::with_id(app, "mode:work", "Work / Focus", true, None::<&str>)?;
    let mode_gaming = MenuItem::with_id(app, "mode:gaming", "Gaming", true, None::<&str>)?;
    let mode_stream = MenuItem::with_id(
        app,
        "mode:streaming",
        "Streaming / Present",
        true,
        None::<&str>,
    )?;
    let mode_night = MenuItem::with_id(app, "mode:night", "Night", true, None::<&str>)?;
    let mode_revert = MenuItem::with_id(app, "mode:revert", "Revert Baseline", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let modes_sub = Submenu::with_items(
        app,
        "Switch Mode",
        true,
        &[
            &mode_normal,
            &mode_work,
            &mode_gaming,
            &mode_stream,
            &mode_night,
            &sep,
            &mode_revert,
        ],
    )?;
    let hud_toggle = MenuItem::with_id(app, "hud:toggle", "Toggle Micro-HUD", true, None::<&str>)?;
    let hud_setup = MenuItem::with_id(
        app,
        "hud:setup",
        "Configure Micro-HUD...",
        true,
        None::<&str>,
    )?;
    let hud_unlock = MenuItem::with_id(
        app,
        "hud:unlock",
        "Unlock Click-Through",
        true,
        None::<&str>,
    )?;
    let hud_sub = Submenu::with_items(
        app,
        "Micro-HUD",
        true,
        &[&hud_toggle, &hud_setup, &hud_unlock],
    )?;
    let rgb_blackout = MenuItem::with_id(
        app,
        "rgb:blackout",
        "RGB Stealth Blackout",
        true,
        None::<&str>,
    )?;
    let settings = MenuItem::with_id(app, "settings", "Settings...", true, None::<&str>)?;
    let sep_exit = PredefinedMenuItem::separator(app)?;
    let restart = MenuItem::with_id(app, "restart", "Restart RustCoreWatch", true, None::<&str>)?;
    let exit = MenuItem::with_id(app, "quit", "Exit", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &open,
            &modes_sub,
            &hud_sub,
            &rgb_blackout,
            &settings,
            &sep_exit,
            &restart,
            &exit,
        ],
    )?;
    let mut tray = TrayIconBuilder::with_id("corewatch")
        .menu(&menu)
        .tooltip("RustCoreWatch")
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| {
            let id = event.id().as_ref();
            if id == "rgb:blackout" {
                let rgb = app
                    .state::<std::sync::Arc<crate::rgb_studio::RgbEngine>>()
                    .inner()
                    .clone();
                std::thread::spawn(move || {
                    let _ = rgb.execute(crate::rgb_studio::RgbAction::Blackout);
                });
                return;
            }
            if let Some(mode) = id.strip_prefix("mode:") {
                let mgr = app
                    .state::<std::sync::Arc<crate::profiles::ProfileManager>>()
                    .inner()
                    .clone();
                let rgb = app
                    .state::<std::sync::Arc<crate::rgb_studio::RgbEngine>>()
                    .inner()
                    .clone();
                let handle = app.clone();
                let mode_id = mode.to_owned();
                let action = if mode == "revert" {
                    crate::profiles::ProfileAction::RevertBaseline
                } else {
                    crate::profiles::ProfileAction::Activate {
                        id: mode.to_owned(),
                    }
                };
                std::thread::spawn(move || {
                    if mgr.execute(action).is_ok() {
                        if mode_id != "revert" {
                            rgb.on_profile_activated(&mode_id);
                        }
                        let bg_active = handle
                            .state::<std::sync::Arc<crate::smart_alerts::AlertsEngine>>()
                            .has_enabled_rules()
                            || rgb.needs_thermal_telemetry();
                        handle
                            .state::<std::sync::Arc<crate::Dashboard>>()
                            .sync_watchdog(bg_active);
                        let _ = handle.emit_to("main", "profiles-changed", ());
                    }
                });
                return;
            }
            match id {
                "restore" => restore(app),
                "hud:toggle" => {
                    let dash = app
                        .state::<std::sync::Arc<crate::Dashboard>>()
                        .inner()
                        .clone();
                    crate::hud_win32::init(dash);
                    let _ = crate::hud_win32::toggle();
                    let _ = app.emit_to("main", "hud-state-changed", crate::hud_win32::status());
                }
                "hud:setup" => {
                    restore(app);
                    let _ = app.emit_to("main", "open-hud-setup", ());
                }
                "hud:unlock" => {
                    let dash = app
                        .state::<std::sync::Arc<crate::Dashboard>>()
                        .inner()
                        .clone();
                    crate::hud_win32::init(dash);
                    let _ = crate::hud_win32::set_click_through(false);
                    let _ = app.emit_to("main", "hud-state-changed", crate::hud_win32::status());
                }
                "settings" => {
                    restore(app);
                    let _ = app.emit_to("main", "open-settings", ());
                }
                "restart" => {
                    let handle = app.clone();
                    std::thread::spawn(move || {
                        if crate::dashboard_actions::relaunch().is_ok() {
                            handle.exit(0);
                        }
                    });
                }
                "quit" => crate::initiate_app_exit(app),
                _ => (),
            }
        })
        .on_tray_icon_event(|tray, event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                restore(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

fn restore(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        crate::webview_mem::resume(&window);
        let dash = app.state::<std::sync::Arc<crate::Dashboard>>();
        let first_show = !dash
            .window_shown_once
            .swap(true, std::sync::atomic::Ordering::AcqRel);
        let initial_bounds = first_show
            .then(|| {
                app.state::<std::sync::Arc<crate::preferences::Store>>()
                    .state()
                    .settings
                    .window_bounds
            })
            .flatten();
        if let Some(bounds) = initial_bounds {
            crate::apply_main_window_bounds(&window, &dash, bounds);
        }
        let was_minimized = window.is_minimized().unwrap_or(false);
        let _ = window.show();
        if was_minimized {
            let _ = window.unminimize();
        }
        if initial_bounds.is_some_and(|b| b.maximized) {
            let _ = window.maximize();
        }
        let _ = window.set_focus();
        dash.minimize(false, false);
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Location {
    Projects,
    Exports,
    Wsl,
    Organizer,
    Editor,
}

impl Location {
    pub fn path(self, directories: &Directories) -> &Path {
        Path::new(match self {
            Self::Projects => &directories.projects_root,
            Self::Exports => &directories.exports_root,
            Self::Wsl => &directories.wsl_install_root,
            Self::Organizer => &directories.organizer_dest_root,
            Self::Editor => &directories.editor_path,
        })
    }

    pub fn is_editor(self) -> bool {
        matches!(self, Self::Editor)
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Editor {
    VsCode,
    Cursor,
}

pub fn detect_editor(editor: Editor) -> Option<PathBuf> {
    let (exe, local, system) = match editor {
        Editor::VsCode => (
            "Code.exe",
            r"Programs\Microsoft VS Code",
            "Microsoft VS Code",
        ),
        Editor::Cursor => ("Cursor.exe", r"Programs\cursor", "Cursor"),
    };
    let key = format!(r"Software\Microsoft\Windows\CurrentVersion\App Paths\{exe}");
    [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE]
        .into_iter()
        .filter_map(|hive| {
            let path: String = RegKey::predef(hive)
                .open_subkey(&key)
                .ok()?
                .get_value("")
                .ok()?;
            Some(PathBuf::from(path.trim_matches('"')))
        })
        .chain(
            std::env::var_os("LOCALAPPDATA").map(|root| PathBuf::from(root).join(local).join(exe)),
        )
        .chain(
            ["ProgramFiles", "ProgramFiles(x86)"]
                .into_iter()
                .filter_map(std::env::var_os)
                .map(|root| PathBuf::from(root).join(system).join(exe)),
        )
        .find(|path| path.is_absolute() && path.is_file())
}

pub enum Picker {
    Directory,
    Editor,
    Image,
    LogFile,
    ThemeOpen,
    ThemeSave,
    BoardLayoutOpen,
    BoardLayoutSave,
    ReportSave,
    AnyFile,
}

pub fn pick(owner: isize, initial: PathBuf, picker: Picker) -> Result<Option<PathBuf>, String> {
    std::thread::spawn(move || {
        struct Apartment;
        impl Drop for Apartment {
            fn drop(&mut self) {
                unsafe { CoUninitialize() };
            }
        }
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let _apartment = Apartment;
            let save = matches!(
                picker,
                Picker::ThemeSave | Picker::BoardLayoutSave | Picker::ReportSave
            );
            let dialog: IFileDialog = CoCreateInstance(
                if save {
                    &FileSaveDialog
                } else {
                    &FileOpenDialog
                },
                None,
                CLSCTX_INPROC_SERVER,
            )?;
            let mut options = dialog.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST;
            if matches!(picker, Picker::Directory) {
                options |= FOS_PICKFOLDERS;
            } else if !save {
                options |= FOS_FILEMUSTEXIST;
            }
            dialog.SetOptions(options)?;
            if let Some(folder) = initial
                .ancestors()
                .find(|folder| folder.is_absolute() && folder.is_dir())
            {
                let value: Vec<_> = folder
                    .as_os_str()
                    .encode_wide()
                    .chain(std::iter::once(0))
                    .collect();
                if let Ok(item) =
                    SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(value.as_ptr()), None)
                {
                    dialog.SetFolder(&item)?;
                }
            }
            let filter = match picker {
                Picker::Editor => Some(("Executable", "*.exe")),
                Picker::Image => Some(("Images", "*.png;*.jpg;*.jpeg;*.webp")),
                Picker::LogFile => Some(("Log & Text Files", "*.log;*.txt;*.out;*.csv;*.json;*.*")),
                Picker::ThemeOpen | Picker::ThemeSave => Some(("CoreWatch Theme", "*.json")),
                Picker::BoardLayoutOpen | Picker::BoardLayoutSave => {
                    Some(("CoreWatch Board Layout", "*.json"))
                }
                Picker::ReportSave => Some(("Markdown report", "*.md")),
                Picker::AnyFile => Some(("All Files", "*.*")),
                _ => None,
            };
            if let Some((name, pattern)) = filter {
                use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
                let name = native::wide(name);
                let pattern = native::wide(pattern);
                dialog.SetFileTypes(&[COMDLG_FILTERSPEC {
                    pszName: PCWSTR(name.as_ptr()),
                    pszSpec: PCWSTR(pattern.as_ptr()),
                }])?;
            }
            if save {
                let default_report_name;
                let default_board_name;
                let (ext, name) = if matches!(picker, Picker::ReportSave) {
                    default_report_name = initial
                        .file_name()
                        .and_then(|n| n.to_str())
                        .filter(|n| !n.is_empty())
                        .unwrap_or("corewatch-report.md")
                        .to_string();
                    ("md", default_report_name.as_str())
                } else if matches!(picker, Picker::BoardLayoutSave) {
                    default_board_name = initial
                        .file_name()
                        .and_then(|n| n.to_str())
                        .filter(|n| !n.is_empty())
                        .unwrap_or("motherboard-layout.json")
                        .to_string();
                    ("json", default_board_name.as_str())
                } else {
                    ("json", "corewatch-theme.json")
                };
                dialog.SetDefaultExtension(PCWSTR(native::wide(ext).as_ptr()))?;
                dialog.SetFileName(PCWSTR(native::wide(name).as_ptr()))?;
            }
            if let Err(error) = dialog.Show(Some(HWND(owner as _))) {
                if error.code().0 as u32 == 0x800704c7 {
                    return Ok(None);
                }
                return Err(error);
            }
            let result = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            use std::os::windows::ffi::OsStringExt;
            let selected = std::ffi::OsString::from_wide(result.as_wide());
            CoTaskMemFree(Some(result.0.cast()));
            Ok(Some(PathBuf::from(selected)))
        }
    })
    .join()
    .map_err(|_| "The Windows file dialog stopped unexpectedly.")?
    .map_err(|error: windows::core::Error| error.to_string())
}

pub fn open_location(location: Location, directories: &Directories) -> Result<(), String> {
    let path = location.path(directories);
    let path = if location.is_editor() {
        path.parent().ok_or("The editor path is unavailable.")?
    } else {
        path
    };
    dashboard_actions::open_directory(path)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseStatus {
    pub current: &'static str,
    pub latest: Option<String>,
    pub rust_release: Option<String>,
    pub update_available: bool,
    pub installer_name: Option<String>,
    pub installer_url: Option<String>,
    pub checksums_url: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
struct SemVer {
    major: u64,
    minor: u64,
    patch: u64,
    pre: Vec<String>,
}

fn parse_semver(raw: &str) -> Option<SemVer> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let without_build = trimmed.split('+').next().unwrap_or(trimmed);
    let (core, pre_str) = match without_build.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (without_build, None),
    };
    let mut nums = core.split('.').map(|s| s.parse::<u64>().ok());
    let major = nums.next()??;
    let minor = nums.next().flatten().unwrap_or(0);
    let patch = nums.next().flatten().unwrap_or(0);
    let pre = pre_str
        .map(|p| {
            p.split('.')
                .filter(|seg| !seg.is_empty())
                .map(|seg| seg.to_ascii_lowercase())
                .collect()
        })
        .unwrap_or_default();
    Some(SemVer {
        major,
        minor,
        patch,
        pre,
    })
}

pub fn compare_semver(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let (Some(va), Some(vb)) = (parse_semver(a), parse_semver(b)) else {
        return Ordering::Equal;
    };
    match (va.major, va.minor, va.patch).cmp(&(vb.major, vb.minor, vb.patch)) {
        Ordering::Equal => match (va.pre.is_empty(), vb.pre.is_empty()) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Greater, // 1.0.0 > 1.0.0-beta.1
            (false, true) => Ordering::Less,
            (false, false) => {
                for (sa, sb) in va.pre.iter().zip(vb.pre.iter()) {
                    let ord = match (sa.parse::<u64>(), sb.parse::<u64>()) {
                        (Ok(na), Ok(nb)) => na.cmp(&nb),
                        (Ok(_), Err(_)) => Ordering::Less,
                        (Err(_), Ok(_)) => Ordering::Greater,
                        (Err(_), Err(_)) => sa.cmp(sb),
                    };
                    if ord != Ordering::Equal {
                        return ord;
                    }
                }
                va.pre.len().cmp(&vb.pre.len())
            }
        },
        other => other,
    }
}

pub fn release_status() -> Result<ReleaseStatus, String> {
    #[derive(Deserialize)]
    struct Asset {
        name: String,
        #[serde(default)]
        browser_download_url: String,
    }
    #[derive(Deserialize)]
    struct Release {
        tag_name: String,
        draft: bool,
        assets: Vec<Asset>,
    }
    let url =
        "https://api.github.com/repos/jonathan820612/RustCoreWatch-Host-Engine/releases?per_page=20";
    let result = dashboard_runtimes::curl(url, "2097152")?
        .args(["--max-time", "15"])
        .output()
        .map_err(|error| error.to_string())?;
    if !result.status.success() {
        return Err(format!(
            "Release check failed. {}",
            String::from_utf8_lossy(&result.stderr).trim()
        ));
    }
    let releases: Vec<Release> =
        serde_json::from_slice(&result.stdout).map_err(|error| error.to_string())?;
    let latest = releases
        .iter()
        .find(|release| !release.draft)
        .map(|release| release.tag_name.clone());
    let rust_rel = releases.into_iter().find(|release| {
        !release.draft
            && release.assets.iter().any(|asset| {
                let name = asset.name.to_ascii_lowercase();
                (name.contains("rustcorewatch")
                    || (name.starts_with("corewatch") && name.contains("rust")))
                    && [".msi", ".exe", ".zip"]
                        .iter()
                        .any(|suffix| name.ends_with(suffix))
            })
    });
    let (rust_release, installer_name, installer_url, checksums_url) = if let Some(rel) = rust_rel {
        let setup = rel.assets.iter().find(|a| {
            let n = a.name.to_ascii_lowercase();
            n.contains("rustcorewatch") && n.ends_with("-setup.exe")
        });
        let sums = rel
            .assets
            .iter()
            .find(|a| a.name.to_ascii_lowercase().contains("sha256sums"));
        (
            Some(rel.tag_name),
            setup.map(|a| a.name.clone()),
            setup.map(|a| a.browser_download_url.clone()),
            sums.map(|a| a.browser_download_url.clone()),
        )
    } else {
        (None, None, None, None)
    };
    let current = env!("CARGO_PKG_VERSION");
    let update_available = rust_release
        .as_deref()
        .is_some_and(|tag| compare_semver(tag, current) == std::cmp::Ordering::Greater);
    Ok(ReleaseStatus {
        current,
        latest,
        rust_release,
        update_available,
        installer_name,
        installer_url,
        checksums_url,
    })
}

pub fn parse_sha256_manifest(manifest: &str, filename: &str) -> Option<String> {
    for line in manifest.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        if name.eq_ignore_ascii_case(filename)
            && hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

/// Downloads the latest RustCoreWatch installer, cryptographically verifies SHA-256 against
/// the release's SHA256SUMS.txt, and launches the verified installer.
pub fn download_and_install_update() -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let rel = release_status()?;
    if !rel.update_available {
        return Ok(format!(
            "RustCoreWatch v{} is already up to date.",
            rel.current
        ));
    }
    let installer_url = rel
        .installer_url
        .ok_or("Latest release does not include a Setup.exe installer asset.")?;
    let installer_name = rel
        .installer_name
        .ok_or("Installer filename missing from release metadata.")?;
    if !is_official_release_download_url(&installer_url) {
        return Err("Refused update URL outside official GitHub repository.".into());
    }
    let update_root = std::env::temp_dir().join("RustCoreWatch-Update");
    if let Ok(entries) = std::fs::read_dir(&update_root) {
        for entry in entries.flatten() {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
    std::fs::create_dir_all(&update_root).map_err(|e| e.to_string())?;
    if Path::new(&installer_name)
        .file_name()
        .and_then(|name| name.to_str())
        != Some(installer_name.as_str())
        || !installer_name.starts_with("RustCoreWatch-")
        || !installer_name.ends_with("-Setup.exe")
    {
        return Err("Unexpected update installer filename.".into());
    }
    let update_dir = update_root.join(format!(
        "{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    std::fs::create_dir(&update_dir).map_err(|e| e.to_string())?;
    let dest = update_dir.join(&installer_name);

    let dl = match dashboard_runtimes::curl(&installer_url, "104857600")?
        .args(["--max-time", "120", "-o"])
        .arg(&dest)
        .output()
    {
        Ok(out) => out,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&update_dir);
            return Err(format!("Download failed: {e}"));
        }
    };
    if !dl.status.success() || !dest.is_file() {
        let _ = std::fs::remove_dir_all(&update_dir);
        return Err("Failed downloading RustCoreWatch update installer.".into());
    }

    // Cryptographic SHA-256 verification when SHA256SUMS.txt is published
    if let Some(sums_url) = rel.checksums_url
        && is_official_release_download_url(&sums_url)
    {
        let sums_out = dashboard_runtimes::curl(&sums_url, "65536")?
            .args(["--max-time", "20"])
            .output()
            .map_err(|e| {
                let _ = std::fs::remove_dir_all(&update_dir);
                format!("Checksum fetch failed: {e}")
            })?;
        if sums_out.status.success() {
            let sums_txt = String::from_utf8_lossy(&sums_out.stdout);
            if let Some(expected) = parse_sha256_manifest(&sums_txt, &installer_name) {
                let bytes = std::fs::read(&dest).map_err(|e| e.to_string())?;
                let mut hasher = Sha256::new();
                hasher.update(&bytes);
                let actual = format!("{:x}", hasher.finalize());
                if actual != expected {
                    let _ = std::fs::remove_dir_all(&update_dir);
                    return Err(format!(
                        "SHA-256 verification FAILED (expected {expected}, got {actual}). Update aborted for safety."
                    ));
                }
            }
        }
    }

    use std::os::windows::fs::OpenOptionsExt;
    let installer = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&dest)
        .map_err(|error| error.to_string())?;
    if let Err(err) = crate::publisher::verify_installer(&dest, &installer) {
        drop(installer);
        let _ = std::fs::remove_dir_all(&update_dir);
        return Err(err);
    }

    if let Err(e) = std::process::Command::new(&dest)
        .args(["/CLOSEAPPLICATIONS", "/RESTARTAPPLICATIONS"])
        .spawn()
    {
        drop(installer);
        let _ = std::fs::remove_dir_all(&update_dir);
        return Err(format!("Could not launch verified installer: {e}"));
    }
    Ok(format!(
        "Publisher signature verified. Launched {installer_name} — follow the installer to finish updating."
    ))
}

pub fn open_releases() -> Result<(), String> {
    dashboard_actions::shell_open(RELEASES, None, false)
}

pub fn read_file(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(limit as u64 + 1).read_to_end(&mut bytes))
        .map_err(|error| error.to_string())?;
    if bytes.len() > limit {
        return Err("The selected file is too large.".into());
    }
    Ok(bytes)
}

pub fn export_theme(path: &Path, theme: &crate::preferences::Theme) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(theme).map_err(|error| error.to_string())?;
    write_export(path, &bytes)
}

pub fn write_export(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path.parent().ok_or("Choose an export folder.")?;
    let mut file = tempfile::NamedTempFile::new_in(parent).map_err(|error| error.to_string())?;
    file.write_all(bytes).map_err(|error| error.to_string())?;
    file.persist(path).map_err(|error| error.to_string())?;
    Ok(())
}

pub fn set_opacity(window: &tauri::WebviewWindow, percent: u8) -> Result<(), String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let hwnd = window.hwnd().map_err(|error| error.to_string())?.0;
    let alpha = (u16::from(percent.clamp(50, 100)) * 255 / 100) as u8;
    unsafe {
        let flags = GetWindowLongW(hwnd, GWL_EXSTYLE);
        if alpha == 255 && flags & WS_EX_LAYERED as i32 == 0 {
            return Ok(());
        }
        SetWindowLongW(hwnd, GWL_EXSTYLE, flags | WS_EX_LAYERED as i32);
        if SetLayeredWindowAttributes(hwnd, 0, alpha, LWA_ALPHA) == 0 {
            SetWindowLongW(hwnd, GWL_EXSTYLE, flags);
            return Err(std::io::Error::last_os_error().to_string());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cmp::Ordering;

    #[test]
    fn semver_orders_betas_and_stable_releases_accurately() {
        assert_eq!(
            compare_semver("v1.0.0-beta.2", "1.0.0-beta.1"),
            Ordering::Greater
        );
        assert_eq!(compare_semver("1.0.0", "1.0.0-beta.9"), Ordering::Greater);
        assert_eq!(compare_semver("v1.0.0-beta.1", "v0.9.3"), Ordering::Greater);
        assert_eq!(
            compare_semver("v1.0.0-beta.10", "v1.0.0-beta.2"),
            Ordering::Greater
        );
        assert_eq!(
            compare_semver("v1.0.0-beta.1", "1.0.0-beta.1"),
            Ordering::Equal
        );
    }

    #[test]
    fn parses_sha256_manifest_formats() {
        let manifest = "\
# RustCoreWatch checksums
e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855  RustCoreWatch-2.0.0-Setup.exe
ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789 *RustCoreWatch-2.0.0-Portable.zip
";
        assert_eq!(
            parse_sha256_manifest(manifest, "RustCoreWatch-2.0.0-Setup.exe").as_deref(),
            Some("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855")
        );
        assert_eq!(
            parse_sha256_manifest(manifest, "RustCoreWatch-2.0.0-Portable.zip").as_deref(),
            Some("abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789")
        );
        assert_eq!(parse_sha256_manifest(manifest, "missing.exe"), None);
    }

    #[test]
    fn validates_official_release_download_urls() {
        assert!(is_official_release_download_url(
            "https://github.com/jonathan820612/RustCoreWatch-Host-Engine/releases/download/v2.4.5/RustCoreWatch-2.4.5-Setup.exe"
        ));
        assert!(is_official_release_download_url(
            "https://github.com/jonathan820612/CoreWatch-Host-Engine/releases/download/v2.4.0-beta.7/RustCoreWatch-2.4.0-beta.7-Setup.exe"
        ));
        assert!(!is_official_release_download_url(
            "https://evil.example/jonathan820612/RustCoreWatch-Host-Engine/releases/download/v2.4.5/Setup.exe"
        ));
        assert!(!is_official_release_download_url(
            "https://github.com/otheruser/RustCoreWatch-Host-Engine/releases/download/v2.4.5/Setup.exe"
        ));
    }
}
