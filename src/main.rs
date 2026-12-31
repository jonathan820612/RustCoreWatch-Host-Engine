#![windows_subsystem = "windows"]

mod aio_hid;
mod app_icons;
mod app_installer;
mod app_settings;
mod backup_sync;
mod battery;
mod config_doctor;
mod camera_control;
mod creator_studio;
mod dashboard_actions;
mod dashboard_runtimes;
mod details;
mod devices;
mod devices_tree;
mod diagnostics;
mod disk_map;
mod disk_partitioner;
mod display_control;
mod docker_services;
mod event_log;
mod fast;
mod file_organizer;
mod game_blackbox;
mod game_profiles;
mod gamepad;
mod gamepad_kbm;
mod github;
mod historian;
mod home_assistant;
mod homelab;
mod hud_fps;
mod hud_win32;
mod hw_sensors;
mod input_lab;
mod installed_apps;
mod jira;
mod lan_mesh;
mod module_access;
mod native;
mod net_traffic;
mod network;
mod network_test;
mod night_light;
mod obs_ws;
mod opnsense;
mod peripheral_recovery;
mod pdh;
mod phone_link;
mod plugins;
mod pnp_bus;
mod popouts;
mod power_resume;
mod preferences;
mod profiles;
mod proxmox;
mod publisher;
mod rgb_hid;
mod rgb_nvapi;
mod rgb_smbus;
mod rgb_studio;
mod scenes;
mod secrets;
mod security_repair;
mod sensors;
mod sharing;
mod slowdown_check;
mod smart_alerts;
mod snapshots;
mod ssh_certs;
mod startup;
mod game_stores;
mod steam_profile;
mod storage;
mod system_controls;
mod system_log;
mod power_tools;
mod tasks;
mod telemetry_hub;
mod thermal;
mod thermal_providers;
mod truenas;
mod update_center;
mod vigem;
mod webview_mem;
mod wifi_analyzer;
mod windows_system;
mod window_menu;
mod write_watch;
mod wsl;

use preferences::PollingProfile;
use serde::Serialize;
use std::{
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicPtr, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use tauri::{Manager, State, WindowEvent};

const PROCESS_INTERVAL: Duration = Duration::from_secs(3);

static SHUTDOWN_STARTED: AtomicBool = AtomicBool::new(false);
static EXIT_REQUESTED: AtomicBool = AtomicBool::new(false);
static SINGLE_INSTANCE_HANDLE: AtomicPtr<core::ffi::c_void> =
    AtomicPtr::new(std::ptr::null_mut());

pub(crate) fn release_single_instance_mutex() {
    let raw = SINGLE_INSTANCE_HANDLE.swap(std::ptr::null_mut(), Ordering::AcqRel);
    if !raw.is_null() {
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(raw);
        }
    }
}

fn lock_or_recover<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

struct AtomicResetGuard<'a>(&'a AtomicBool);
impl Drop for AtomicResetGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

fn clamp_bounds_to_work_area(
    bounds: preferences::WindowBounds,
    work_left: i32,
    work_top: i32,
    work_right: i32,
    work_bottom: i32,
) -> preferences::WindowBounds {
    let work_w = (work_right - work_left).max(480);
    let work_h = (work_bottom - work_top).max(520);
    let width = (bounds.width as i32).clamp(480, work_w);
    let height = (bounds.height as i32).clamp(520, work_h);
    let max_x = work_right.saturating_sub(width).max(work_left);
    let max_y = work_bottom.saturating_sub(height).max(work_top);
    let right = bounds.x.saturating_add(width);
    let bottom = bounds.y.saturating_add(height);
    let overlap_w = right.min(work_right) - bounds.x.max(work_left);
    let overlap_h = bottom.min(work_bottom) - bounds.y.max(work_top);
    let (x, y) = if overlap_w >= 80 && overlap_h >= 60 {
        // Keep title bar reachable at the top edge and at least 120px horizontally on-screen.
        let min_x = work_left.saturating_sub(width).saturating_add(120);
        let max_vis_x = work_right.saturating_sub(120).max(min_x);
        let max_vis_y = work_bottom.saturating_sub(60).max(work_top);
        (
            bounds.x.clamp(min_x, max_vis_x),
            bounds.y.clamp(work_top, max_vis_y),
        )
    } else {
        (
            bounds.x.clamp(work_left, max_x),
            bounds.y.clamp(work_top, max_y),
        )
    };
    preferences::WindowBounds {
        x,
        y,
        width: width as u32,
        height: height as u32,
        maximized: bounds.maximized,
    }
}

fn clamp_window_bounds_to_monitors(bounds: preferences::WindowBounds) -> preferences::WindowBounds {
    use windows_sys::Win32::{
        Foundation::RECT,
        Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect},
    };
    let req = RECT {
        left: bounds.x,
        top: bounds.y,
        right: bounds.x.saturating_add(bounds.width.max(480) as i32),
        bottom: bounds.y.saturating_add(bounds.height.max(520) as i32),
    };
    unsafe {
        let monitor = MonitorFromRect(&req, MONITOR_DEFAULTTONEAREST);
        if !monitor.is_null() {
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..std::mem::zeroed()
            };
            if GetMonitorInfoW(monitor, &mut info) != 0 {
                return clamp_bounds_to_work_area(
                    bounds,
                    info.rcWork.left,
                    info.rcWork.top,
                    info.rcWork.right,
                    info.rcWork.bottom,
                );
            }
        }
    }
    bounds
}

fn apply_main_window_bounds(
    window: &tauri::WebviewWindow,
    state: &Dashboard,
    bounds: preferences::WindowBounds,
) -> preferences::WindowBounds {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos,
    };
    let clamped = clamp_window_bounds_to_monitors(bounds);
    *lock_or_recover(&state.last_normal_bounds) = Some(preferences::WindowBounds {
        maximized: false,
        ..clamped
    });
    if let Ok(hwnd) = window.hwnd() {
        let hwnd_raw = hwnd.0 as windows_sys::Win32::Foundation::HWND;
        unsafe {
            // Move to the target monitor first so Windows updates per-monitor DPI context
            // before applying the saved physical dimensions (prevents WM_DPICHANGED size drift).
            let _ = SetWindowPos(
                hwnd_raw,
                std::ptr::null_mut(),
                clamped.x,
                clamped.y,
                0,
                0,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSIZE,
            );
            let _ = SetWindowPos(
                hwnd_raw,
                std::ptr::null_mut(),
                clamped.x,
                clamped.y,
                clamped.width as i32,
                clamped.height as i32,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    } else {
        let _ = window.set_position(tauri::PhysicalPosition::new(clamped.x, clamped.y));
        let _ = window.set_size(tauri::PhysicalSize::new(clamped.width, clamped.height));
    }
    clamped
}

#[derive(Default)]
struct Dashboard {
    fast: Mutex<Option<Arc<fast::FastSample>>>,
    details: Mutex<Option<(u64, Arc<details::Details>)>>,
    schedule: (Mutex<Schedule>, Condvar),
    smoke_test: bool,
    benchmark_idle: bool,
    low_memory_active: bool,
    rendered: AtomicBool,
    testing_network: AtomicBool,
    window_shown: AtomicBool,
    window_shown_once: AtomicBool,
    bounds_save_gen: std::sync::atomic::AtomicU64,
    bounds_debouncer_active: AtomicBool,
    last_normal_bounds: Mutex<Option<preferences::WindowBounds>>,
    shutting_down: AtomicBool,
    hardware_modules: module_access::HardwareModules,
    sensors: sensors::SensorBridge,
    disk_scan: Arc<disk_map::State>,
    write_watch: Arc<write_watch::WriteWatchState>,
    dropout_recorder: Arc<network_test::DropoutRecorder>,
    net_traffic: Arc<net_traffic::NetTrafficMonitor>,
    diagnostics_report: Mutex<Option<Arc<diagnostics::Report>>>,
    window_lock_mode: Mutex<preferences::WindowLockMode>,
    locked_position: Mutex<Option<tauri::PhysicalPosition<i32>>>,
}

#[derive(Serialize)]
struct DiagnosticsFrame {
    report: Arc<diagnostics::Report>,
    dismissed: Vec<event_log::Key>,
}

#[tauri::command]
async fn diagnostics_scan(
    dashboard: State<'_, Arc<Dashboard>>,
    store: State<'_, Arc<preferences::Store>>,
    options: diagnostics::Options,
) -> Result<DiagnosticsFrame, String> {
    let report = Arc::new(
        tauri::async_runtime::spawn_blocking(move || diagnostics::scan(options))
            .await
            .map_err(|error| error.to_string())??,
    );
    *lock_or_recover(&dashboard.diagnostics_report) = Some(report.clone());
    Ok(DiagnosticsFrame {
        report,
        dismissed: store.prune_expired_diagx(),
    })
}

#[tauri::command]
async fn diagnostics_event(key: event_log::Key) -> Result<Option<event_log::Record>, String> {
    if !diagnostics::valid_key(&key) {
        return Err("This Windows event reference is invalid.".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        event_log::by_key(&key)
            .map_err(|error| std::io::Error::from_raw_os_error(error as i32).to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn diagnostics_mark(
    store: State<'_, Arc<preferences::Store>>,
    key: event_log::Key,
    solved: bool,
) -> Result<Vec<event_log::Key>, String> {
    if !diagnostics::valid_key(&key) {
        return Err("This Windows event reference is invalid.".into());
    }
    let store = store.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut changes = preferences::Changes::default();
        changes.diagnostic_mark = Some((key, solved));
        store
            .update(changes, |_| ())
            .map(|state| state.diagx_dismissed)
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn diagnostics_mark_batch(
    store: State<'_, Arc<preferences::Store>>,
    keys: Vec<event_log::Key>,
    solved: bool,
) -> Result<Vec<event_log::Key>, String> {
    let valid: Vec<event_log::Key> = keys
        .into_iter()
        .filter(diagnostics::valid_key)
        .take(512)
        .collect();
    if valid.is_empty() {
        return Ok(store.state().settings.diagx_dismissed);
    }
    let store = store.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut changes = preferences::Changes::default();
        changes.diagnostic_marks_batch = Some((valid, solved));
        store
            .update(changes, |_| ())
            .map(|state| state.diagx_dismissed)
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn diagnostics_restore_all(
    store: State<'_, Arc<preferences::Store>>,
) -> Result<Vec<event_log::Key>, String> {
    let store = store.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut changes = preferences::Changes::default();
        changes.diagnostic_restore_all = true;
        store
            .update(changes, |_| ())
            .map(|state| state.diagx_dismissed)
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
fn diagnostics_clear(dashboard: State<'_, Arc<Dashboard>>) {
    if lock_or_recover(&dashboard.diagnostics_report)
        .take()
        .is_some()
    {
        native::trim_working_set();
    }
}

#[tauri::command]
fn diagnostics_code(input: String) -> Result<diagnostics::Code, String> {
    diagnostics::translate(&input)
}

#[tauri::command]
async fn diagnostics_open_dump(
    dashboard: State<'_, Arc<Dashboard>>,
    path: std::path::PathBuf,
) -> Result<(), String> {
    if dashboard.smoke_test {
        return Err("Dump explorer actions are disabled during smoke tests.".into());
    }
    tauri::async_runtime::spawn_blocking(move || diagnostics::open_dump(&path))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn diagnostics_launch_tool(
    dashboard: State<'_, Arc<Dashboard>>,
    kind: String,
) -> Result<(), String> {
    if dashboard.smoke_test {
        return Err("External tools are disabled during smoke tests.".into());
    }
    tauri::async_runtime::spawn_blocking(move || diagnostics::launch_tool(&kind))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn diagnostics_export(
    window: tauri::WebviewWindow,
    dashboard: State<'_, Arc<Dashboard>>,
    store: State<'_, Arc<preferences::Store>>,
    redacted: Option<bool>,
) -> Result<Option<String>, String> {
    if dashboard.smoke_test {
        return Err("File exports are disabled during smoke tests.".into());
    }
    let report = lock_or_recover(&dashboard.diagnostics_report)
        .clone()
        .ok_or("Run a diagnostics scan first.")?;
    let settings = store.state().settings;
    let initial_path =
        report_initial_path(&settings, "ultimadiagx", "corewatch-ultimadiagx-report.md");
    let owner = window.hwnd().map_err(|error| error.to_string())?.0 as isize;
    let redact = redacted.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        let Some(path) = app_settings::pick(owner, initial_path, app_settings::Picker::ReportSave)?
        else {
            return Ok(None);
        };
        let mut md = diagnostics::markdown(&report, &settings.diagx_dismissed);
        if redact {
            md = diagnostics::redact_markdown(&md);
        }
        app_settings::write_export(&path, md.as_bytes())?;
        Ok(Some(path.to_string_lossy().into_owned()))
    })
    .await
    .map_err(|error| error.to_string())?
}

fn report_initial_path(
    settings: &preferences::Settings,
    kind: &str,
    fallback_name: &str,
) -> std::path::PathBuf {
    let raw = settings
        .report_names
        .get(kind)
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback_name);
    let safe_name = std::path::Path::new(raw)
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.is_empty())
        .unwrap_or(fallback_name);
    let final_name = if safe_name.ends_with(".md") {
        safe_name.to_string()
    } else {
        format!("{safe_name}.md")
    };
    let root: std::path::PathBuf = settings.directories.exports_root.clone().into();
    root.join(final_name)
}

#[tauri::command]
async fn export_named_report(
    window: tauri::WebviewWindow,
    dashboard: State<'_, Arc<Dashboard>>,
    store: State<'_, Arc<preferences::Store>>,
    kind: String,
    redacted: Option<bool>,
) -> Result<Option<String>, String> {
    if dashboard.smoke_test {
        return Err("File exports are disabled during smoke tests.".into());
    }
    let settings = store.state().settings;
    let (default_name, report_kind) = match kind.as_str() {
        "ultimadiagx" => ("corewatch-ultimadiagx-report.md", "ultimadiagx"),
        "snapshots" => ("corewatch-snapshots-report.md", "snapshots"),
        "battery" => ("corewatch-battery-report.md", "battery"),
        "security_audit" => ("corewatch-security-audit.md", "security_audit"),
        "diagnostic_brief" => ("corewatch-diagnostic-brief.md", "diagnostic_brief"),
        other => return Err(format!("Unknown report type: {other}")),
    };
    let initial_path = report_initial_path(&settings, report_kind, default_name);
    let cached_diagx = lock_or_recover(&dashboard.diagnostics_report).clone();
    let owner = window.hwnd().map_err(|error| error.to_string())?.0 as isize;
    let redact = redacted.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        let mut md = match report_kind {
            "ultimadiagx" => {
                let report = match cached_diagx {
                    Some(r) => r,
                    None => diagnostics::scan(diagnostics::Options {
                        hours: 24,
                        warnings: true,
                    })?
                    .into(),
                };
                diagnostics::markdown(&report, &settings.diagx_dismissed)
            }
            "battery" => {
                let body = battery::execute(
                    battery::BatteryAction::NativeBatteryReport,
                    &settings.directories.exports_root,
                )?;
                format!("# CoreWatch Battery & Power Report\n\n```\n{body}\n```\n")
            }
            "security_audit" => {
                let posture = security_repair::audit();
                let mut out = String::from("# CoreWatch Security & Defender Audit\n\n");
                out.push_str(&format!("- **Elevated Admin**: {}\n", posture.is_admin));
                out.push_str(&format!(
                    "- **Anti-Cheat Ready**: {}\n\n## Checks\n",
                    posture.anti_cheat_ready
                ));
                for c in &posture.checks {
                    out.push_str(&format!(
                        "- **{}** [{}]: {} — {}\n",
                        c.label, c.status, c.value, c.detail
                    ));
                }
                out.push_str("\n## Anti-Cheat Readiness\n");
                for c in &posture.anti_cheat_checks {
                    out.push_str(&format!(
                        "- **{}** [{}]: {} — {}\n",
                        c.label, c.status, c.value, c.detail
                    ));
                }
                out
            }
            "snapshots" | "diagnostic_brief" => {
                let report = match cached_diagx {
                    Some(r) => r,
                    None => diagnostics::scan(diagnostics::Options {
                        hours: 24,
                        warnings: true,
                    })?
                    .into(),
                };
                let posture = security_repair::audit();
                let mut out = String::from("# CoreWatch Quick Diagnostic Brief\n\n");
                out.push_str(&format!("- **Elevated Admin**: {}\n", posture.is_admin));
                out.push_str(&format!(
                    "- **Anti-Cheat Ready**: {}\n\n",
                    posture.anti_cheat_ready
                ));
                out.push_str(&diagnostics::markdown(&report, &settings.diagx_dismissed));
                out
            }
            _ => unreachable!(),
        };
        if redact {
            md = diagnostics::redact_markdown(&md);
        }
        let Some(path) = app_settings::pick(owner, initial_path, app_settings::Picker::ReportSave)?
        else {
            return Ok(None);
        };
        app_settings::write_export(&path, md.as_bytes())?;
        Ok(Some(path.to_string_lossy().into_owned()))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum TelemetryMode {
    #[default]
    Live,
    Paused,
    Off,
}

#[derive(Default, Clone, Copy)]
struct Schedule {
    minimized: bool,
    mode: TelemetryMode,
    partitioner_paused: bool,
    requested: u64,
    polling_profile: PollingProfile,
}

impl Schedule {
    fn effectively_paused(self) -> bool {
        self.partitioner_paused || self.mode != TelemetryMode::Live
    }

    fn sensors_should_pause(self, background_watchdog: bool) -> bool {
        self.mode == TelemetryMode::Off
            || self.partitioner_paused
            || (self.minimized && !background_watchdog)
    }
}

impl Dashboard {
    fn wake(&self) {
        lock_or_recover(&self.schedule.0).requested += 1;
        self.schedule.1.notify_all();
    }

    fn begin_shutdown(&self) {
        self.shutting_down.store(true, Ordering::Release);
        let mut state = lock_or_recover(&self.schedule.0);
        state.mode = TelemetryMode::Live;
        state.partitioner_paused = false;
        state.minimized = false;
        state.requested += 1;
        self.schedule.1.notify_all();
    }

    fn is_shutting_down(&self) -> bool {
        self.shutting_down.load(Ordering::Acquire)
    }

    fn evict_caches_and_trim(&self) {
        self.disk_scan.clear();
        let _ = lock_or_recover(&self.diagnostics_report).take();
        app_icons::clear_cache();
        pnp_bus::clear_cache();
        native::trim_process_tree_working_sets();
    }

    fn minimize(&self, minimized: bool, background_watchdog: bool) {
        let mut state = lock_or_recover(&self.schedule.0);
        if state.minimized != minimized {
            state.minimized = minimized;
            // Keep sensor helper alive when minimized if Smart Alerts or RGB Thermal needs live temps!
            self.sensors
                .pause(state.sensors_should_pause(background_watchdog));
            state.requested += 1;
            self.schedule.1.notify_all();
            drop(state);
            if minimized {
                // Evict heavy on-demand caches and release unused host + WebView2 working-set pages.
                self.evict_caches_and_trim();
            }
        }
    }

    fn set_paused(&self, paused: bool, background_watchdog: bool) {
        let mut state = lock_or_recover(&self.schedule.0);
        if state.partitioner_paused != paused {
            state.partitioner_paused = paused;
            self.sensors
                .pause(state.sensors_should_pause(background_watchdog));
            if !paused && state.mode == TelemetryMode::Live {
                state.requested += 1;
            }
            self.schedule.1.notify_all();
        }
    }

    fn set_telemetry_mode(&self, mode: TelemetryMode, background_watchdog: bool) -> TelemetryMode {
        let mut state = lock_or_recover(&self.schedule.0);
        let changed = state.mode != mode;
        state.mode = mode;
        self.sensors
            .pause(state.sensors_should_pause(background_watchdog));
        if mode == TelemetryMode::Live && !state.partitioner_paused {
            state.requested += 1;
        }
        self.schedule.1.notify_all();
        drop(state);
        if changed && mode == TelemetryMode::Off && !self.smoke_test {
            self.evict_caches_and_trim();
        }
        mode
    }

    pub fn sync_watchdog(&self, background_watchdog: bool) {
        let state = lock_or_recover(&self.schedule.0);
        self.sensors
            .pause(state.sensors_should_pause(background_watchdog));
        self.schedule.1.notify_all();
    }

    fn is_paused(&self) -> bool {
        lock_or_recover(&self.schedule.0).effectively_paused()
    }

    fn observe_windows(
        &self,
        app: &tauri::AppHandle,
        background_watchdog: bool,
        exclude: Option<&str>,
    ) {
        let main_win = app.get_webview_window("main");
        let main_visible = main_win.as_ref().is_some_and(|window| {
            window.is_visible().unwrap_or(false) && !window.is_minimized().unwrap_or(true)
        });
        let visible = main_visible || popouts::visible(app, exclude) || hud_win32::is_visible();
        if visible {
            self.window_shown.store(true, Ordering::Release);
            if !self.smoke_test
                && main_visible
                && let Some(ref window) = main_win
            {
                webview_mem::resume(window);
            }
        }
        if self.window_shown.load(Ordering::Acquire) {
            self.minimize(!visible, background_watchdog);
            if !visible
                && !self.smoke_test
                && let Some(ref window) = main_win
                && !window.is_visible().unwrap_or(true)
            {
                webview_mem::suspend_if_hidden(window);
            }
        }
    }

    fn set_polling_profile(&self, profile: PollingProfile) {
        let mut settings = lock_or_recover(&self.schedule.0);
        if settings.polling_profile != profile {
            settings.polling_profile = profile;
            self.schedule.1.notify_all();
        }
    }

    fn wait(&self, next: Instant, handled: Schedule) -> Schedule {
        let (lock, wake) = &self.schedule;
        let mut state = lock_or_recover(lock);
        loop {
            if self.shutting_down.load(Ordering::Acquire) {
                return *state;
            }
            if state.minimized || state.effectively_paused() {
                state = wake.wait(state).unwrap_or_else(|e| e.into_inner());
            } else if state.requested != handled.requested
                || state.polling_profile != handled.polling_profile
                || next <= Instant::now()
            {
                return *state;
            } else {
                let duration = next.saturating_duration_since(Instant::now());
                (state, _) = wake
                    .wait_timeout(state, duration)
                    .unwrap_or_else(|e| e.into_inner());
            }
        }
    }

    /// Details worker wait: when minimized to tray (not paused), wakes every 5s if Smart Alerts
    /// or RGB Thermal needs background monitoring so tray mode never blinds alerts or thermal RGB.
    fn wait_details(
        &self,
        next: Instant,
        handled: Schedule,
        background_watchdog: bool,
    ) -> (Schedule, bool) {
        let (lock, wake) = &self.schedule;
        let mut state = lock_or_recover(lock);
        loop {
            if self.shutting_down.load(Ordering::Acquire) {
                return (*state, false);
            }
            if state.effectively_paused() {
                state = wake.wait(state).unwrap_or_else(|e| e.into_inner());
            } else if state.minimized {
                if !background_watchdog {
                    state = wake.wait(state).unwrap_or_else(|e| e.into_inner());
                } else {
                    let (next_state, timed_out) = wake
                        .wait_timeout(state, Duration::from_secs(5))
                        .unwrap_or_else(|e| e.into_inner());
                    state = next_state;
                    if state.minimized && !state.effectively_paused() && timed_out.timed_out() {
                        return (*state, true);
                    }
                }
            } else if state.requested != handled.requested
                || state.polling_profile != handled.polling_profile
                || next <= Instant::now()
            {
                return (*state, false);
            } else {
                let duration = next.saturating_duration_since(Instant::now());
                (state, _) = wake
                    .wait_timeout(state, duration)
                    .unwrap_or_else(|e| e.into_inner());
            }
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    live: Option<Arc<fast::FastSample>>,
    details: Option<Arc<details::Details>>,
    revision: u64,
    poll_interval_ms: u64,
    telemetry_paused: bool,
    telemetry_mode: TelemetryMode,
    partitioner_paused: bool,
    unread_alerts: usize,
    smoke_test: bool,
    benchmark_idle: bool,
}

#[tauri::command]
fn snapshot(
    state: State<'_, Arc<Dashboard>>,
    alerts: State<'_, Arc<smart_alerts::AlertsEngine>>,
    after: u64,
) -> Snapshot {
    let live = lock_or_recover(&state.fast).clone();
    let details = lock_or_recover(&state.details);
    let revision = details.as_ref().map_or(0, |entry| entry.0);
    let schedule = *lock_or_recover(&state.schedule.0);
    Snapshot {
        live,
        details: details
            .as_ref()
            .filter(|entry| entry.0 != after)
            .map(|entry| entry.1.clone()),
        revision,
        poll_interval_ms: schedule.polling_profile.fast_interval().as_millis() as u64,
        telemetry_paused: schedule.effectively_paused(),
        telemetry_mode: schedule.mode,
        partitioner_paused: schedule.partitioner_paused,
        unread_alerts: alerts.unread_count(),
        smoke_test: state.smoke_test,
        benchmark_idle: state.benchmark_idle,
    }
}

#[tauri::command]
fn set_telemetry_paused(
    state: State<'_, Arc<Dashboard>>,
    alerts: State<'_, Arc<smart_alerts::AlertsEngine>>,
    rgb: State<'_, Arc<rgb_studio::RgbEngine>>,
    paused: bool,
) -> bool {
    let bg_active =
        !state.smoke_test && (alerts.has_enabled_rules() || rgb.needs_thermal_telemetry());
    state.set_paused(paused, bg_active);
    state.is_paused()
}

#[tauri::command]
fn set_telemetry_mode(
    state: State<'_, Arc<Dashboard>>,
    alerts: State<'_, Arc<smart_alerts::AlertsEngine>>,
    rgb: State<'_, Arc<rgb_studio::RgbEngine>>,
    mode: TelemetryMode,
) -> TelemetryMode {
    let bg_active =
        !state.smoke_test && (alerts.has_enabled_rules() || rgb.needs_thermal_telemetry());
    state.set_telemetry_mode(mode, bg_active)
}

#[tauri::command]
async fn set_window_lock_mode(
    window: tauri::WebviewWindow,
    state: State<'_, Arc<Dashboard>>,
    store: State<'_, Arc<preferences::Store>>,
    mode: preferences::WindowLockMode,
) -> Result<preferences::WindowLockMode, String> {
    *lock_or_recover(&state.window_lock_mode) = mode;
    if matches!(
        mode,
        preferences::WindowLockMode::Position | preferences::WindowLockMode::All
    ) {
        if let Ok(pos) = window.outer_position() {
            *lock_or_recover(&state.locked_position) = Some(pos);
        }
    } else {
        *lock_or_recover(&state.locked_position) = None;
    }
    let resizable = !matches!(mode, preferences::WindowLockMode::All);
    let _ = window.set_resizable(resizable);
    let store = store.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut changes = preferences::Changes::default();
        changes.window_lock_mode = Some(mode);
        store.update(changes, |_| ()).map_err(|e| e.to_string())?;
        Ok(mode)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn refresh(state: State<'_, Arc<Dashboard>>) {
    state.wake();
}

#[tauri::command]
async fn slowdown_check(
    app: tauri::AppHandle,
    dashboard: State<'_, Arc<Dashboard>>,
    store: State<'_, Arc<preferences::Store>>,
    historian: State<'_, Arc<historian::HistorianEngine>>,
    baseline: Option<slowdown_check::SlowdownBaseline>,
) -> Result<slowdown_check::SlowdownReport, String> {
    let dash = dashboard.inner().clone();
    let hist = historian.inner().clone();
    let thermal = app
        .try_state::<Arc<thermal::ThermalEngine>>()
        .filter(|_| store.module_available("thermal") && dash.hardware_modules.usable("thermal"))
        .map(|s| s.inner().clone());
    tauri::async_runtime::spawn_blocking(move || {
        let fast = lock_or_recover(&dash.fast).clone();
        let details = lock_or_recover(&dash.details)
            .as_ref()
            .map(|(_, d)| d.clone());
        slowdown_check::run(slowdown_check::AnalysisInput {
            fast: fast.as_deref(),
            details: details.as_deref(),
            historian: &hist,
            thermal: thermal.as_deref(),
            baseline,
            smoke_test: dash.smoke_test,
        })
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn config_doctor_scan() -> Result<config_doctor::ConfigDoctorReport, String> {
    tauri::async_runtime::spawn_blocking(config_doctor::run_scan)
        .await
        .map_err(|e| e.to_string())
}

fn replace_case_insensitive(haystack: &str, needle: &str, replacement: &str) -> String {
    if needle.is_empty() {
        return haystack.to_owned();
    }
    let hay_lower = haystack.to_ascii_lowercase();
    let needle_lower = needle.to_ascii_lowercase();
    let mut out = String::with_capacity(haystack.len());
    let mut i = 0usize;
    while i < haystack.len() {
        if hay_lower[i..].starts_with(&needle_lower) {
            out.push_str(replacement);
            i += needle.len();
        } else {
            let ch = haystack[i..].chars().next().unwrap_or('\0');
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

pub(crate) fn redact_diagnostic_text(
    raw: &str,
    user_profile: Option<&str>,
    hostname: Option<&str>,
) -> String {
    let mut s = raw.to_owned();
    if let Some(prof) = user_profile.map(str::trim).filter(|p| !p.is_empty()) {
        s = replace_case_insensitive(&s, prof, r"C:\Users\<USER>");
    }
    // Redact any \Users\<name>\ or /Users/<name>/ segments
    for marker in [r"\Users\", "/Users/"] {
        let mut rebuilt = String::with_capacity(s.len());
        let lower = s.to_ascii_lowercase();
        let m_lower = marker.to_ascii_lowercase();
        let mut idx = 0usize;
        while idx < s.len() {
            if lower[idx..].starts_with(&m_lower) {
                rebuilt.push_str(&s[idx..idx + marker.len()]);
                let after = idx + marker.len();
                let end = s[after..]
                    .find(['\\', '/', ' ', '\r', '\n', '"', '\''])
                    .map(|off| after + off)
                    .unwrap_or(s.len());
                rebuilt.push_str("<USER>");
                idx = end;
            } else {
                let ch = s[idx..].chars().next().unwrap_or('\0');
                rebuilt.push(ch);
                idx += ch.len_utf8();
            }
        }
        s = rebuilt;
    }
    if let Some(host) = hostname.map(str::trim).filter(|h| h.len() >= 2) {
        s = replace_case_insensitive(&s, host, "<HOST>");
    }
    // Redact non-loopback IPv4 addresses while preserving 127.0.0.1 and 0.0.0.0
    let bytes = s.as_bytes();
    let mut masked = String::with_capacity(s.len());
    let mut pos = 0usize;
    while pos < bytes.len() {
        if bytes[pos].is_ascii_digit()
            && (pos == 0 || (!bytes[pos - 1].is_ascii_alphanumeric() && bytes[pos - 1] != b'.'))
        {
            let mut end = pos;
            while end < bytes.len() && (bytes[end].is_ascii_digit() || bytes[end] == b'.') {
                end += 1;
            }
            let cand = &s[pos..end];
            let next_ok = end == bytes.len() || !bytes[end].is_ascii_alphanumeric();
            let parts: Vec<&str> = cand.split('.').collect();
            if next_ok
                && parts.len() == 4
                && parts
                    .iter()
                    .all(|p| !p.is_empty() && p.parse::<u8>().is_ok())
                && cand != "127.0.0.1"
                && cand != "0.0.0.0"
            {
                masked.push_str("<IP>");
                pos = end;
                continue;
            }
        }
        let ch = s[pos..].chars().next().unwrap_or('\0');
        masked.push(ch);
        pos += ch.len_utf8();
    }
    masked
}

#[tauri::command]
async fn build_diagnostic_summary(
    app: tauri::AppHandle,
    dashboard: State<'_, Arc<Dashboard>>,
    store: State<'_, Arc<preferences::Store>>,
) -> Result<String, String> {
    let dash = dashboard.inner().clone();
    let pref_snap = store.state();
    let thermal = app
        .try_state::<Arc<thermal::ThermalEngine>>()
        .filter(|_| store.module_available("thermal") && dash.hardware_modules.usable("thermal"))
        .map(|s| s.inner().clone());
    let rgb = app
        .try_state::<Arc<rgb_studio::RgbEngine>>()
        .filter(|_| {
            store.module_available("rgbstudio") && dash.hardware_modules.usable("rgbstudio")
        })
        .map(|s| s.inner().clone());
    let alerts = app
        .try_state::<Arc<smart_alerts::AlertsEngine>>()
        .map(|s| s.inner().clone());

    tauri::async_runtime::spawn_blocking(move || {
        let version = env!("CARGO_PKG_VERSION");
        let priv_mode = if native::elevated() {
            "Administrator"
        } else {
            "Standard User"
        };
        let enabled_modules = preferences::INSTALLED_MODULES
            .iter()
            .filter(|id| {
                !pref_snap
                    .settings
                    .modules
                    .disabled
                    .iter()
                    .any(|d| d == **id)
                    && pref_snap.settings.modules.available(id)
            })
            .count();
        let polling = format!("{:?}", pref_snap.settings.telemetry.polling_profile);
        let nvml_ok = sensors::nvml_available();
        let helper_ok = sensors::helper_executable().is_some();
        let pawnio = hw_sensors::pawnio_dll_installed();

        let thermal_line = if let Some(th) = thermal {
            let snap = th.snapshot();
            let ctrl = snap.fans.iter().filter(|f| f.controllable).count();
            let degraded = snap
                .fans
                .iter()
                .filter(|f| f.state_badge == "Cooling Fallback: Auto")
                .count();
            format!(
                "preset='{}' · {}/{} controllable fans · fallback={} · findings={} · pawnIO={} · helper_active={}{}",
                snap.active_preset,
                ctrl,
                snap.fans.len(),
                degraded,
                snap.findings.len(),
                snap.pawn_io,
                snap.helper_active,
                snap.wake_status
                    .as_deref()
                    .map(|w| format!(" · wake='{w}'"))
                    .unwrap_or_default()
            )
        } else {
            "disabled/unavailable".into()
        };

        let rgb_line = if let Some(r) = rgb {
            let snap = r.snapshot();
            let err_cnt = snap
                .devices
                .iter()
                .filter(|d| !d.state_badge.is_empty() && d.state_badge != "Ready")
                .count();
            format!(
                "{} device(s) (HID {}, NVAPI {}, SMBus {}, Win11 {}, OpenRGB={}) · flagged={}{}",
                snap.devices.len(),
                snap.direct_hid_count,
                snap.direct_nvapi_count,
                snap.direct_smbus_count,
                snap.win11_lamp_count,
                snap.openrgb_connected,
                err_cnt,
                snap.wake_status
                    .as_deref()
                    .map(|w| format!(" · wake='{w}'"))
                    .unwrap_or_default()
            )
        } else {
            "disabled/unavailable".into()
        };

        let alert_line = alerts
            .map(|a| {
                format!(
                    "{} unread · rules_enabled={}",
                    a.unread_count(),
                    a.has_enabled_rules()
                )
            })
            .unwrap_or_else(|| "unavailable".into());

        let raw = format!(
            "# RustCoreWatch Diagnostic Summary (Redacted)\n\
             - App: RustCoreWatch v{version}\n\
             - Privilege: {priv_mode} · Modules Enabled: {enabled_modules} · Polling: {polling}\n\
             - Backends: NVML={nvml_ok} · PawnIO={pawnio} · SensorHelper={helper_ok}\n\
             - Thermal Lab: {thermal_line}\n\
             - RGB Studio: {rgb_line}\n\
             - Smart Alerts: {alert_line}\n"
        );
        let user_profile = std::env::var("USERPROFILE").ok();
        let hostname = std::env::var("COMPUTERNAME").ok();
        redact_diagnostic_text(&raw, user_profile.as_deref(), hostname.as_deref())
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_local_fonts() -> Vec<String> {
    native::installed_font_families()
}

#[tauri::command]
fn dashboard_preferences(
    window: tauri::Window,
    dashboard: State<'_, Arc<Dashboard>>,
    store: State<'_, Arc<preferences::Store>>,
    alerts: State<'_, Arc<smart_alerts::AlertsEngine>>,
    rgb: State<'_, Arc<rgb_studio::RgbEngine>>,
) -> preferences::State {
    if window.label() == "main" {
        let bg_active =
            !dashboard.smoke_test && (alerts.has_enabled_rules() || rgb.needs_thermal_telemetry());
        dashboard.observe_windows(window.app_handle(), bg_active, None);
    }
    store.state()
}

#[tauri::command]
async fn save_dashboard_preferences(
    window: tauri::WebviewWindow,
    dashboard: State<'_, Arc<Dashboard>>,
    store: State<'_, Arc<preferences::Store>>,
    changes: preferences::Changes,
) -> Result<preferences::Settings, String> {
    let store = store.inner().clone();
    let dashboard = dashboard.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let previous = store.state().settings;
        let next_startup = changes
            .start_with_windows
            .or_else(|| changes.general.as_ref().map(|g| g.start_with_windows))
            .unwrap_or(previous.general.start_with_windows);
        let next_run_as_admin = changes
            .run_as_admin
            .or_else(|| changes.general.as_ref().map(|g| g.run_as_admin))
            .unwrap_or(previous.general.run_as_admin);
        let startup_touched = changes.start_with_windows.is_some()
            || changes
                .general
                .as_ref()
                .is_some_and(|g| g.start_with_windows != previous.general.start_with_windows)
            || (next_startup && next_run_as_admin != previous.general.run_as_admin);
        if startup_touched && !dashboard.smoke_test {
            app_settings::set_startup_for_current(next_startup, next_run_as_admin)?;
        }
        if let Some(opacity) = changes.opacity {
            app_settings::set_opacity(&window, opacity)?;
        }
        let result = store
            .update(changes, |profile| dashboard.set_polling_profile(profile))
            .map_err(|error| error.to_string());
        if result.is_err() {
            if startup_touched && !dashboard.smoke_test {
                let _ = app_settings::set_startup_for_current(
                    previous.general.start_with_windows,
                    previous.general.run_as_admin,
                );
            }
            app_settings::set_opacity(&window, previous.opacity)?;
        }
        if let Ok(next) = &result {
            let app = window.app_handle();
            if next.modules != previous.modules {
                dashboard.hardware_modules.stop_removed(app, &next.modules);
                dashboard.wake();
                for (label, popout) in app.webview_windows() {
                    if popouts::tab_access_removed(&label, &next.modules) {
                        let _ = popout.close();
                    }
                }
            }
            if next.privacy != previous.privacy {
                app.state::<Arc<historian::HistorianEngine>>()
                    .configure(next.privacy);
            }
            if next.theme.accent_light != previous.theme.accent_light
                || next.telemetry.temperature_unit != previous.telemetry.temperature_unit
            {
                hud_win32::sync_theme_and_unit(
                    &next.theme.accent_light,
                    next.telemetry.temperature_unit,
                );
            }
            popouts::presentation_changed(app);
        }
        result
    })
    .await
    .map_err(|error| error.to_string())?
}

#[derive(serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum SettingsAction {
    Startup,
    Catalog,
    Browse { location: app_settings::Location },
    Open { location: app_settings::Location },
    Detect { editor: app_settings::Editor },
    OpenData,
    CheckUpdates,
    InstallUpdate,
    OpenReleases,
    OpenProject,
    OpenKofi,
    ThemeImport,
    ThemeExport { theme: Box<preferences::Theme> },
    Wallpaper,
    DiskFolder,
}

#[tauri::command]
async fn settings_action(
    window: tauri::WebviewWindow,
    store: State<'_, Arc<preferences::Store>>,
    dashboard: State<'_, Arc<Dashboard>>,
    action: SettingsAction,
) -> Result<serde_json::Value, String> {
    use app_settings::Picker;
    let store = store.inner().clone();
    let smoke = dashboard.smoke_test;
    let low_memory_active = dashboard.low_memory_active;
    let owner = window.hwnd().map_err(|error| error.to_string())?.0 as isize;
    tauri::async_runtime::spawn_blocking(move || {
        let dirs = store.state().settings.directories;
        let json = |result: serde_json::Error| result.to_string();
        if smoke && !matches!(action, SettingsAction::Startup | SettingsAction::Catalog | SettingsAction::Detect { .. }) {
            return Err("External settings actions are disabled during smoke tests.".into());
        }
        match action {
            SettingsAction::Catalog => {
                let catalog: serde_json::Value = serde_json::from_str(include_str!("../docs/modules-catalog.json")).map_err(json)?;
                let smoke_disk_root = smoke.then(resolve_smoke_disk_root);
                let installed_modules = if smoke {
                    preferences::INSTALLED_MODULES
                        .iter()
                        .map(|&id| id.to_owned())
                        .collect::<Vec<_>>()
                } else {
                    read_installed_modules_manifest().unwrap_or_else(|| {
                        preferences::INSTALLED_MODULES
                            .iter()
                            .map(|&id| id.to_owned())
                            .collect()
                    })
                };
                let has_legacy = !smoke && store.legacy_changes().is_ok();
                Ok(serde_json::json!({
                    "modules": catalog["modules"],
                    "installedModules": installed_modules,
                    "version": env!("CARGO_PKG_VERSION"),
                    "elevated": native::elevated(),
                    "hasLegacySettings": has_legacy,
                    "lowMemoryActive": low_memory_active,
                    "smoke": smoke,
                    "smokeDiskRoot": smoke_disk_root
                }))
            }
            SettingsAction::Startup if smoke => Ok(serde_json::json!({ "enabled": store.state().settings.general.start_with_windows, "detail": "Smoke test" })),
            SettingsAction::Startup => serde_json::to_value(app_settings::startup()?).map_err(json),
            SettingsAction::Browse { location } => {
                let picker = if location.is_editor() { Picker::Editor } else { Picker::Directory };
                serde_json::to_value(app_settings::pick(owner, location.path(&dirs).to_path_buf(), picker)?).map_err(json)
            }
            SettingsAction::Open { location } => { app_settings::open_location(location, &dirs)?; Ok(serde_json::Value::Null) }
            SettingsAction::Detect { editor } => serde_json::to_value(app_settings::detect_editor(editor)).map_err(json),
            SettingsAction::OpenData => {
                let path = store.directory().ok_or("The CoreWatch data folder is unavailable.")?;
                std::fs::create_dir_all(path).map_err(|error| error.to_string())?;
                dashboard_actions::open_directory(path)?;
                Ok(serde_json::Value::Null)
            }
            SettingsAction::CheckUpdates => serde_json::to_value(app_settings::release_status()?).map_err(json),
            SettingsAction::InstallUpdate => {
                let msg = app_settings::download_and_install_update()?;
                Ok(serde_json::json!({ "ok": true, "message": msg }))
            }
            SettingsAction::OpenReleases => { app_settings::open_releases()?; Ok(serde_json::Value::Null) }
            SettingsAction::OpenProject => {
                dashboard_actions::shell_open("https://github.com/jonathan820612/RustCoreWatch-Host-Engine", None, false)?;
                Ok(serde_json::Value::Null)
            }
            SettingsAction::OpenKofi => {
                dashboard_actions::shell_open("https://ko-fi.com/rustcorewatch", None, false)?;
                Ok(serde_json::Value::Null)
            }
            SettingsAction::ThemeImport => {
                let Some(path) = app_settings::pick(owner, dirs.exports_root.into(), Picker::ThemeOpen)? else { return Ok(serde_json::Value::Null); };
                let bytes = app_settings::read_file(&path, 1024 * 1024)?;
                let payload: serde_json::Value = serde_json::from_slice(&bytes).map_err(json)?;
                let theme = payload.get("theme").unwrap_or(&payload);
                if !theme.is_object() || !["presetId", "bgApp", "bgSurface"].iter().any(|key| theme.get(key).is_some()) {
                    return Err("The selected JSON does not contain a CoreWatch theme.".into());
                }
                let mut theme: preferences::Theme = serde_json::from_value(theme.clone()).map_err(json)?;
                theme.normalize();
                serde_json::to_value(theme).map_err(json)
            }
            SettingsAction::ThemeExport { mut theme } => {
                let Some(path) = app_settings::pick(owner, dirs.exports_root.into(), Picker::ThemeSave)? else { return Ok(serde_json::Value::Null); };
                theme.normalize();
                app_settings::export_theme(&path, &theme)?;
                Ok(serde_json::json!(true))
            }
            SettingsAction::Wallpaper => {
                let Some(path) = app_settings::pick(owner, dirs.projects_root.into(), Picker::Image)? else { return Ok(serde_json::Value::Null); };
                let bytes = app_settings::read_file(&path, preferences::MAX_IMAGE_BYTES)?;
                serde_json::to_value(store.set_wallpaper(bytes).map_err(|error| error.to_string())?).map_err(json)
            }
            SettingsAction::DiskFolder => serde_json::to_value(app_settings::pick(owner, dirs.projects_root.into(), Picker::Directory)?).map_err(json),
        }
    }).await.map_err(|error| error.to_string())?
}

fn current_volumes(dashboard: &Dashboard) -> Vec<storage::Volume> {
    if let Some((_, details)) = lock_or_recover(&dashboard.details).as_ref()
        && !details.volumes.is_empty()
    {
        return details.volumes.clone();
    }
    storage::volumes()
}

#[tauri::command]
async fn disk_map_drives(
    dashboard: State<'_, Arc<Dashboard>>,
) -> Result<Vec<storage::Volume>, String> {
    let dash = dashboard.inner().clone();
    tauri::async_runtime::spawn_blocking(move || current_volumes(&dash))
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn disk_map_recycle_batch(
    dashboard: State<'_, Arc<Dashboard>>,
    paths: Vec<std::path::PathBuf>,
    current_view: Option<std::path::PathBuf>,
) -> Result<disk_map::BatchRecycleResult, String> {
    if dashboard.smoke_test {
        return Err("Recycle actions are disabled during smoke tests.".into());
    }
    let disk = dashboard.disk_scan.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        disk.recycle_batch(&paths, current_view.as_deref())
    })
    .await
    .map_err(|error| error.to_string())??;
    dashboard.wake();
    Ok(res)
}

#[tauri::command]
async fn disk_map_known_folders() -> Result<Vec<disk_map::KnownFolderInfo>, String> {
    tauri::async_runtime::spawn_blocking(disk_map::inspect_known_folders)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn disk_map_find(
    dashboard: State<'_, Arc<Dashboard>>,
    query: String,
    limit: Option<usize>,
) -> Result<Vec<disk_map::FileMatch>, String> {
    let disk = dashboard.disk_scan.clone();
    let lim = limit.unwrap_or(100);
    tauri::async_runtime::spawn_blocking(move || disk.find(&query, lim))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn writewatch_sample(
    dashboard: State<'_, Arc<Dashboard>>,
) -> Result<write_watch::WriteWatchSnapshot, String> {
    let dash = dashboard.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let drives = current_volumes(&dash);
        dash.write_watch.sample(drives)
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn writewatch_reset(
    dashboard: State<'_, Arc<Dashboard>>,
) -> Result<write_watch::WriteWatchSnapshot, String> {
    let dash = dashboard.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        dash.write_watch.reset_session();
        let drives = current_volumes(&dash);
        dash.write_watch.sample(drives)
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn writewatch_watch_start(
    dashboard: State<'_, Arc<Dashboard>>,
    scope: String,
    custom_path: Option<String>,
) -> Result<(), String> {
    let dash = dashboard.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        dash.write_watch
            .start_watcher(&scope, custom_path.as_deref())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn writewatch_watch_stop(dashboard: State<'_, Arc<Dashboard>>) {
    dashboard.write_watch.stop_watcher();
}

#[tauri::command]
async fn writewatch_action(
    dashboard: State<'_, Arc<Dashboard>>,
    action: write_watch::WriteWatchAction,
) -> Result<String, String> {
    let dash = dashboard.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let drives = current_volumes(&dash);
        dash.write_watch.run_action(action, drives, dash.smoke_test)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn disk_map_scan(
    dashboard: State<'_, Arc<Dashboard>>,
    path: std::path::PathBuf,
) -> Result<disk_map::Scan, String> {
    let job = dashboard.disk_scan.begin()?;
    tauri::async_runtime::spawn_blocking(move || job.scan(path))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
fn disk_map_cancel(dashboard: State<'_, Arc<Dashboard>>) {
    dashboard.disk_scan.cancel();
}

#[tauri::command]
fn disk_map_clear(dashboard: State<'_, Arc<Dashboard>>) {
    dashboard.disk_scan.clear();
}

#[tauri::command]
async fn disk_map_open(
    dashboard: State<'_, Arc<Dashboard>>,
    path: std::path::PathBuf,
) -> Result<(), String> {
    if dashboard.smoke_test {
        return Err("Explorer actions are disabled during smoke tests.".into());
    }
    tauri::async_runtime::spawn_blocking(move || disk_map::open_path(&path))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn disk_map_node(
    dashboard: State<'_, Arc<Dashboard>>,
    path: std::path::PathBuf,
) -> Result<Option<disk_map::Scan>, String> {
    let disk_scan = dashboard.disk_scan.clone();
    tauri::async_runtime::spawn_blocking(move || disk_scan.node_view(&path))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn disk_map_recycle(
    dashboard: State<'_, Arc<Dashboard>>,
    path: std::path::PathBuf,
    current_view: Option<std::path::PathBuf>,
) -> Result<Option<disk_map::Scan>, String> {
    if dashboard.smoke_test {
        return Err("Recycle actions are disabled during smoke tests.".into());
    }
    let disk = dashboard.disk_scan.clone();
    let res =
        tauri::async_runtime::spawn_blocking(move || disk.recycle(&path, current_view.as_deref()))
            .await
            .map_err(|error| error.to_string())??;
    dashboard.wake();
    Ok(res)
}

#[tauri::command]
async fn tasks_snapshot(
    dashboard: State<'_, Arc<Dashboard>>,
    store: State<'_, Arc<preferences::Store>>,
) -> Result<tasks::Snapshot, String> {
    let gpu_pct = dashboard
        .sensors
        .latest()
        .and_then(|r| r.gpu_load)
        .map(|v| (v as f32).clamp(0.0, 100.0));
    let dir = store.directory().map(std::path::Path::to_path_buf);
    tauri::async_runtime::spawn_blocking(move || tasks::snapshot(gpu_pct, dir.as_deref()))
        .await
        .map_err(|error| error.to_string())
}

#[derive(serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum TasksAction {
    Terminate {
        pid: u32,
        token: String,
    },
    SetPriority {
        pid: u32,
        token: String,
        level: String,
    },
    SetAffinity {
        pid: u32,
        token: String,
        preset: String,
    },
    SetRule {
        name: String,
        #[serde(default)]
        priority: Option<String>,
        #[serde(default)]
        affinity: Option<String>,
    },
    Folder {
        pid: u32,
    },
    Service {
        name: String,
        action: tasks::ServiceAction,
    },
}

#[tauri::command]
async fn power_tools_action(
    dashboard: State<'_, Arc<Dashboard>>,
    store: State<'_, Arc<preferences::Store>>,
    action: power_tools::PowerToolsAction,
) -> Result<serde_json::Value, String> {
    if dashboard.smoke_test {
        return Err("Power-User Utility actions are disabled during smoke tests.".into());
    }
    let dir = store.directory().map(std::path::Path::to_path_buf);
    tauri::async_runtime::spawn_blocking(move || power_tools::execute(action, dir.as_deref()))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn tasks_action(
    dashboard: State<'_, Arc<Dashboard>>,
    store: State<'_, Arc<preferences::Store>>,
    action: TasksAction,
) -> Result<(), String> {
    if dashboard.smoke_test {
        return Err("Task actions are disabled during smoke tests.".into());
    }
    let dir = store.directory().map(std::path::Path::to_path_buf);
    tauri::async_runtime::spawn_blocking(move || match action {
        TasksAction::Terminate { pid, token } => tasks::terminate(pid, &token),
        TasksAction::SetPriority { pid, token, level } => tasks::set_priority(pid, &token, &level),
        TasksAction::SetAffinity { pid, token, preset } => {
            tasks::set_affinity(pid, &token, &preset)
        }
        TasksAction::SetRule {
            name,
            priority,
            affinity,
        } => tasks::save_rule(dir.as_deref(), &name, priority, affinity),
        TasksAction::Folder { pid } => tasks::process_folder(pid),
        TasksAction::Service { name, action } => tasks::control_service(&name, action),
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn import_dashboard_preferences(
    dashboard: State<'_, Arc<Dashboard>>,
    store: State<'_, Arc<preferences::Store>>,
) -> Result<preferences::Settings, String> {
    let store = store.inner().clone();
    let dashboard = dashboard.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        store
            .legacy_changes()
            .and_then(|changes| {
                store.update(changes, |profile| dashboard.set_polling_profile(profile))
            })
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn set_dashboard_wallpaper(
    store: State<'_, Arc<preferences::Store>>,
    request: tauri::ipc::Request<'_>,
) -> Result<u64, String> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("Choose a local image file.".into());
    };
    if bytes.len() > preferences::MAX_IMAGE_BYTES {
        return Err("Choose an image no larger than 12 MiB.".into());
    }
    let bytes = bytes.clone();
    let store = store.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        store.set_wallpaper(bytes).map_err(|e| e.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn remove_dashboard_wallpaper(
    store: State<'_, Arc<preferences::Store>>,
) -> Result<(), String> {
    let store = store.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        store.remove_wallpaper().map_err(|e| e.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn network_adapters() -> Result<Vec<network::ManagedAdapter>, String> {
    tauri::async_runtime::spawn_blocking(network::adapters)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn network_tables() -> Result<network::NetworkTables, String> {
    tauri::async_runtime::spawn_blocking(network::tables)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn run_network_diagnostic(
    request: network::Diagnostic,
) -> Result<network::DiagnosticResult, String> {
    tauri::async_runtime::spawn_blocking(move || network::diagnose(request))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn configure_network_adapter(
    state: State<'_, Arc<Dashboard>>,
    index: u32,
    alias: String,
    action: network::AdapterAction,
) -> Result<String, String> {
    let result =
        tauri::async_runtime::spawn_blocking(move || network::configure(index, &alias, action))
            .await
            .map_err(|e| e.to_string())?;
    state.wake();
    result
}

#[tauri::command]
async fn flush_dns_cache() -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(network::flush_dns)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn check_dns(flush: bool) -> Result<network::DnsCheck, String> {
    tauri::async_runtime::spawn_blocking(move || network::check_dns(flush))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn set_dashboard_dns(
    state: State<'_, Arc<Dashboard>>,
    index: u32,
    alias: String,
    servers: Vec<std::net::Ipv4Addr>,
) -> Result<String, String> {
    let result = tauri::async_runtime::spawn_blocking(move || {
        network::set_dashboard_dns(index, &alias, &servers)
    })
    .await
    .map_err(|e| e.to_string())?;
    state.wake();
    result
}

#[tauri::command]
async fn refresh_dashboard_arp(
    state: State<'_, Arc<Dashboard>>,
) -> Result<native::GatewayNeighbor, String> {
    let result = tauri::async_runtime::spawn_blocking(network::refresh_dashboard_arp)
        .await
        .map_err(|e| e.to_string())?;
    state.wake();
    result
}

#[tauri::command]
async fn cpu_sensor_status(
    state: State<'_, Arc<Dashboard>>,
) -> Result<sensors::SensorStatus, String> {
    let bridge = state.sensors.clone();
    tauri::async_runtime::spawn_blocking(move || sensors::status(Some(&bridge)))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn set_discovery_sharing(
    state: State<'_, Arc<Dashboard>>,
    group: devices::FirewallGroup,
    enabled: bool,
) -> Result<(), String> {
    let result =
        tauri::async_runtime::spawn_blocking(move || devices::set_firewall_group(group, enabled))
            .await
            .map_err(|e| e.to_string())?;
    state.wake();
    result
}

#[tauri::command]
async fn external_ipv4() -> Result<Option<std::net::Ipv4Addr>, String> {
    tauri::async_runtime::spawn_blocking(network_test::external_ipv4)
        .await
        .map_err(|e| e.to_string())?
}

#[derive(serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum DashboardChange {
    SystemToggle {
        setting: system_controls::Setting,
        enabled: bool,
    },
    NetworkProfile {
        index: u32,
        private: bool,
    },
    DisplayScale {
        id: String,
        percent: u32,
    },
    NightLight {
        enabled: bool,
    },
    NightWarmth {
        percent: u32,
    },
    Restart,
    SelectJava {
        home: std::path::PathBuf,
    },
    InstallJava {
        major: u8,
    },
    UpdatePowershell {
        version: String,
    },
}

#[tauri::command]
async fn apply_dashboard_change(
    state: State<'_, Arc<Dashboard>>,
    change: DashboardChange,
) -> Result<Option<String>, String> {
    if state.smoke_test {
        return Err("Dashboard smoke tests cannot apply system changes.".into());
    }
    let result = tauri::async_runtime::spawn_blocking(move || {
        match change {
            DashboardChange::SystemToggle { setting, enabled } => {
                system_controls::set(setting, enabled)
            }
            DashboardChange::NetworkProfile { index, private } => {
                system_controls::set_network_profile(index, private)
            }
            DashboardChange::DisplayScale { id, percent } => {
                native::set_display_scale(&id, percent)
            }
            DashboardChange::NightLight { enabled } => night_light::set_enabled(enabled),
            DashboardChange::NightWarmth { percent } => night_light::set_warmth(percent),
            DashboardChange::Restart => system_controls::restart(),
            DashboardChange::SelectJava { home } => dashboard_runtimes::select_java(home),
            DashboardChange::InstallJava { major } => dashboard_runtimes::install_java(major),
            DashboardChange::UpdatePowershell { version } => {
                return dashboard_runtimes::update_powershell(version).map(Some);
            }
        }
        .map(|()| None)
    })
    .await
    .map_err(|error| error.to_string())?;
    state.wake();
    result
}

#[tauri::command]
async fn display_scale_options(id: String) -> Result<native::DisplayScale, String> {
    tauri::async_runtime::spawn_blocking(move || native::display_scale_options(&id))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn java_runtimes() -> Result<Vec<dashboard_runtimes::JavaRuntime>, String> {
    tauri::async_runtime::spawn_blocking(dashboard_runtimes::java_runtimes)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn powershell_update() -> Result<dashboard_runtimes::PowerShellUpdate, String> {
    tauri::async_runtime::spawn_blocking(dashboard_runtimes::powershell_update)
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn identify_displays(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || dashboard_actions::identify(&app, &window))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn pagefile_config() -> Result<system_controls::PagefileConfig, String> {
    tauri::async_runtime::spawn_blocking(system_controls::read_pagefile_config)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn set_pagefile_config(
    state: tauri::State<'_, Arc<Dashboard>>,
    automatic: bool,
    drives: Vec<system_controls::PagefileDriveUpdate>,
) -> Result<String, String> {
    let message = tauri::async_runtime::spawn_blocking(move || {
        system_controls::set_pagefile_config(automatic, drives)
    })
    .await
    .map_err(|e| e.to_string())??;
    state.wake();
    Ok(message)
}

#[tauri::command]
async fn apply_display_layout(
    state: tauri::State<'_, Arc<Dashboard>>,
    placements: Vec<display_control::MonitorPlacement>,
) -> Result<String, String> {
    let message =
        tauri::async_runtime::spawn_blocking(move || display_control::apply_layout(placements))
            .await
            .map_err(|e| e.to_string())??;
    state.wake();
    Ok(message)
}

#[tauri::command]
async fn display_modes(id: String) -> Result<display_control::Choices, String> {
    tauri::async_runtime::spawn_blocking(move || display_control::options(&id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn preview_display(
    state: State<'_, Arc<Dashboard>>,
    id: String,
    change: display_control::DisplayChange,
) -> Result<Option<u32>, String> {
    let preview =
        tauri::async_runtime::spawn_blocking(move || display_control::preview(&id, change))
            .await
            .map_err(|e| e.to_string())??;
    state.wake();
    Ok(preview)
}

#[tauri::command]
async fn confirm_display(
    state: State<'_, Arc<Dashboard>>,
    token: u32,
    keep: bool,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || display_control::finish(token, keep))
        .await
        .map_err(|e| e.to_string())??;
    state.wake();
    Ok(())
}

#[tauri::command]
async fn set_advanced_color(
    state: State<'_, Arc<Dashboard>>,
    id: String,
    enabled: bool,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || native::set_hd_color(&id, enabled))
        .await
        .map_err(|e| e.to_string())??;
    state.wake();
    Ok(())
}

#[tauri::command]
async fn elevate(app: tauri::AppHandle) -> Result<(), String> {
    save_main_window_bounds_sync(&app);
    tauri::async_runtime::spawn_blocking(dashboard_actions::relaunch_elevated)
        .await
        .map_err(|e| e.to_string())??;
    app.exit(0);
    Ok(())
}

#[tauri::command]
async fn relaunch_app(
    app: tauri::AppHandle,
    state: State<'_, Arc<Dashboard>>,
) -> Result<(), String> {
    if state.smoke_test {
        return Err("App restart is disabled during smoke tests.".into());
    }
    save_main_window_bounds_sync(&app);
    tauri::async_runtime::spawn_blocking(dashboard_actions::relaunch)
        .await
        .map_err(|e| e.to_string())??;
    app.exit(0);
    Ok(())
}

#[tauri::command]
async fn relaunch_unelevated(
    app: tauri::AppHandle,
    state: State<'_, Arc<Dashboard>>,
) -> Result<(), String> {
    if state.smoke_test {
        return Err("App restart is disabled during smoke tests.".into());
    }
    save_main_window_bounds_sync(&app);
    tauri::async_runtime::spawn_blocking(dashboard_actions::relaunch_unelevated)
        .await
        .map_err(|e| e.to_string())??;
    app.exit(0);
    Ok(())
}

fn capture_normal_window_rect_hwnd(
    hwnd_raw: windows_sys::Win32::Foundation::HWND,
) -> Option<preferences::WindowBounds> {
    use windows_sys::Win32::{
        Foundation::RECT,
        UI::WindowsAndMessaging::{GetWindowRect, IsIconic, IsWindowVisible, IsZoomed},
    };
    unsafe {
        if IsWindowVisible(hwnd_raw) == 0 || IsIconic(hwnd_raw) != 0 || IsZoomed(hwnd_raw) != 0 {
            return None;
        }
        let mut rect = RECT::default();
        if GetWindowRect(hwnd_raw, &mut rect) == 0 {
            return None;
        }
        let width = rect.right.saturating_sub(rect.left);
        let height = rect.bottom.saturating_sub(rect.top);
        if width < 480 || height < 480 {
            return None;
        }
        Some(preferences::WindowBounds {
            x: rect.left,
            y: rect.top,
            width: width as u32,
            height: height as u32,
            maximized: false,
        })
    }
}

fn capture_normal_window_rect(window: &tauri::WebviewWindow) -> Option<preferences::WindowBounds> {
    let hwnd = window.hwnd().ok()?;
    capture_normal_window_rect_hwnd(hwnd.0 as windows_sys::Win32::Foundation::HWND)
}

fn capture_main_window_bounds(app: &tauri::AppHandle) -> Option<preferences::WindowBounds> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindowVisible, IsZoomed};
    let state = app.try_state::<Arc<Dashboard>>()?;
    if state.smoke_test || state.benchmark_idle {
        return None;
    }
    let window = app.get_webview_window("main")?;
    let hwnd = window.hwnd().ok()?;
    let hwnd_raw = hwnd.0 as windows_sys::Win32::Foundation::HWND;
    let visible = unsafe { IsWindowVisible(hwnd_raw) != 0 };
    if !visible {
        return None;
    }
    if unsafe { IsIconic(hwnd_raw) != 0 } {
        return None;
    }
    let maximized = unsafe { IsZoomed(hwnd_raw) != 0 };
    if maximized {
        if let Some(mut normal) = *lock_or_recover(&state.last_normal_bounds) {
            normal.maximized = true;
            return Some(normal);
        }
        let store = app.try_state::<Arc<preferences::Store>>()?;
        let mut fallback =
            store
                .state()
                .settings
                .window_bounds
                .unwrap_or(preferences::WindowBounds {
                    x: 120,
                    y: 80,
                    width: 1080,
                    height: 970,
                    maximized: true,
                });
        fallback.maximized = true;
        return Some(fallback);
    }
    let normal = capture_normal_window_rect(&window)?;
    *lock_or_recover(&state.last_normal_bounds) = Some(normal);
    Some(normal)
}

fn save_main_window_bounds_sync(app: &tauri::AppHandle) {
    let Some(bounds) = capture_main_window_bounds(app) else {
        return;
    };
    let Some(store) = app.try_state::<Arc<preferences::Store>>() else {
        return;
    };
    let mut changes = preferences::Changes::default();
    changes.window_bounds = Some(bounds);
    let _ = store.update(changes, |_| ());
}

fn persist_window_bounds_async(app: &tauri::AppHandle, bounds: Option<preferences::WindowBounds>) {
    let Some(bounds) = bounds else { return };
    let Some(store) = app.try_state::<Arc<preferences::Store>>() else {
        return;
    };
    let store = store.inner().clone();
    thread::spawn(move || {
        let mut changes = preferences::Changes::default();
        changes.window_bounds = Some(bounds);
        let _ = store.update(changes, |_| ());
    });
}

fn schedule_debounced_window_bounds_save(app: &tauri::AppHandle, state: &Arc<Dashboard>) {
    if state.smoke_test || state.benchmark_idle || state.is_shutting_down() {
        return;
    }
    let _ = state.bounds_save_gen.fetch_add(1, Ordering::AcqRel);
    if state
        .bounds_debouncer_active
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    let app = app.clone();
    let state = state.clone();
    let _ = thread::Builder::new()
        .name("corewatch-bounds-debounce".into())
        .spawn(move || {
            let _reset = AtomicResetGuard(&state.bounds_debouncer_active);
            loop {
                let epoch = state.bounds_save_gen.load(Ordering::Acquire);
                thread::sleep(Duration::from_millis(550));
                if state.is_shutting_down() {
                    return;
                }
                if state.bounds_save_gen.load(Ordering::Acquire) == epoch {
                    break;
                }
            }
            if let Some(bounds) = capture_main_window_bounds(&app)
                && let Some(store) = app.try_state::<Arc<preferences::Store>>()
            {
                let mut changes = preferences::Changes::default();
                changes.window_bounds = Some(bounds);
                let _ = store.update(changes, |_| ());
            }
        });
}

/// Idempotent, bounded safe shutdown for all background engines, hardware handles, ETW FPS
/// sessions, fan resets, historian buffers, and the system tray icon.
pub(crate) fn perform_safe_shutdown(app: &tauri::AppHandle) {
    if SHUTDOWN_STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    if let Some(dash) = app.try_state::<Arc<Dashboard>>() {
        dash.begin_shutdown();
    }
    let _ = app.remove_tray_by_id("corewatch");
    hud_win32::shutdown();
    display_control::cancel_on_exit();
    if let Some(profiles) = app.try_state::<Arc<profiles::ProfileManager>>() {
        profiles.release_keep_awake_on_exit();
    }

    let historian = app
        .try_state::<Arc<historian::HistorianEngine>>()
        .map(|s| s.inner().clone());
    let thermal = app
        .try_state::<Arc<thermal::ThermalEngine>>()
        .map(|s| s.inner().clone());
    let rgb = app
        .try_state::<Arc<rgb_studio::RgbEngine>>()
        .map(|s| s.inner().clone());
    let dash = app.try_state::<Arc<Dashboard>>().map(|s| s.inner().clone());
    let blackbox = app
        .try_state::<Arc<game_blackbox::BlackboxEngine>>()
        .map(|s| s.inner().clone());
    let game_profs = app
        .try_state::<Arc<game_profiles::GameProfilesEngine>>()
        .map(|s| s.inner().clone());
    let power_watcher = app
        .try_state::<Arc<power_resume::PowerResumeWatcher>>()
        .map(|s| s.inner().clone());
    let lan_mesh = app
        .try_state::<Arc<lan_mesh::LanMeshEngine>>()
        .map(|s| s.inner().clone());

    let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
    let _ = thread::Builder::new()
        .name("corewatch-shutdown".into())
        .spawn(move || {
            if let Some(h) = historian {
                h.flush();
            }
            if let Some(pw) = power_watcher {
                pw.stop();
            }
            if let Some(t) = thermal {
                t.stop();
            }
            if let Some(r) = rgb {
                r.stop();
            }
            if let Some(d) = dash {
                d.sensors.stop();
                d.write_watch.stop_watcher();
                d.dropout_recorder.stop();
                d.net_traffic.stop();
            }
            if let Some(mesh) = lan_mesh {
                mesh.stop();
            }
            crate::gamepad::stop_all_rumble();
            crate::input_lab::stop_if_running();
            vigem::stop_if_running();
            if let Some(bb) = blackbox {
                bb.stop();
            }
            if let Some(gp) = game_profs
                && let Some((rev, _)) = gp.deactivate_and_revert()
            {
                let _ = game_profiles::GameProfilesEngine::restore_os_defaults(&rev);
            }
            let _ = done_tx.send(());
        });
    // Allow hardware/helper teardown up to 2.5s; Kill-On-Close Job Objects still terminate
    // any wedged helper subprocess immediately when RustCoreWatch exits.
    let _ = done_rx.recv_timeout(Duration::from_millis(2500));
}

/// Safely closes all windows, persists main window bounds, tears down hardware engines,
/// and terminates the application with a hard fallback watchdog if WebView2 stalls.
pub(crate) fn initiate_app_exit(app: &tauri::AppHandle) {
    if EXIT_REQUESTED.swap(true, Ordering::AcqRel) {
        return;
    }
    let bounds = capture_main_window_bounds(app);
    popouts::close_all(app);
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
    }
    let handle = app.clone();
    let _ = thread::Builder::new()
        .name("corewatch-safe-exit".into())
        .spawn(move || {
            // Start the hard safety-net watchdog immediately so neither preference flushing
            // nor hardware/WebView2 teardown can ever prevent exiting.
            thread::spawn(|| {
                thread::sleep(Duration::from_secs(4));
                std::process::exit(0);
            });
            if let Some(bounds) = bounds
                && let Some(store) = handle.try_state::<Arc<preferences::Store>>()
            {
                let mut changes = preferences::Changes::default();
                changes.window_bounds = Some(bounds);
                let _ = store.update(changes, |_| ());
            }
            perform_safe_shutdown(&handle);
            handle.exit(0);
        });
}

#[tauri::command]
async fn request_app_exit(
    app: tauri::AppHandle,
    state: State<'_, Arc<Dashboard>>,
    store: State<'_, Arc<preferences::Store>>,
) -> Result<String, String> {
    if state.smoke_test {
        return Ok("smoke_ignored".into());
    }
    let minimize_to_tray = app.tray_by_id("corewatch").is_some()
        && store.state().settings.general.minimize_to_tray_on_close;
    if minimize_to_tray {
        let bounds = capture_main_window_bounds(&app);
        persist_window_bounds_async(&app, bounds);
        if let Some(window) = app.get_webview_window("main")
            && window.hide().is_ok()
        {
            let bg_active = app
                .state::<Arc<smart_alerts::AlertsEngine>>()
                .has_enabled_rules()
                || app
                    .state::<Arc<rgb_studio::RgbEngine>>()
                    .needs_thermal_telemetry()
                || app.state::<Arc<game_blackbox::BlackboxEngine>>().is_armed();
            // Defer observe_windows/TrySuspend slightly so WebView2 settles the IPC reply first.
            let app_bg = app.clone();
            let dash_bg = state.inner().clone();
            let _ = thread::Builder::new()
                .name("corewatch-tray-suspend".into())
                .spawn(move || {
                    thread::sleep(Duration::from_millis(180));
                    dash_bg.observe_windows(&app_bg, bg_active, None);
                });
            return Ok("minimized_to_tray".into());
        }
    }
    initiate_app_exit(&app);
    Ok("exiting".into())
}

#[tauri::command]
async fn open_volume(mount: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || dashboard_actions::open_volume(&mount))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn label_volume(
    state: State<'_, Arc<Dashboard>>,
    mount: String,
    label: String,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || dashboard_actions::label_volume(&mount, &label))
        .await
        .map_err(|e| e.to_string())??;
    state.wake();
    Ok(())
}

#[tauri::command]
async fn power_plans() -> Result<Vec<dashboard_actions::PowerPlan>, String> {
    tauri::async_runtime::spawn_blocking(dashboard_actions::power_plans)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn set_power_plan(state: State<'_, Arc<Dashboard>>, id: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || dashboard_actions::set_power_plan(&id))
        .await
        .map_err(|e| e.to_string())??;
    state.wake();
    Ok(())
}

#[tauri::command]
async fn rename_computer(state: State<'_, Arc<Dashboard>>, name: String) -> Result<String, String> {
    if state.smoke_test {
        return Ok("Smoke test skipped computer rename.".into());
    }
    let msg =
        tauri::async_runtime::spawn_blocking(move || dashboard_actions::rename_computer(&name))
            .await
            .map_err(|e| e.to_string())??;
    state.wake();
    Ok(msg)
}

#[tauri::command]
async fn change_workgroup(
    state: State<'_, Arc<Dashboard>>,
    workgroup: String,
) -> Result<String, String> {
    if state.smoke_test {
        return Ok("Smoke test skipped workgroup change.".into());
    }
    let msg = tauri::async_runtime::spawn_blocking(move || {
        dashboard_actions::change_workgroup(&workgroup)
    })
    .await
    .map_err(|e| e.to_string())??;
    state.wake();
    Ok(msg)
}

#[tauri::command]
async fn test_network(state: State<'_, Arc<Dashboard>>) -> Result<network_test::Results, String> {
    if state.testing_network.swap(true, Ordering::AcqRel) {
        return Err("A network test is already running.".to_owned());
    }
    let _reset = AtomicResetGuard(&state.testing_network);
    tauri::async_runtime::spawn_blocking(network_test::run)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn network_ordered_check(
    state: State<'_, Arc<Dashboard>>,
) -> Result<network_test::OrderedCheckResult, String> {
    if state.testing_network.swap(true, Ordering::AcqRel) {
        return Err("A network test is already running.".to_owned());
    }
    let _reset = AtomicResetGuard(&state.testing_network);
    let smoke = state.smoke_test;
    tauri::async_runtime::spawn_blocking(move || network_test::run_ordered_check(smoke))
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn network_dropout_start(
    state: State<'_, Arc<Dashboard>>,
    window_mins: Option<u32>,
    interval_ms: Option<u32>,
    target: Option<String>,
) -> Result<network_test::DropoutSnapshot, String> {
    let rec = state.dropout_recorder.clone();
    let smoke = state.smoke_test;
    tauri::async_runtime::spawn_blocking(move || {
        rec.start(
            window_mins.unwrap_or(15),
            interval_ms.unwrap_or(2000),
            target,
            smoke,
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn network_dropout_stop(
    state: State<'_, Arc<Dashboard>>,
) -> Result<network_test::DropoutSnapshot, String> {
    let rec = state.dropout_recorder.clone();
    tauri::async_runtime::spawn_blocking(move || rec.stop())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn network_dropout_status(state: State<'_, Arc<Dashboard>>) -> network_test::DropoutSnapshot {
    state.dropout_recorder.status()
}

#[tauri::command]
fn network_dropout_export(state: State<'_, Arc<Dashboard>>, redacted: Option<bool>) -> String {
    state
        .dropout_recorder
        .export_report(redacted.unwrap_or(true))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct NetTrafficActionResult {
    snapshot: Option<net_traffic::NetTrafficSnapshot>,
    message: String,
    report: Option<String>,
}

#[tauri::command]
async fn network_traffic_sample(
    state: State<'_, Arc<Dashboard>>,
) -> Result<net_traffic::NetTrafficSnapshot, String> {
    let mon = state.net_traffic.clone();
    tauri::async_runtime::spawn_blocking(move || mon.sample())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn network_traffic_action(
    state: State<'_, Arc<Dashboard>>,
    action: net_traffic::NetTrafficAction,
) -> Result<NetTrafficActionResult, String> {
    if state.smoke_test {
        let mon = state.net_traffic.clone();
        return tauri::async_runtime::spawn_blocking(move || NetTrafficActionResult {
            snapshot: Some(mon.sample()),
            message: "Skipped action in smoke test mode.".into(),
            report: None,
        })
        .await
        .map_err(|e| e.to_string());
    }
    let mon = state.net_traffic.clone();
    tauri::async_runtime::spawn_blocking(move || match action {
        net_traffic::NetTrafficAction::Start => {
            mon.start()?;
            let snap = mon.sample();
            Ok(NetTrafficActionResult {
                message: if snap.etw_active {
                    "App Traffic Monitor started (Admin ETW Kernel-Network live bytes).".into()
                } else {
                    "App Traffic Monitor started (Standard User endpoint mode).".into()
                },
                snapshot: Some(snap),
                report: None,
            })
        }
        net_traffic::NetTrafficAction::Stop => {
            mon.stop();
            Ok(NetTrafficActionResult {
                snapshot: Some(mon.sample()),
                message: "App Traffic Monitor stopped (zero idle overhead).".into(),
                report: None,
            })
        }
        net_traffic::NetTrafficAction::Reset => {
            mon.reset();
            Ok(NetTrafficActionResult {
                snapshot: Some(mon.sample()),
                message: "Cleared session traffic counters & endpoint history.".into(),
                report: None,
            })
        }
        net_traffic::NetTrafficAction::WatchPid { pid } => {
            if pid.is_some() && !mon.is_running() {
                let _ = mon.start();
            }
            mon.set_watched_pid(pid);
            let msg = match pid {
                Some(p) => format!("Watching process PID {p} (live monitor active)."),
                None => "Cleared focused process watch.".into(),
            };
            Ok(NetTrafficActionResult {
                snapshot: Some(mon.sample()),
                message: msg,
                report: None,
            })
        }
        net_traffic::NetTrafficAction::SetResolveDns { enabled } => {
            mon.set_resolve_dns(enabled);
            Ok(NetTrafficActionResult {
                snapshot: Some(mon.sample()),
                message: if enabled {
                    "Async hostname resolution (PTR) enabled.".into()
                } else {
                    "Async hostname resolution disabled.".into()
                },
                report: None,
            })
        }
        net_traffic::NetTrafficAction::BlockApp { exe_path, block } => {
            let msg = net_traffic::set_app_firewall_block(&exe_path, block)?;
            mon.invalidate_firewall_cache();
            Ok(NetTrafficActionResult {
                snapshot: Some(mon.sample()),
                message: msg,
                report: None,
            })
        }
        net_traffic::NetTrafficAction::RevealExe { path } => {
            dashboard_actions::reveal_in_explorer(std::path::Path::new(&path))?;
            Ok(NetTrafficActionResult {
                snapshot: None,
                message: format!("Revealed {path}"),
                report: None,
            })
        }
        net_traffic::NetTrafficAction::EndProcess { pid } => {
            let msg = write_watch::terminate_process(pid)?;
            Ok(NetTrafficActionResult {
                snapshot: Some(mon.sample()),
                message: msg,
                report: None,
            })
        }
        net_traffic::NetTrafficAction::ExportReport { redacted } => {
            let report = mon.export_markdown(redacted);
            Ok(NetTrafficActionResult {
                snapshot: None,
                message: "Copied App Traffic report.".into(),
                report: Some(report),
            })
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn dp_list_disks(
    rescan: Option<bool>,
) -> Result<disk_partitioner::DiskPartitionerState, String> {
    let do_rescan = rescan.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        disk_partitioner::list_disks(do_rescan, String::new(), false)
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn dp_action(
    state: State<'_, Arc<Dashboard>>,
    action: disk_partitioner::PartitionAction,
) -> Result<disk_partitioner::DiskPartitionerState, String> {
    let result =
        tauri::async_runtime::spawn_blocking(move || disk_partitioner::execute_action(action))
            .await
            .map_err(|e| e.to_string())??;
    state.wake();
    Ok(result)
}

#[tauri::command]
async fn startup_list() -> Result<startup::StartupList, String> {
    tauri::async_runtime::spawn_blocking(startup::list)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn startup_action(action: startup::StartupAction) -> Result<startup::StartupList, String> {
    tauri::async_runtime::spawn_blocking(move || startup::execute(action))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn profiles_state(mgr: State<'_, Arc<profiles::ProfileManager>>) -> profiles::ProfilesState {
    mgr.snapshot()
}

#[tauri::command]
async fn profiles_action(
    app: tauri::AppHandle,
    dashboard: State<'_, Arc<Dashboard>>,
    mgr: State<'_, Arc<profiles::ProfileManager>>,
    rgb: State<'_, Arc<rgb_studio::RgbEngine>>,
    action: profiles::ProfileAction,
) -> Result<(profiles::ProfilesState, String), String> {
    let activated_id = match &action {
        profiles::ProfileAction::Activate { id } => Some(id.clone()),
        _ => None,
    };
    let mgr = mgr.inner().clone();
    let out = tauri::async_runtime::spawn_blocking(move || mgr.execute(action))
        .await
        .map_err(|e| e.to_string())??;
    if let Some(id) = activated_id {
        let rgb = rgb.inner().clone();
        let id_rgb = id.clone();
        tauri::async_runtime::spawn_blocking(move || rgb.on_profile_activated(&id_rgb));
        trigger_ha_profile_rules(&app, &id);
    }
    dashboard.wake();
    Ok(out)
}

fn trigger_ha_profile_rules(app: &tauri::AppHandle, profile_id: &str) {
    let Some(rules_store) = app.try_state::<Arc<home_assistant::HaRuleStore>>() else {
        return;
    };
    let Some(hl_mgr) = app.try_state::<Arc<homelab::HomelabManager>>() else {
        return;
    };
    let matching = rules_store.matching_rules(profile_id);
    if matching.is_empty() {
        return;
    }
    let mgr = hl_mgr.inner().clone();
    let _ = std::thread::Builder::new()
        .name("corewatch-ha-profile-rules".into())
        .spawn(move || {
            for rule in matching {
                if let Ok(conn) =
                    mgr.server_connection(&rule.server_id, "homeassistant", 8123, "Home Assistant")
                {
                    let _ = home_assistant::execute_rule(&conn, &rule);
                }
            }
        });
}

#[tauri::command]
async fn rgb_state(
    engine: State<'_, Arc<rgb_studio::RgbEngine>>,
) -> Result<rgb_studio::RgbStateSnapshot, String> {
    let engine = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || engine.snapshot())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn rgb_action(
    app: tauri::AppHandle,
    engine: State<'_, Arc<rgb_studio::RgbEngine>>,
    dashboard: State<'_, Arc<Dashboard>>,
    action: rgb_studio::RgbAction,
) -> Result<rgb_studio::RgbStateSnapshot, String> {
    let engine = engine.inner().clone();
    let dash = dashboard.inner().clone();
    let res = tauri::async_runtime::spawn_blocking(move || engine.execute(action))
        .await
        .map_err(|e| e.to_string())?;
    let bg = app
        .state::<Arc<smart_alerts::AlertsEngine>>()
        .has_enabled_rules()
        || app
            .state::<Arc<rgb_studio::RgbEngine>>()
            .needs_thermal_telemetry();
    dash.sync_watchdog(bg);
    res
}

#[tauri::command]
async fn thermal_state(
    engine: State<'_, Arc<thermal::ThermalEngine>>,
) -> Result<thermal::ThermalSnapshot, String> {
    let engine = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || engine.snapshot())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn thermal_action(
    engine: State<'_, Arc<thermal::ThermalEngine>>,
    action: thermal::ThermalAction,
) -> Result<thermal::ThermalSnapshot, String> {
    let engine = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || engine.execute(action))
        .await
        .map_err(|e| e.to_string())?
}

// =========================================================================
// V2.0 COMMANDS: HISTORIAN, PLUGINS SDK, UNIFIED SCENES & MICRO-HUD
// =========================================================================

#[tauri::command]
async fn historian_query(
    engine: State<'_, Arc<historian::HistorianEngine>>,
    range: String,
) -> Result<historian::HistorianQuery, String> {
    let engine = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || engine.query(&range))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn historian_export_csv(
    engine: State<'_, Arc<historian::HistorianEngine>>,
    store: State<'_, Arc<preferences::Store>>,
    range: String,
) -> Result<String, String> {
    let engine = engine.inner().clone();
    let exports_root = store.state().settings.directories.exports_root;
    tauri::async_runtime::spawn_blocking(move || {
        let csv = engine.export_csv(&range);
        let dir = if exports_root.trim().is_empty() {
            std::env::temp_dir()
        } else {
            std::path::PathBuf::from(&exports_root)
        };
        let _ = std::fs::create_dir_all(&dir);
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let file = dir.join(format!("corewatch-historian-{range}-{ts}.csv"));
        std::fs::write(&file, csv).map_err(|e| e.to_string())?;
        Ok(file.to_string_lossy().into_owned())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn historian_clear(engine: State<'_, Arc<historian::HistorianEngine>>) -> Result<(), String> {
    let engine = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || engine.clear())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn gamepad_snapshot(
    dashboard: State<'_, Arc<Dashboard>>,
    include_hid: Option<bool>,
) -> Result<gamepad::GamepadSnapshot, String> {
    if dashboard.smoke_test {
        return Ok(gamepad::GamepadSnapshot {
            xinput_dll: Some("xinput1_4.dll".into()),
            slots: Vec::new(),
            hid_controllers: Vec::new(),
        });
    }
    let hid = include_hid.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || gamepad::gamepad_snapshot(hid))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn gaming_devices_snapshot(
    dashboard: State<'_, Arc<Dashboard>>,
) -> Result<gamepad::GamingDevicesSnapshot, String> {
    if dashboard.smoke_test {
        return Ok(gamepad::GamingDevicesSnapshot {
            devices: Vec::new(),
            bluetooth_adapters: Vec::new(),
            total: 0,
            controllers_count: 0,
            audio_count: 0,
            phones_count: 0,
            issues_count: 0,
        });
    }
    tauri::async_runtime::spawn_blocking(gamepad::gaming_devices_snapshot)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn bluetooth_scan_nearby(
    dashboard: State<'_, Arc<Dashboard>>,
) -> Result<Vec<gamepad::NearbyBluetoothDevice>, String> {
    if dashboard.smoke_test {
        return Ok(Vec::new());
    }
    tauri::async_runtime::spawn_blocking(gamepad::scan_nearby_bluetooth_devices)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn gamepad_action(
    dashboard: State<'_, Arc<Dashboard>>,
    action: gamepad::GamepadAction,
) -> Result<String, String> {
    if dashboard.smoke_test {
        return Ok("Gamepad actions disabled during smoke test.".into());
    }
    tauri::async_runtime::spawn_blocking(move || gamepad::execute(action))
        .await
        .map_err(|e| e.to_string())?
}

fn smoke_vigem_status(profile: vigem::CorrectionProfile) -> vigem::VigemBridgeStatus {
    vigem::VigemBridgeStatus {
        vigem_installed: false,
        active: false,
        source_slot: profile.source_slot,
        virtual_slot: None,
        packets_sent: 0,
        profile,
        message: "ViGEmBus bridge disabled during smoke test.".into(),
    }
}

#[tauri::command]
async fn gamepad_vigem_status(
    dashboard: State<'_, Arc<Dashboard>>,
) -> Result<vigem::VigemBridgeStatus, String> {
    if dashboard.smoke_test {
        return Ok(smoke_vigem_status(vigem::CorrectionProfile::default()));
    }
    tauri::async_runtime::spawn_blocking(vigem::bridge_status)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn gamepad_vigem_start(
    dashboard: State<'_, Arc<Dashboard>>,
    profile: vigem::CorrectionProfile,
) -> Result<vigem::VigemBridgeStatus, String> {
    if dashboard.smoke_test {
        return Ok(smoke_vigem_status(profile));
    }
    tauri::async_runtime::spawn_blocking(move || vigem::start_bridge(profile))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn gamepad_vigem_update(
    dashboard: State<'_, Arc<Dashboard>>,
    profile: vigem::CorrectionProfile,
) -> Result<vigem::VigemBridgeStatus, String> {
    if dashboard.smoke_test {
        return Ok(smoke_vigem_status(profile));
    }
    tauri::async_runtime::spawn_blocking(move || vigem::update_bridge_profile(profile))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn gamepad_vigem_stop(
    dashboard: State<'_, Arc<Dashboard>>,
) -> Result<vigem::VigemBridgeStatus, String> {
    if dashboard.smoke_test {
        return Ok(smoke_vigem_status(vigem::CorrectionProfile::default()));
    }
    tauri::async_runtime::spawn_blocking(vigem::stop_bridge)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn gamepad_kbm_status(
    dashboard: State<'_, Arc<Dashboard>>,
) -> Result<gamepad_kbm::GamepadKbmStatus, String> {
    if dashboard.smoke_test {
        return Ok(gamepad_kbm::GamepadKbmStatus {
            antimicrox_installed: false,
            antimicrox_path: None,
            antimicrox_running: false,
            anticheat_active: None,
            profiles_dir: String::new(),
            profiles: gamepad_kbm::builtin_presets(),
        });
    }
    tauri::async_runtime::spawn_blocking(gamepad_kbm::status)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn gamepad_kbm_save_profile(
    dashboard: State<'_, Arc<Dashboard>>,
    profile: gamepad_kbm::KbmBindingProfile,
) -> Result<gamepad_kbm::GamepadKbmStatus, String> {
    if dashboard.smoke_test {
        return Ok(gamepad_kbm::GamepadKbmStatus {
            antimicrox_installed: false,
            antimicrox_path: None,
            antimicrox_running: false,
            anticheat_active: None,
            profiles_dir: String::new(),
            profiles: vec![profile],
        });
    }
    tauri::async_runtime::spawn_blocking(move || gamepad_kbm::save_profile(profile))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn gamepad_kbm_launch(
    dashboard: State<'_, Arc<Dashboard>>,
    profile: gamepad_kbm::KbmBindingProfile,
) -> Result<String, String> {
    if dashboard.smoke_test {
        return Ok("Smoke test: AntiMicroX launch skipped.".into());
    }
    tauri::async_runtime::spawn_blocking(move || gamepad_kbm::launch_profile(&profile))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn gamepad_kbm_stop(dashboard: State<'_, Arc<Dashboard>>) -> Result<String, String> {
    if dashboard.smoke_test {
        return Ok("Smoke test: AntiMicroX stop skipped.".into());
    }
    tauri::async_runtime::spawn_blocking(gamepad_kbm::stop_antimicrox)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn gamepad_kbm_export(
    dashboard: State<'_, Arc<Dashboard>>,
    profile: gamepad_kbm::KbmBindingProfile,
) -> Result<String, String> {
    if dashboard.smoke_test {
        return Ok("Smoke test: .amgp export skipped.".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        gamepad_kbm::export_profile_amgp(&profile).map(|p| p.to_string_lossy().into_owned())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn input_lab_start(
    window: tauri::WebviewWindow,
    dashboard: State<'_, Arc<Dashboard>>,
    capture_keyboard: bool,
    capture_mouse: bool,
    capture_hid: bool,
    suppress_hotkeys: Option<bool>,
) -> Result<input_lab::InputLabStatus, String> {
    if dashboard.smoke_test {
        webview_mem::set_browser_accelerator_keys_enabled(&window, true);
        return Ok(input_lab::InputLabStatus {
            active: false,
            capture_keyboard,
            capture_mouse,
            capture_hid,
            device_count: 0,
            message: "Input Lab Raw Input capture disabled during smoke test.".into(),
        });
    }
    let suppress = suppress_hotkeys.unwrap_or(false);
    let main_hwnd = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    let status = tauri::async_runtime::spawn_blocking(move || {
        input_lab::start(
            main_hwnd,
            capture_keyboard,
            capture_mouse,
            capture_hid,
            suppress,
        )
    })
    .await
    .map_err(|e| e.to_string())??;
    webview_mem::set_browser_accelerator_keys_enabled(
        &window,
        !(status.active && status.capture_keyboard && suppress),
    );
    Ok(status)
}

#[tauri::command]
async fn input_lab_stop(
    window: tauri::WebviewWindow,
    dashboard: State<'_, Arc<Dashboard>>,
) -> Result<(), String> {
    webview_mem::set_browser_accelerator_keys_enabled(&window, true);
    if dashboard.smoke_test {
        return Ok(());
    }
    tauri::async_runtime::spawn_blocking(input_lab::stop_if_running)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn input_lab_poll(
    dashboard: State<'_, Arc<Dashboard>>,
) -> Result<input_lab::InputLabSnapshot, String> {
    if dashboard.smoke_test {
        return Ok(input_lab::InputLabSnapshot::default());
    }
    tauri::async_runtime::spawn_blocking(input_lab::poll_snapshot)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn input_lab_reset(
    dashboard: State<'_, Arc<Dashboard>>,
    scope: String,
) -> Result<(), String> {
    if dashboard.smoke_test {
        return Ok(());
    }
    tauri::async_runtime::spawn_blocking(move || input_lab::reset(&scope))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn plugins_state(
    engine: State<'_, Arc<plugins::PluginsEngine>>,
) -> Result<plugins::PluginsSnapshot, String> {
    let engine = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || engine.snapshot())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn plugins_action(
    engine: State<'_, Arc<plugins::PluginsEngine>>,
    dashboard: State<'_, Arc<Dashboard>>,
    action: plugins::PluginAction,
) -> Result<(plugins::PluginsSnapshot, String), String> {
    let engine = engine.inner().clone();
    let smoke = dashboard.smoke_test;
    let fast = lock_or_recover(&dashboard.fast).clone();
    let sensor = dashboard.sensors.latest();
    let ram_pct = fast
        .as_ref()
        .and_then(|f| f.ram.as_ref())
        .filter(|r| r.total > 0)
        .map(|r| (r.used as f64 / r.total as f64) * 100.0);
    let ctx = serde_json::json!({
        "cpuPct": fast.as_ref().and_then(|f| f.cpu_percent),
        "ramPct": ram_pct,
        "cpuTemp": sensor.as_ref().and_then(|s| s.cpu_temp),
        "gpuTemp": sensor.as_ref().and_then(|s| s.gpu_temp),
        "version": env!("CARGO_PKG_VERSION"),
    })
    .to_string();
    tauri::async_runtime::spawn_blocking(move || engine.execute(action, &ctx, smoke))
        .await
        .map_err(|e| e.to_string())?
}

#[derive(serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum HudAction {
    Status,
    Toggle,
    Open,
    Close,
    SetClickThrough { enabled: bool },
    SetLayout { vertical: bool },
    SetOpacity { percent: u8 },
    UpdateConfig { config: preferences::HudConfig },
}

fn set_hud_visible(_app: &tauri::AppHandle, open: bool) -> Result<hud_win32::HudStatus, String> {
    hud_win32::set_visible(open)
}

#[tauri::command]
fn hud_action(
    dashboard: State<'_, Arc<Dashboard>>,
    store: State<'_, Arc<preferences::Store>>,
    action: HudAction,
) -> Result<hud_win32::HudStatus, String> {
    if dashboard.smoke_test {
        let mut cfg = store.state().settings.hud;
        if let HudAction::UpdateConfig { config } = action {
            cfg = config;
            cfg.normalize();
        }
        return Ok(hud_win32::HudStatus {
            open: false,
            click_through: false,
            config: cfg,
            elevated: native::elevated(),
        });
    }
    hud_win32::init(dashboard.inner().clone());
    match action {
        HudAction::Status => Ok(hud_win32::status()),
        HudAction::Toggle => hud_win32::toggle(),
        HudAction::Open => hud_win32::set_visible(true),
        HudAction::Close => hud_win32::set_visible(false),
        HudAction::SetClickThrough { enabled } => hud_win32::set_click_through(enabled),
        HudAction::SetLayout { vertical } => hud_win32::set_layout(vertical),
        HudAction::SetOpacity { percent } => hud_win32::set_opacity(percent),
        HudAction::UpdateConfig { config } => hud_win32::apply_config(config),
    }
}

fn apply_scene_orchestration(
    app: &tauri::AppHandle,
    scene: &scenes::AutomationScene,
    smoke: bool,
) -> Vec<String> {
    let mut log = Vec::new();
    if smoke {
        return log;
    }
    if let Some(ref prof_id) = scene.system_profile
        && let Some(mgr) = app.try_state::<Arc<profiles::ProfileManager>>()
    {
        match mgr.execute(profiles::ProfileAction::Activate {
            id: prof_id.clone(),
        }) {
            Ok(_) => {
                let _ = tauri::Emitter::emit_to(app, "main", "profiles-changed", ());
                trigger_ha_profile_rules(app, prof_id);
                log.push(format!("Profile: {prof_id}"));
            }
            Err(err) => log.push(format!("Profile {prof_id} failed: {err}")),
        }
    }
    if let Some(ref preset) = scene.thermal_preset
        && let Some(th) = app.try_state::<Arc<thermal::ThermalEngine>>()
    {
        match th.execute(thermal::ThermalAction::ApplyPreset {
            preset: preset.clone(),
        }) {
            Ok(_) => log.push(format!("Cooling: {preset}")),
            Err(err) => log.push(format!("Cooling {preset} failed: {err}")),
        }
    }
    if let Some(ref rgb_id) = scene.rgb_preset
        && let Some(rgb) = app.try_state::<Arc<rgb_studio::RgbEngine>>()
    {
        match rgb.execute(rgb_studio::RgbAction::ApplyPreset { id: rgb_id.clone() }) {
            Ok(_) => log.push(format!("RGB: {rgb_id}")),
            Err(err) => log.push(format!("RGB {rgb_id} failed: {err}")),
        }
    }
    if let Some(hud_on) = scene.hud_visible {
        match set_hud_visible(app, hud_on) {
            Ok(_) => log.push(format!("HUD: {}", if hud_on { "ON" } else { "OFF" })),
            Err(err) => log.push(format!("HUD failed: {err}")),
        }
    }
    if let Some(muted) = scene.mute_alerts
        && let Some(al) = app.try_state::<Arc<smart_alerts::AlertsEngine>>()
    {
        match al.execute(smart_alerts::AlertAction::SetMuted { muted }) {
            Ok(_) => log.push(format!(
                "Alerts: {}",
                if muted { "Muted" } else { "Active" }
            )),
            Err(err) => log.push(format!("Alerts failed: {err}")),
        }
    }
    log
}

#[tauri::command]
fn scenes_state(engine: State<'_, Arc<scenes::ScenesEngine>>) -> scenes::ScenesSnapshot {
    engine.snapshot()
}

#[tauri::command]
async fn scenes_action(
    app: tauri::AppHandle,
    engine: State<'_, Arc<scenes::ScenesEngine>>,
    dashboard: State<'_, Arc<Dashboard>>,
    action: scenes::SceneAction,
) -> Result<(scenes::ScenesSnapshot, String), String> {
    let engine = engine.inner().clone();
    let smoke = dashboard.smoke_test;
    let dash = dashboard.inner().clone();
    tauri::async_runtime::spawn_blocking(move || match action {
        scenes::SceneAction::Activate { id } => {
            let scene = engine.find_scene(&id).ok_or("Scene not found.")?;
            let steps = apply_scene_orchestration(&app, &scene, smoke);
            let snap = engine.mark_active(&id, None);
            let bg = !dash.smoke_test
                && (app
                    .state::<Arc<smart_alerts::AlertsEngine>>()
                    .has_enabled_rules()
                    || app
                        .state::<Arc<rgb_studio::RgbEngine>>()
                        .needs_thermal_telemetry());
            dash.sync_watchdog(bg);
            dash.wake();
            let detail = if steps.is_empty() {
                format!("Activated Scene '{}'.", scene.name)
            } else {
                format!("Scene '{}' active ({})", scene.name, steps.join(" · "))
            };
            Ok((snap, detail))
        }
        scenes::SceneAction::SetDefault { id } => {
            let snap = engine.set_default(&id)?;
            Ok((snap, "Updated default desktop return scene.".into()))
        }
        scenes::SceneAction::SetAutoTrigger { enabled } => {
            let snap = engine.set_auto_trigger(enabled);
            Ok((
                snap,
                if enabled {
                    "Automatic process-triggered Scenes enabled.".into()
                } else {
                    "Automatic process-triggered Scenes paused.".into()
                },
            ))
        }
        scenes::SceneAction::SaveCustom { scene } => {
            let name = scene.name.clone();
            let snap = engine.save_custom(scene)?;
            Ok((snap, format!("Saved custom Scene '{name}'.")))
        }
        scenes::SceneAction::DeleteCustom { id } => {
            let snap = engine.delete_custom(&id)?;
            Ok((snap, "Deleted custom Scene.".into()))
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn live_system_logs(
    tailer: State<'_, Arc<system_log::SystemLogTailer>>,
    dashboard: State<'_, Arc<Dashboard>>,
    seed: bool,
) -> Result<Vec<system_log::LiveLogEntry>, String> {
    let tailer = tailer.inner().clone();
    let smoke = dashboard.smoke_test;
    tauri::async_runtime::spawn_blocking(move || tailer.poll(seed, smoke))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn live_system_logs_reset(
    tailer: State<'_, Arc<system_log::SystemLogTailer>>,
) -> Result<(), String> {
    let tailer = tailer.inner().clone();
    tauri::async_runtime::spawn_blocking(move || tailer.reset())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn console_log_sources(
    tailer: State<'_, Arc<system_log::SystemLogTailer>>,
) -> Result<Vec<system_log::ExternalLogSource>, String> {
    let tailer = tailer.inner().clone();
    tauri::async_runtime::spawn_blocking(move || tailer.list_sources())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn console_add_log_source(
    tailer: State<'_, Arc<system_log::SystemLogTailer>>,
    name: String,
    kind: String,
    target: String,
) -> Result<Vec<system_log::ExternalLogSource>, String> {
    let tailer = tailer.inner().clone();
    tauri::async_runtime::spawn_blocking(move || tailer.add_source(name, kind, target))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn console_toggle_log_source(
    tailer: State<'_, Arc<system_log::SystemLogTailer>>,
    id: String,
    enabled: bool,
) -> Result<Vec<system_log::ExternalLogSource>, String> {
    let tailer = tailer.inner().clone();
    tauri::async_runtime::spawn_blocking(move || tailer.toggle_source(&id, enabled))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn console_remove_log_source(
    tailer: State<'_, Arc<system_log::SystemLogTailer>>,
    id: String,
) -> Result<Vec<system_log::ExternalLogSource>, String> {
    let tailer = tailer.inner().clone();
    tauri::async_runtime::spawn_blocking(move || tailer.remove_source(&id))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn console_poll_external_logs(
    tailer: State<'_, Arc<system_log::SystemLogTailer>>,
) -> Result<Vec<system_log::LiveLogEntry>, String> {
    let tailer = tailer.inner().clone();
    tauri::async_runtime::spawn_blocking(move || tailer.poll_external())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn console_pick_log_file(
    window: tauri::WebviewWindow,
    dashboard: State<'_, Arc<Dashboard>>,
) -> Result<Option<String>, String> {
    if dashboard.smoke_test {
        return Ok(None);
    }
    let owner = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    tauri::async_runtime::spawn_blocking(move || {
        let start = std::env::var_os("USERPROFILE")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from(r"C:\"));
        Ok(
            app_settings::pick(owner, start, app_settings::Picker::LogFile)?
                .map(|p| p.to_string_lossy().into_owned()),
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

fn extract_recent_diagx_clues(dash: &Dashboard) -> (Option<String>, Vec<game_blackbox::DiagxClue>) {
    let report = lock_or_recover(&dash.diagnostics_report);
    let Some(rep) = report.as_ref() else {
        return (None, Vec::new());
    };
    let clues: Vec<game_blackbox::DiagxClue> = rep
        .events
        .iter()
        .filter(|ev| ev.record.level <= 3)
        .take(3)
        .map(|ev| {
            let msg = ev
                .record
                .message
                .as_deref()
                .unwrap_or("System event logged");
            let short_msg: String = msg
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(120)
                .collect();
            let (severity, confidence) = match ev.record.level {
                0..=2 => ("crit".to_owned(), 90u8),
                _ => ("warn".to_owned(), 72u8),
            };
            game_blackbox::DiagxClue {
                timestamp_ms: ev.record.key.time_ms,
                provider: ev.record.provider.clone(),
                event_id: ev.record.event_id,
                severity,
                confidence,
                summary: short_msg,
            }
        })
        .collect();
    let note = clues
        .first()
        .map(|c| format!("{} (Event {}) — {}", c.provider, c.event_id, c.summary));
    (note, clues)
}

fn stamp_blackbox_with_diagx(
    app: &tauri::AppHandle,
    trigger: &str,
    label: Option<String>,
    fix_tag: Option<String>,
) {
    let Some(dash) = app.try_state::<Arc<Dashboard>>() else {
        return;
    };
    let Some(bb) = app.try_state::<Arc<game_blackbox::BlackboxEngine>>() else {
        return;
    };
    let (diag_note, diag_clues) = extract_recent_diagx_clues(&dash);
    let fallback = build_blackbox_sample_from_state(&dash);
    if bb
        .stamp_incident(
            label,
            fix_tag,
            trigger,
            diag_note,
            diag_clues,
            Some(fallback),
        )
        .is_ok()
    {
        let _ = tauri::Emitter::emit_to(app, "main", "blackbox-updated", ());
    }
}

fn arm_game_blackbox(app: &tauri::AppHandle, armed: bool) -> game_blackbox::BlackboxStatus {
    let bb = app
        .state::<Arc<game_blackbox::BlackboxEngine>>()
        .inner()
        .clone();
    let dash = app.state::<Arc<Dashboard>>().inner().clone();
    let st = bb.set_armed(armed);
    if armed && !dash.smoke_test {
        let app_hk = app.clone();
        game_blackbox::BlackboxEngine::start_global_hotkey(&bb, move || {
            let handle = app_hk.clone();
            std::thread::spawn(move || {
                stamp_blackbox_with_diagx(&handle, "Global Hotkey (Ctrl+Shift+F9)", None, None);
            });
        });
    }
    dash.wake();
    st
}

#[tauri::command]
fn blackbox_status(
    state: State<'_, Arc<game_blackbox::BlackboxEngine>>,
) -> game_blackbox::BlackboxStatus {
    state.status()
}

#[tauri::command]
fn blackbox_set_armed(app: tauri::AppHandle, armed: bool) -> game_blackbox::BlackboxStatus {
    arm_game_blackbox(&app, armed)
}

#[tauri::command]
fn blackbox_set_auto_stamp(
    state: State<'_, Arc<game_blackbox::BlackboxEngine>>,
    enabled: bool,
) -> Result<game_blackbox::BlackboxStatus, String> {
    state.set_auto_stamp(enabled)
}

#[tauri::command]
async fn blackbox_stamp_incident(
    dash: State<'_, Arc<Dashboard>>,
    state: State<'_, Arc<game_blackbox::BlackboxEngine>>,
    label: Option<String>,
    fix_tag: Option<String>,
    trigger: Option<String>,
) -> Result<game_blackbox::IncidentCapture, String> {
    let (diag_note, diag_clues) = extract_recent_diagx_clues(&dash);
    let fallback = build_blackbox_sample_from_state(&dash);
    let bb = state.inner().clone();
    let trig = trigger.unwrap_or_else(|| "Manual Stamp".to_owned());
    tauri::async_runtime::spawn_blocking(move || {
        bb.stamp_incident(label, fix_tag, &trig, diag_note, diag_clues, Some(fallback))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn blackbox_set_baseline(
    state: State<'_, Arc<game_blackbox::BlackboxEngine>>,
    incident_id: String,
    fix_tag: Option<String>,
) -> Result<game_blackbox::BlackboxStatus, String> {
    let bb = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || bb.set_baseline(&incident_id, fix_tag))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn blackbox_compare_sessions(
    state: State<'_, Arc<game_blackbox::BlackboxEngine>>,
    baseline_id: Option<String>,
    candidate_id: String,
    fix_tag: Option<String>,
) -> Result<game_blackbox::SessionComparison, String> {
    let bb = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        bb.compare_sessions(baseline_id.as_deref(), &candidate_id, fix_tag)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn blackbox_delete_incident(
    state: State<'_, Arc<game_blackbox::BlackboxEngine>>,
    incident_id: String,
) -> Result<game_blackbox::BlackboxStatus, String> {
    let bb = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || bb.delete_incident(&incident_id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn blackbox_export_markdown(
    state: State<'_, Arc<game_blackbox::BlackboxEngine>>,
    incident_id: String,
) -> Result<String, String> {
    state.export_markdown(&incident_id)
}

fn apply_game_profile_orchestration(
    app: &tauri::AppHandle,
    prof_id: &str,
    explicit_pid: Option<u32>,
) -> Result<game_profiles::GameProfilesSnapshot, String> {
    let engine = app.state::<Arc<game_profiles::GameProfilesEngine>>();

    // Always revert any active outgoing session BEFORE capturing baseline state or applying incoming tuning.
    if let Some((old_rev, proc_receipts)) = engine.deactivate_and_revert() {
        revert_game_profile_effects(app, &old_rev, proc_receipts);
    }

    let prev_power_plan = dashboard_actions::power_plans()
        .ok()
        .and_then(|plans| plans.into_iter().find(|p| p.active).map(|p| p.id));
    let prev_nl = night_light::status();
    let prev_hud_layout = Some(hud_win32::status().config.layout);
    let prev_thermal = app.try_state::<Arc<thermal::ThermalEngine>>().map(|th| {
        let (active_preset, modes) = th.capture_profile_state();
        game_profiles::ThermalRevertState {
            active_preset,
            modes,
        }
    });
    let prev_rgb = app.try_state::<Arc<rgb_studio::RgbEngine>>().map(|rgb| {
        let cfg = rgb.snapshot().config;
        game_profiles::RgbRevertState {
            effect: cfg.effect,
            primary_hex: cfg.primary_hex,
            secondary_hex: cfg.secondary_hex,
            brightness: cfg.brightness,
            speed: cfg.speed,
        }
    });
    let bb_was_armed = app.state::<Arc<game_blackbox::BlackboxEngine>>().is_armed();

    let (prof, _info) = engine.activate_profile(
        prof_id,
        explicit_pid,
        prev_power_plan,
        prev_nl,
        prev_hud_layout,
        prev_thermal,
        prev_rgb,
        bb_was_armed,
    )?;

    let mut extra_receipts = Vec::new();
    let mut extra_actions = Vec::new();

    if let Some(ref preset) = prof.thermal_preset {
        if let Some(th) = app.try_state::<Arc<thermal::ThermalEngine>>() {
            match th.execute(thermal::ThermalAction::ApplyPreset {
                preset: preset.clone(),
            }) {
                Ok(_) => {
                    extra_actions.push(format!("Fan: {preset}"));
                    extra_receipts.push(game_profiles::SettingReceipt {
                        setting: "Thermal Fan Preset".into(),
                        status: "Applied".into(),
                        detail: format!("Preset '{preset}'"),
                    });
                }
                Err(e) => extra_receipts.push(game_profiles::SettingReceipt {
                    setting: "Thermal Fan Preset".into(),
                    status: "Failed".into(),
                    detail: e,
                }),
            }
        } else {
            extra_receipts.push(game_profiles::SettingReceipt {
                setting: "Thermal Fan Preset".into(),
                status: "Skipped".into(),
                detail: "Thermal module unavailable".into(),
            });
        }
    } else {
        extra_receipts.push(game_profiles::SettingReceipt {
            setting: "Thermal Fan Preset".into(),
            status: "Skipped".into(),
            detail: "Unchanged by profile".into(),
        });
    }

    if let Some(ref rgb_id) = prof.rgb_preset {
        if let Some(rgb) = app.try_state::<Arc<rgb_studio::RgbEngine>>() {
            match rgb.execute(rgb_studio::RgbAction::ApplyPreset { id: rgb_id.clone() }) {
                Ok(_) => {
                    extra_actions.push(format!("RGB: {rgb_id}"));
                    extra_receipts.push(game_profiles::SettingReceipt {
                        setting: "RGB Lighting".into(),
                        status: "Applied".into(),
                        detail: format!("Preset '{rgb_id}'"),
                    });
                }
                Err(e) => extra_receipts.push(game_profiles::SettingReceipt {
                    setting: "RGB Lighting".into(),
                    status: "Failed".into(),
                    detail: e,
                }),
            }
        } else {
            extra_receipts.push(game_profiles::SettingReceipt {
                setting: "RGB Lighting".into(),
                status: "Skipped".into(),
                detail: "RGB module unavailable".into(),
            });
        }
    } else {
        extra_receipts.push(game_profiles::SettingReceipt {
            setting: "RGB Lighting".into(),
            status: "Skipped".into(),
            detail: "Unchanged by profile".into(),
        });
    }

    if let Some(ref hud_lay) = prof.hud_layout {
        let mut cfg = hud_win32::status().config;
        cfg.layout = hud_lay.clone();
        let status = if hud_win32::apply_config(cfg).is_ok() {
            extra_actions.push(format!("HUD: {hud_lay}"));
            "Applied"
        } else {
            "Failed"
        };
        extra_receipts.push(game_profiles::SettingReceipt {
            setting: "Micro-HUD Layout".into(),
            status: status.into(),
            detail: format!("Layout '{hud_lay}'"),
        });
    } else {
        extra_receipts.push(game_profiles::SettingReceipt {
            setting: "Micro-HUD Layout".into(),
            status: "Skipped".into(),
            detail: "Unchanged by profile".into(),
        });
    }

    if prof.auto_arm_blackbox {
        let _ = arm_game_blackbox(app, true);
        extra_actions.push("90s Capture Started".into());
        extra_receipts.push(game_profiles::SettingReceipt {
            setting: "Performance Capture".into(),
            status: "Applied".into(),
            detail: "Started 90s rolling capture".into(),
        });
    } else {
        extra_receipts.push(game_profiles::SettingReceipt {
            setting: "Performance Capture".into(),
            status: "Skipped".into(),
            detail: "Left in prior state".into(),
        });
    }

    engine.append_active_receipts(extra_receipts, extra_actions);
    let _ = tauri::Emitter::emit_to(app, "main", "game-profiles-changed", ());
    Ok(engine.snapshot())
}

fn revert_game_profile_effects(
    app: &tauri::AppHandle,
    target: &game_profiles::RevertTarget,
    mut receipts: Vec<game_profiles::SettingReceipt>,
) {
    receipts.extend(game_profiles::GameProfilesEngine::restore_os_defaults(
        target,
    ));

    if let Some(ref prev_th) = target.prev_thermal
        && let Some(th) = app.try_state::<Arc<thermal::ThermalEngine>>()
    {
        let status = if th
            .restore_profile_state(prev_th.active_preset.clone(), prev_th.modes.clone())
            .is_ok()
        {
            "Restored"
        } else {
            "Failed"
        };
        receipts.push(game_profiles::SettingReceipt {
            setting: "Thermal Fan Preset".into(),
            status: status.into(),
            detail: format!("Restored '{}'", prev_th.active_preset),
        });
    }

    if let Some(ref prev_rgb) = target.prev_rgb
        && let Some(rgb) = app.try_state::<Arc<rgb_studio::RgbEngine>>()
    {
        let status = if rgb
            .execute(rgb_studio::RgbAction::ApplyEffect {
                effect: prev_rgb.effect,
                primary_hex: prev_rgb.primary_hex.clone(),
                secondary_hex: prev_rgb.secondary_hex.clone(),
                brightness: prev_rgb.brightness,
                speed: prev_rgb.speed,
            })
            .is_ok()
        {
            "Restored"
        } else {
            "Failed"
        };
        receipts.push(game_profiles::SettingReceipt {
            setting: "RGB Lighting".into(),
            status: status.into(),
            detail: format!("Restored {:?} ({})", prev_rgb.effect, prev_rgb.primary_hex),
        });
    }

    if let Some(ref hud_lay) = target.prev_hud_layout {
        let mut cfg = hud_win32::status().config;
        cfg.layout = hud_lay.clone();
        let status = if hud_win32::apply_config(cfg).is_ok() {
            "Restored"
        } else {
            "Failed"
        };
        receipts.push(game_profiles::SettingReceipt {
            setting: "Micro-HUD Layout".into(),
            status: status.into(),
            detail: format!("Restored '{hud_lay}'"),
        });
    }

    if target.restore_blackbox {
        let _ = arm_game_blackbox(app, target.blackbox_was_armed);
        receipts.push(game_profiles::SettingReceipt {
            setting: "Performance Capture".into(),
            status: "Restored".into(),
            detail: if target.blackbox_was_armed {
                "Kept running"
            } else {
                "Stopped back to standby"
            }
            .into(),
        });
    }

    if let Some(eng) = app.try_state::<Arc<game_profiles::GameProfilesEngine>>() {
        eng.record_revert_receipts(target.profile_name.clone(), receipts);
    }
    let _ = tauri::Emitter::emit_to(app, "main", "game-profiles-changed", ());
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModuleRecommendation {
    pub recommended_modules: Vec<String>,
    pub reasons: std::collections::HashMap<String, String>,
}

#[tauri::command]
fn set_quick_run_module(dashboard: State<'_, Arc<Dashboard>>, module: Option<String>) {
    dashboard.hardware_modules.set_quick_run(module);
}

#[tauri::command]
async fn detect_recommended_modules(
    app: tauri::AppHandle,
    dashboard: State<'_, Arc<Dashboard>>,
) -> Result<ModuleRecommendation, String> {
    if dashboard.smoke_test {
        let mut reasons = std::collections::HashMap::new();
        for (id, why) in [
            (
                "thermal",
                "Monitor CPU/GPU/storage temperatures and fan curves",
            ),
            ("netmanager", "Verify adapters, DNS, and connection latency"),
            (
                "tasksports",
                "Inspect running processes, services, and open ports",
            ),
            ("diagx", "Diagnose crashes, event logs, and stop codes"),
        ] {
            reasons.insert(id.to_owned(), why.to_owned());
        }
        return Ok(ModuleRecommendation {
            recommended_modules: reasons.keys().cloned().collect(),
            reasons,
        });
    }
    tauri::async_runtime::spawn_blocking(move || {
        let mut reasons = std::collections::HashMap::<String, String>::new();
        let mut add = |id: &str, reason: String| {
            reasons.entry(id.to_owned()).or_insert(reason);
        };

        // Universal PC modules useful on nearly every Windows desktop/laptop
        add(
            "thermal",
            "Monitor CPU, GPU, and SSD temperatures + fan health".into(),
        );
        add(
            "netmanager",
            "Check adapter link speed, DNS, and intermittent dropouts".into(),
        );
        add(
            "tasksports",
            "Inspect heavy processes, Windows services, and open ports".into(),
        );
        add(
            "diagx",
            "Analyze Windows Event Logs, crashes, and stop codes".into(),
        );
        add(
            "apps",
            "Track installed apps, WinGet/Choco/Scoop updates, and catalogs".into(),
        );
        add(
            "diskmap",
            "Find large local storage offenders and OneDrive stubs".into(),
        );
        add(
            "security",
            "Verify Defender, Secure Boot, TPM, and Anti-Cheat readiness".into(),
        );
        add(
            "profiles",
            "Switch power plans, Focus Assist, and automation scenes".into(),
        );

        if battery::snapshot().has_battery {
            add(
                "battery",
                "Laptop / portable battery detected on this system".into(),
            );
        }

        let rgb_count = app
            .try_state::<Arc<rgb_studio::RgbEngine>>()
            .map(|eng| {
                let st = eng.snapshot();
                st.direct_hid_count + st.direct_nvapi_count + st.direct_smbus_count
            })
            .filter(|&n| n > 0)
            .unwrap_or_else(|| rgb_hid::scan_direct_hid_controllers().0.len());
        if rgb_count > 0 {
            add(
                "rgbstudio",
                format!("Detected {rgb_count} RGB hardware controller(s) on your system"),
            );
        }

        if steam_profile::detect_steam_path().is_some() {
            add(
                "steamprofile",
                "Steam installation detected on this PC".into(),
            );
            add(
                "gameprofiles",
                "Steam detected — auto-route CPU cores & Anti-Cheat Safe Mode".into(),
            );
            add(
                "gameblackbox",
                "Steam detected — capture 90s frametimes & stutter causes".into(),
            );
        }

        let bt = gamepad::gaming_devices_snapshot();
        if bt.controllers_count > 0 {
            add("gamepad", "Connected game controller detected".into());
        }
        if bt.bluetooth_adapters.iter().any(|a| a.enabled) {
            add(
                "gamingdevices",
                "Active Bluetooth radio detected for pairing & 1-click audio switching".into(),
            );
        }

        let user_profile = std::env::var_os("USERPROFILE").map(std::path::PathBuf::from);
        let local_app = std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from);

        if local_app.as_ref().is_some_and(|l| {
            l.join(r"com.corewatch.rust.dashboard\tools\platform-tools\adb.exe")
                .is_file()
        }) {
            add(
                "phonelink",
                "Android ADB tools detected on this system".into(),
            );
        }

        if std::path::Path::new(r"C:\Windows\System32\wsl.exe").is_file()
            && user_profile
                .as_ref()
                .is_some_and(|u| u.join(".wslconfig").is_file())
        {
            add("wsl", "WSL and .wslconfig detected".into());
        }

        if std::path::Path::new(r"C:\Program Files\Docker\Docker\Docker Desktop.exe").is_file() {
            add("docker", "Docker Desktop installation detected".into());
        }

        if user_profile
            .as_ref()
            .is_some_and(|u| u.join(".ssh").join("config").is_file())
        {
            add("sshcerts", "~/.ssh/config hosts detected".into());
            add(
                "homelab",
                "~/.ssh/config detected — monitor LAN/Proxmox nodes".into(),
            );
        }

        if user_profile.as_ref().is_some_and(|u| {
            u.join("GitHub").is_dir() || u.join("Documents").join("GitHub").is_dir()
        }) {
            add("github", "Local GitHub workspace folder detected".into());
        }

        let mut recommended_modules: Vec<String> = reasons.keys().cloned().collect();
        recommended_modules.sort();
        ModuleRecommendation {
            recommended_modules,
            reasons,
        }
    })
    .await
    .map_err(|e| format!("Recommender failed: {e}"))
}

#[tauri::command]
async fn anticheat_status(
    dashboard: State<'_, Arc<Dashboard>>,
) -> Result<game_profiles::AntiCheatStatus, String> {
    if dashboard.smoke_test {
        return Ok(game_profiles::AntiCheatStatus {
            active: false,
            detected: None,
            paused_input_lab: false,
            paused_vigem: false,
            summary: "Smoke test mode.".into(),
        });
    }
    tauri::async_runtime::spawn_blocking(game_profiles::enforce_anticheat_guardrails)
        .await
        .map_err(|e| format!("Anti-cheat check failed: {e}"))
}

#[tauri::command]
fn game_profiles_state(
    engine: State<'_, Arc<game_profiles::GameProfilesEngine>>,
) -> game_profiles::GameProfilesSnapshot {
    engine.snapshot()
}

#[tauri::command]
fn game_profiles_set_auto_watch(
    engine: State<'_, Arc<game_profiles::GameProfilesEngine>>,
    enabled: bool,
) -> Result<game_profiles::GameProfilesSnapshot, String> {
    engine.set_auto_watch(enabled)
}

#[tauri::command]
async fn game_profiles_save(
    engine: State<'_, Arc<game_profiles::GameProfilesEngine>>,
    profile: game_profiles::GameProfile,
) -> Result<game_profiles::GameProfilesSnapshot, String> {
    let eng = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || eng.save_profile(profile))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn game_profiles_delete(
    engine: State<'_, Arc<game_profiles::GameProfilesEngine>>,
    id: String,
) -> Result<game_profiles::GameProfilesSnapshot, String> {
    let eng = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || eng.delete_profile(&id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn game_profiles_toggle(
    engine: State<'_, Arc<game_profiles::GameProfilesEngine>>,
    id: String,
    enabled: bool,
) -> Result<game_profiles::GameProfilesSnapshot, String> {
    let eng = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || eng.toggle_enabled(&id, enabled))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn game_profiles_activate(
    app: tauri::AppHandle,
    id: String,
) -> Result<game_profiles::GameProfilesSnapshot, String> {
    tauri::async_runtime::spawn_blocking(move || apply_game_profile_orchestration(&app, &id, None))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn game_profiles_revert(
    app: tauri::AppHandle,
    engine: State<'_, Arc<game_profiles::GameProfilesEngine>>,
) -> Result<game_profiles::GameProfilesSnapshot, String> {
    let eng = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        if let Some((target, proc_receipts)) = eng.deactivate_and_revert() {
            revert_game_profile_effects(&app, &target, proc_receipts);
        }
        eng.snapshot()
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn game_profiles_verify_proof(
    engine: State<'_, Arc<game_profiles::GameProfilesEngine>>,
    blackbox: State<'_, Arc<game_blackbox::BlackboxEngine>>,
    profile_id: String,
    baseline_id: String,
    candidate_id: String,
) -> Result<
    (
        game_blackbox::SessionComparison,
        game_profiles::GameProfilesSnapshot,
    ),
    String,
> {
    let eng = engine.inner().clone();
    let bb = blackbox.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let cmp = bb.compare_sessions(Some(&baseline_id), &candidate_id, None)?;
        let snap =
            eng.record_proof_result(&profile_id, &baseline_id, &cmp.verdict, &cmp.summary)?;
        Ok((cmp, snap))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn alerts_state(engine: State<'_, Arc<smart_alerts::AlertsEngine>>) -> smart_alerts::AlertsStore {
    engine.snapshot()
}

#[tauri::command]
async fn alerts_action(
    app: tauri::AppHandle,
    engine: State<'_, Arc<smart_alerts::AlertsEngine>>,
    dashboard: State<'_, Arc<Dashboard>>,
    action: smart_alerts::AlertAction,
) -> Result<(smart_alerts::AlertsStore, String), String> {
    let engine = engine.inner().clone();
    let dash = dashboard.inner().clone();
    let res = tauri::async_runtime::spawn_blocking(move || engine.execute(action))
        .await
        .map_err(|e| e.to_string())?;
    let bg = app
        .state::<Arc<smart_alerts::AlertsEngine>>()
        .has_enabled_rules()
        || app
            .state::<Arc<rgb_studio::RgbEngine>>()
            .needs_thermal_telemetry();
    dash.sync_watchdog(bg);
    res
}

#[tauri::command]
async fn battery_snapshot() -> Result<battery::BatterySnapshot, String> {
    tauri::async_runtime::spawn_blocking(battery::snapshot)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn battery_action(
    store: State<'_, Arc<preferences::Store>>,
    action: battery::BatteryAction,
) -> Result<String, String> {
    let exports = store.state().settings.directories.exports_root;
    tauri::async_runtime::spawn_blocking(move || battery::execute(action, &exports))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn battery_sleep_analysis() -> Result<battery::SleepAnalysis, String> {
    tauri::async_runtime::spawn_blocking(battery::analyze_sleep)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn snapshots_list(
    store: State<'_, Arc<preferences::Store>>,
) -> Result<Vec<snapshots::SnapshotSummary>, String> {
    let dir = store.directory().map(std::path::Path::to_path_buf);
    tauri::async_runtime::spawn_blocking(move || snapshots::list_snapshots(dir.as_deref()))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn snapshots_capture(
    store: State<'_, Arc<preferences::Store>>,
    label: String,
    create_restore_point: bool,
) -> Result<(snapshots::SnapshotSummary, String), String> {
    let dir = store.directory().map(std::path::Path::to_path_buf);
    tauri::async_runtime::spawn_blocking(move || {
        snapshots::save_snapshot(dir.as_deref(), label, create_restore_point)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn snapshots_diff(
    store: State<'_, Arc<preferences::Store>>,
    before_id: String,
    after_id: Option<String>,
) -> Result<snapshots::SnapshotDiff, String> {
    let dir = store.directory().map(std::path::Path::to_path_buf);
    tauri::async_runtime::spawn_blocking(move || {
        let before = snapshots::load_snapshot(dir.as_deref(), &before_id)?;
        let after = match after_id
            .as_deref()
            .filter(|s| !s.is_empty() && *s != "__LIVE__")
        {
            Some(id) => snapshots::load_snapshot(dir.as_deref(), id)?,
            None => snapshots::capture_live("Current Live System".into()),
        };
        Ok(snapshots::diff(&before, &after))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn snapshots_delete(
    store: State<'_, Arc<preferences::Store>>,
    id: String,
) -> Result<(), String> {
    let dir = store.directory().map(std::path::Path::to_path_buf);
    tauri::async_runtime::spawn_blocking(move || snapshots::delete_snapshot(dir.as_deref(), &id))
        .await
        .map_err(|e| e.to_string())?
}

fn collect_capture_timeline_events(app: &tauri::AppHandle) -> Vec<snapshots::TimelineEvent> {
    let Some(bb) = app.try_state::<Arc<game_blackbox::BlackboxEngine>>() else {
        return Vec::new();
    };
    bb.status()
        .incidents
        .into_iter()
        .map(|inc| {
            let sev = if inc.metrics.stutter_count >= 5
                || inc.metrics.thermal_throttle_samples > 0
                || inc.metrics.power_throttle_samples > 0
            {
                "warn"
            } else {
                "info"
            };
            snapshots::TimelineEvent {
                id: format!("cap-{}", inc.id),
                timestamp_ms: inc.stamped_at_ms,
                date_label: String::new(),
                category: "capture",
                severity: sev,
                title: format!("Capture: {} ({})", inc.label, inc.metrics.dominant_app),
                detail: format!(
                    "{} · Avg {} FPS · {} stutter(s){}",
                    inc.trigger,
                    inc.metrics
                        .avg_fps
                        .map(|f| format!("{f:.0}"))
                        .unwrap_or_else(|| "—".into()),
                    inc.metrics.stutter_count,
                    if inc.fix_tag.is_empty() {
                        String::new()
                    } else {
                        format!(" · Change: {}", inc.fix_tag)
                    }
                ),
                correlated_with: None,
            }
        })
        .collect()
}

#[tauri::command]
async fn snapshots_timeline(
    app: tauri::AppHandle,
    store: State<'_, Arc<preferences::Store>>,
    days: Option<u32>,
) -> Result<snapshots::ChangeTimeline, String> {
    let dir = store.directory().map(std::path::Path::to_path_buf);
    let capture_events = collect_capture_timeline_events(&app);
    let lookback = days.unwrap_or(30);
    tauri::async_runtime::spawn_blocking(move || {
        snapshots::build_timeline(dir.as_deref(), lookback, capture_events)
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn snapshots_timeline_markdown(
    app: tauri::AppHandle,
    store: State<'_, Arc<preferences::Store>>,
    days: Option<u32>,
) -> Result<String, String> {
    let dir = store.directory().map(std::path::Path::to_path_buf);
    let capture_events = collect_capture_timeline_events(&app);
    let lookback = days.unwrap_or(30);
    tauri::async_runtime::spawn_blocking(move || {
        let tl = snapshots::build_timeline(dir.as_deref(), lookback, capture_events);
        let raw = snapshots::format_timeline_markdown(&tl);
        let user_profile = std::env::var("USERPROFILE").ok();
        let hostname = std::env::var("COMPUTERNAME").ok();
        redact_diagnostic_text(&raw, user_profile.as_deref(), hostname.as_deref())
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn snapshots_get_auto_config(
    store: State<'_, Arc<preferences::Store>>,
) -> Result<snapshots::AutoSnapshotConfig, String> {
    let dir = store.directory().map(std::path::Path::to_path_buf);
    tauri::async_runtime::spawn_blocking(move || snapshots::load_auto_config(dir.as_deref()))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn snapshots_set_auto_config(
    store: State<'_, Arc<preferences::Store>>,
    enabled: bool,
    interval_hours: u32,
    max_keep: usize,
) -> Result<snapshots::AutoSnapshotConfig, String> {
    let dir = store.directory().map(std::path::Path::to_path_buf);
    tauri::async_runtime::spawn_blocking(move || {
        snapshots::save_auto_config(
            dir.as_deref(),
            snapshots::AutoSnapshotConfig {
                enabled,
                interval_hours,
                max_keep,
                last_auto_ms: None,
            },
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn ssh_certs_state() -> Result<ssh_certs::SshCertsState, String> {
    tauri::async_runtime::spawn_blocking(ssh_certs::load_state)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn ssh_certs_action(action: ssh_certs::SshCertsAction) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || ssh_certs::execute(action))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn backup_state(mgr: State<'_, Arc<backup_sync::BackupManager>>) -> backup_sync::BackupState {
    mgr.snapshot()
}

#[tauri::command]
async fn backup_action(
    mgr: State<'_, Arc<backup_sync::BackupManager>>,
    action: backup_sync::BackupAction,
) -> Result<(backup_sync::BackupState, String), String> {
    let mgr = mgr.inner().clone();
    tauri::async_runtime::spawn_blocking(move || mgr.execute(action))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn security_audit() -> Result<security_repair::SecurityPosture, String> {
    tauri::async_runtime::spawn_blocking(security_repair::audit)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn security_repair_action(action: security_repair::RepairAction) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || security_repair::run_repair(action))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn docker_state() -> Result<docker_services::DockerState, String> {
    tauri::async_runtime::spawn_blocking(docker_services::load_state)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn docker_action(action: docker_services::DockerAction) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || docker_services::execute(action))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn installed_apps_list() -> Result<Vec<installed_apps::InstalledApp>, String> {
    tauri::async_runtime::spawn_blocking(installed_apps::list)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn installed_apps_action(action: installed_apps::AppAction) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || installed_apps::execute(action))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn steam_profile_load(
    dashboard: State<'_, Arc<Dashboard>>,
    store: State<'_, Arc<preferences::Store>>,
    query: Option<String>,
) -> Result<steam_profile::SteamSnapshot, String> {
    if dashboard.smoke_test {
        return Ok(steam_profile::SteamSnapshot {
            provider: "steam".into(),
            steam_installed: false,
            steam_path: None,
            has_api_key: false,
            data_source: "Smoke Test".into(),
            warning: None,
            local_accounts: Vec::new(),
            bookmarks: Vec::new(),
            profile: None,
            metrics: steam_profile::SteamLibraryMetrics::default(),
            games: Vec::new(),
        });
    }
    let dir = store.directory().map(std::path::Path::to_path_buf);
    tauri::async_runtime::spawn_blocking(move || {
        steam_profile::load_snapshot(dir.as_deref(), query.as_deref())
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn steam_profile_action(
    dashboard: State<'_, Arc<Dashboard>>,
    store: State<'_, Arc<preferences::Store>>,
    action: steam_profile::SteamAction,
) -> Result<String, String> {
    if dashboard.smoke_test {
        return Ok("Steam actions disabled during smoke test.".into());
    }
    let dir = store.directory().map(std::path::Path::to_path_buf);
    tauri::async_runtime::spawn_blocking(move || steam_profile::execute(dir.as_deref(), action))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn game_stores_load(
    dashboard: State<'_, Arc<Dashboard>>,
    store: State<'_, Arc<preferences::Store>>,
) -> Result<game_stores::GameStoresSnapshot, String> {
    if dashboard.smoke_test {
        return Ok(game_stores::GameStoresSnapshot {
            stores: Vec::new(),
            total_installed: 0,
            total_installed_bytes: 0,
        });
    }
    let dir = store.directory().map(std::path::Path::to_path_buf);
    tauri::async_runtime::spawn_blocking(move || game_stores::load_snapshot(dir.as_deref()))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn game_stores_action(
    dashboard: State<'_, Arc<Dashboard>>,
    store: State<'_, Arc<preferences::Store>>,
    action: game_stores::GameStoreAction,
) -> Result<String, String> {
    if dashboard.smoke_test {
        return Ok("Game store actions disabled during smoke test.".into());
    }
    let dir = store.directory().map(std::path::Path::to_path_buf);
    tauri::async_runtime::spawn_blocking(move || game_stores::execute(dir.as_deref(), action))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn check_gpu_driver_update(
    gpu_name: String,
    driver_version: String,
) -> Result<devices::GpuDriverUpdateInfo, String> {
    tauri::async_runtime::spawn_blocking(move || {
        devices::check_gpu_driver_update(&gpu_name, &driver_version)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn open_gpu_driver_url(url: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || devices::open_gpu_driver_url(&url))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn open_board_manual_search(model: String) -> Result<String, String> {
    let trimmed = model.trim();
    if trimmed.is_empty() {
        return Err("Enter a motherboard model name first.".into());
    }
    let mut encoded = String::with_capacity(trimmed.len() + 16);
    for b in trimmed.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.') {
            encoded.push(b as char);
        } else if b == b' ' {
            encoded.push('+');
        } else {
            encoded.push_str(&format!("%{b:02X}"));
        }
    }
    let url =
        format!("https://www.google.com/search?q={encoded}+motherboard+specifications+manual");
    tauri::async_runtime::spawn_blocking(move || {
        dashboard_actions::shell_open(&url, None, false)?;
        Ok(format!("Opened specs & manual search for '{model}'."))
    })
    .await
    .map_err(|e| e.to_string())?
}

fn sanitize_board_key(raw: &str) -> Result<String, String> {
    let clean: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .take(64)
        .collect();
    if clean.is_empty() {
        return Err("Invalid motherboard layout key.".into());
    }
    Ok(clean)
}

fn board_layouts_dir(store: &preferences::Store) -> Result<std::path::PathBuf, String> {
    let base = store
        .directory()
        .ok_or_else(|| "App data directory unavailable.".to_string())?;
    Ok(base.join("board-layouts"))
}

#[tauri::command]
async fn board_map_load(
    store: State<'_, Arc<preferences::Store>>,
    board_key: String,
) -> Result<Option<String>, String> {
    let clean = sanitize_board_key(&board_key)?;
    let path = board_layouts_dir(&store)?.join(format!("{clean}.json"));
    if !path.is_file() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("Failed reading board layout '{}': {e}", path.display()))?;
    Ok(Some(text))
}

#[tauri::command]
async fn board_map_save(
    store: State<'_, Arc<preferences::Store>>,
    board_key: String,
    json: String,
) -> Result<String, String> {
    let clean = sanitize_board_key(&board_key)?;
    if json.len() > 262_144 {
        return Err("Board layout JSON exceeds 256 KB limit.".into());
    }
    serde_json::from_str::<serde_json::Value>(&json)
        .map_err(|e| format!("Invalid board layout JSON: {e}"))?;
    let dir = board_layouts_dir(&store)?;
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Failed creating '{}': {e}", dir.display()))?;
    let path = dir.join(format!("{clean}.json"));
    secrets::write_bytes_atomic(&path, json.as_bytes());
    Ok(path.display().to_string())
}

#[tauri::command]
async fn board_map_open_folder(
    store: State<'_, Arc<preferences::Store>>,
) -> Result<String, String> {
    let dir = board_layouts_dir(&store)?;
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Failed creating '{}': {e}", dir.display()))?;
    dashboard_actions::open_directory(&dir)?;
    Ok(dir.display().to_string())
}

#[tauri::command]
async fn board_map_export_file(
    window: tauri::WebviewWindow,
    dashboard: State<'_, Arc<Dashboard>>,
    store: State<'_, Arc<preferences::Store>>,
    board_key: String,
    json: String,
) -> Result<Option<String>, String> {
    if dashboard.smoke_test {
        return Ok(None);
    }
    let clean = sanitize_board_key(&board_key)?;
    if json.len() > 262_144 {
        return Err("Board layout JSON exceeds 256 KB limit.".into());
    }
    serde_json::from_str::<serde_json::Value>(&json)
        .map_err(|e| format!("Invalid board layout JSON: {e}"))?;
    let dir = board_layouts_dir(&store)?;
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Failed creating '{}': {e}", dir.display()))?;
    let owner = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    let initial = dir.join(format!("{clean}.json"));
    tauri::async_runtime::spawn_blocking(move || {
        let Some(path) = app_settings::pick(owner, initial, app_settings::Picker::BoardLayoutSave)?
        else {
            return Ok(None);
        };
        secrets::write_bytes_atomic(&path, json.as_bytes());
        Ok(Some(path.display().to_string()))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn board_map_import_file(
    window: tauri::WebviewWindow,
    dashboard: State<'_, Arc<Dashboard>>,
    store: State<'_, Arc<preferences::Store>>,
) -> Result<Option<String>, String> {
    if dashboard.smoke_test {
        return Ok(None);
    }
    let dir = board_layouts_dir(&store)?;
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Failed creating '{}': {e}", dir.display()))?;
    let owner = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    tauri::async_runtime::spawn_blocking(move || {
        let Some(path) = app_settings::pick(owner, dir, app_settings::Picker::BoardLayoutOpen)?
        else {
            return Ok(None);
        };
        let meta = std::fs::metadata(&path)
            .map_err(|e| format!("Failed inspecting '{}': {e}", path.display()))?;
        if meta.len() > 262_144 {
            return Err("Selected layout JSON exceeds 256 KB limit.".into());
        }
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("Failed reading '{}': {e}", path.display()))?;
        serde_json::from_str::<serde_json::Value>(&text)
            .map_err(|e| format!("Invalid board layout JSON: {e}"))?;
        Ok(Some(text))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn install_gpu_driver(url: String, version: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || devices::install_gpu_driver(&url, &version))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn phone_link_snapshot(
    dashboard: State<'_, Arc<Dashboard>>,
) -> Result<phone_link::PhoneLinkSnapshot, String> {
    if dashboard.smoke_test {
        return Ok(phone_link::PhoneLinkSnapshot {
            adb_available: false,
            scrcpy_available: false,
            adb_path: None,
            scrcpy_path: None,
            devices: Vec::new(),
            status_note: "Phone Link disabled during smoke test.".into(),
        });
    }
    tauri::async_runtime::spawn_blocking(phone_link::snapshot)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn phone_link_action(
    dashboard: State<'_, Arc<Dashboard>>,
    store: State<'_, Arc<preferences::Store>>,
    action: phone_link::PhoneLinkAction,
) -> Result<String, String> {
    if dashboard.smoke_test {
        return Ok("Phone Link actions disabled during smoke test.".into());
    }
    let dir = store.directory().map(std::path::Path::to_path_buf);
    tauri::async_runtime::spawn_blocking(move || phone_link::execute(dir.as_deref(), action))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn update_center_scan(
    store: State<'_, Arc<preferences::Store>>,
) -> Result<update_center::UpdateScan, String> {
    let dir = store.directory().map(std::path::Path::to_path_buf);
    tauri::async_runtime::spawn_blocking(move || update_center::scan(dir.as_deref()))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn update_center_action(
    app: tauri::AppHandle,
    store: State<'_, Arc<preferences::Store>>,
    action: update_center::UpdateAction,
) -> Result<String, String> {
    let dir = store.directory().map(std::path::Path::to_path_buf);
    tauri::async_runtime::spawn_blocking(move || {
        update_center::execute_with_progress(dir.as_deref(), action, &move |ev| {
            let _ = tauri::Emitter::emit(&app, "update-center-progress", &ev);
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn homelab_list(mgr: State<'_, Arc<homelab::HomelabManager>>) -> Vec<homelab::HomelabNode> {
    mgr.list()
}

#[tauri::command]
async fn homelab_action(
    mgr: State<'_, Arc<homelab::HomelabManager>>,
    action: homelab::HomelabAction,
) -> Result<(Vec<homelab::HomelabNode>, String), String> {
    let mgr = mgr.inner().clone();
    tauri::async_runtime::spawn_blocking(move || mgr.execute(action))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn proxmox_action(
    mgr: State<'_, Arc<homelab::HomelabManager>>,
    action: proxmox::ProxmoxAction,
) -> Result<proxmox::ProxmoxResponse, String> {
    let mgr = mgr.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let overview_id = match &action {
            proxmox::ProxmoxAction::Overview { id } => Some(id.clone()),
            _ => None,
        };
        let conn = match action.node_id() {
            Some(id) => Some(mgr.proxmox_connection(id)?),
            None => None,
        };
        match proxmox::execute(conn.as_ref(), action) {
            Ok(mut resp) => {
                if let Some(ov_id) = overview_id {
                    let disc_mac = resp
                        .data
                        .get("discoveredMac")
                        .and_then(|v| v.as_str())
                        .map(str::to_owned);
                    let updated =
                        mgr.mark_live_status(&ov_id, true, &resp.message, disc_mac.as_deref());
                    let saved_mac = updated
                        .iter()
                        .find(|n| n.id == ov_id)
                        .and_then(|n| n.mac_address.clone());
                    if let Some(obj) = resp.data.as_object_mut() {
                        if let Some(mac) = saved_mac {
                            obj.insert("savedMac".into(), serde_json::json!(mac));
                        }
                        if let Ok(val) = serde_json::to_value(&updated) {
                            obj.insert("homelabNodes".into(), val);
                        }
                    }
                }
                Ok(resp)
            }
            Err(err) => {
                if let Some(ov_id) = overview_id {
                    let _ = mgr.mark_live_status(&ov_id, false, &err, None);
                }
                Err(err)
            }
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn truenas_action(
    mgr: State<'_, Arc<homelab::HomelabManager>>,
    action: truenas::TrueNasAction,
) -> Result<truenas::TrueNasResponse, String> {
    let mgr = mgr.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let conn = mgr.server_connection(action.node_id(), "truenas", 443, "TrueNAS")?;
        truenas::execute(&conn, action)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn opnsense_action(
    mgr: State<'_, Arc<homelab::HomelabManager>>,
    action: opnsense::OpnSenseAction,
) -> Result<opnsense::OpnSenseResponse, String> {
    let mgr = mgr.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let conn = mgr.server_connection(action.node_id(), "opnsense", 443, "OPNsense")?;
        opnsense::execute(&conn, action)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn home_assistant_action(
    mgr: State<'_, Arc<homelab::HomelabManager>>,
    rules: State<'_, Arc<home_assistant::HaRuleStore>>,
    action: home_assistant::HomeAssistantAction,
) -> Result<home_assistant::HomeAssistantResponse, String> {
    let mgr = mgr.inner().clone();
    let rules = rules.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let conn = match &action {
            home_assistant::HomeAssistantAction::TestRule { rule_id } => {
                let rule = rules
                    .list()
                    .into_iter()
                    .find(|r| r.id == *rule_id)
                    .ok_or("Rule not found.")?;
                Some(mgr.server_connection(
                    &rule.server_id,
                    "homeassistant",
                    8123,
                    "Home Assistant",
                )?)
            }
            _ => match action.node_id() {
                Some(id) => {
                    Some(mgr.server_connection(id, "homeassistant", 8123, "Home Assistant")?)
                }
                None => None,
            },
        };
        home_assistant::execute(conn.as_ref(), &rules, action)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn creator_studio_action(
    mgr: State<'_, Arc<creator_studio::CreatorManager>>,
    action: creator_studio::CreatorAction,
) -> Result<creator_studio::CreatorResponse, String> {
    let mgr = mgr.inner().clone();
    tauri::async_runtime::spawn_blocking(move || mgr.execute(action))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn camera_control_action(
    mgr: State<'_, Arc<camera_control::CameraManager>>,
    action: camera_control::CameraAction,
) -> Result<camera_control::CameraResponse, String> {
    let mgr = mgr.inner().clone();
    tauri::async_runtime::spawn_blocking(move || mgr.execute(action))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn windows_system_snapshot(
    mgr: State<'_, Arc<windows_system::WindowsSystemManager>>,
) -> Result<windows_system::WindowsSystemSnapshot, String> {
    let mgr = mgr.inner().clone();
    tauri::async_runtime::spawn_blocking(move || mgr.snapshot())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn windows_system_action(
    mgr: State<'_, Arc<windows_system::WindowsSystemManager>>,
    action: windows_system::WindowsSystemAction,
) -> Result<windows_system::WindowsSystemResponse, String> {
    let mgr = mgr.inner().clone();
    tauri::async_runtime::spawn_blocking(move || mgr.execute(action))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn obs_action(
    mgr: State<'_, Arc<obs_ws::ObsManager>>,
    action: obs_ws::ObsAction,
) -> Result<obs_ws::ObsResponse, String> {
    let mgr = mgr.inner().clone();
    tauri::async_runtime::spawn_blocking(move || mgr.execute(action))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn creator_on_air_orchestrate(
    active: bool,
    obs: State<'_, Arc<obs_ws::ObsManager>>,
    creator: State<'_, Arc<creator_studio::CreatorManager>>,
    camera: State<'_, Arc<camera_control::CameraManager>>,
    thermal: State<'_, Arc<thermal::ThermalEngine>>,
) -> Result<serde_json::Value, String> {
    let cfg = obs.config_for_ui();
    let creator = creator.inner().clone();
    let camera = camera.inner().clone();
    let thermal = thermal.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut actions_taken: Vec<String> = Vec::new();
        if cfg.auto_quiet_fans {
            let preset = if active {
                if cfg.quiet_thermal_preset.trim().is_empty() {
                    "silent".to_owned()
                } else {
                    cfg.quiet_thermal_preset.clone()
                }
            } else {
                "balanced".to_owned()
            };
            if thermal
                .execute(thermal::ThermalAction::ApplyPreset {
                    preset: preset.clone(),
                })
                .is_ok()
            {
                actions_taken.push(format!("Fans → {preset}"));
            }
        }
        if cfg.auto_key_lights
            && let Ok(msg) = creator.set_all_lights_power(active)
        {
            actions_taken.push(msg);
        }
        if active
            && let Ok(Some(msg)) = camera.apply_on_air_preset()
        {
            actions_taken.push(msg);
        }
        Ok(serde_json::json!({
            "active": active,
            "streamerMode": cfg.auto_streamer_mode && active,
            "actions": actions_taken,
        }))
    })
    .await
    .map_err(|e| e.to_string())?
}

struct MainMeshHost {
    app: tauri::AppHandle,
    state: Arc<Dashboard>,
    hub: Arc<telemetry_hub::TelemetryHub>,
    alerts: Arc<smart_alerts::AlertsEngine>,
    profiles: Arc<profiles::ProfileManager>,
    rgb: Arc<rgb_studio::RgbEngine>,
}

impl lan_mesh::MeshHostCallbacks for MainMeshHost {
    fn local_telemetry(&self) -> lan_mesh::PeerTelemetrySnapshot {
        let f = self.hub.latest();
        let active_profile = self.profiles.snapshot().active_id;
        lan_mesh::PeerTelemetrySnapshot {
            cpu_pct: f.cpu_pct,
            cpu_temp_c: f.cpu_temp_c,
            gpu_temp_c: f.gpu_temp_c,
            gpu_power_w: f.gpu_power_w,
            ram_pct: f.ram_pct,
            rx_bps: f.rx_bps,
            tx_bps: f.tx_bps,
            min_drive_free_pct: f.min_drive_free_pct,
            uptime_hours: windows_uptime_hours(),
            pending_reboot: false,
            active_profile,
            version: env!("CARGO_PKG_VERSION").to_owned(),
            active_alerts_count: self.alerts.unread_count(),
            rustdesk_id: lan_mesh::local_rustdesk_id(),
            rustdesk_direct_ip: lan_mesh::local_rustdesk_direct_ip(),
            pending_shutdown_remaining_sec: None,
            device_name: None,
        }
    }

    fn local_diagx_brief(&self) -> lan_mesh::RemoteDiagxBrief {
        let guard = lock_or_recover(&self.state.diagnostics_report);
        let Some(rep) = guard.as_ref() else {
            return lan_mesh::RemoteDiagxBrief {
                score: None,
                grade: "Not scanned yet".into(),
                ..Default::default()
            };
        };
        let critical_count = rep.events.iter().filter(|e| e.record.level == 1).count();
        let error_count = rep.events.iter().filter(|e| e.record.level == 2).count();
        let score = 100u32
            .saturating_sub((critical_count as u32).saturating_mul(15).min(45))
            .saturating_sub((error_count as u32).saturating_mul(2).min(30));
        let grade = if score >= 85 {
            "Healthy"
        } else if score >= 65 {
            "Advisory"
        } else {
            "Degraded"
        };
        let recent_events = rep
            .events
            .iter()
            .filter(|e| e.record.level <= 2)
            .take(6)
            .map(|e| {
                format!(
                    "{} ({}): {}",
                    e.record.provider, e.record.event_id, e.summary
                )
            })
            .collect();
        lan_mesh::RemoteDiagxBrief {
            score: Some(score),
            grade: grade.to_owned(),
            critical_count,
            error_count,
            crash_headline: rep
                .last_crash
                .as_ref()
                .map(|c| format!("{} (Event {})", c.provider, c.event_id)),
            recent_events,
        }
    }

    fn on_forwarded_alert(&self, peer_name: &str, rule_name: &str, severity: &str, message: &str) {
        self.alerts
            .record_external_alert(&format!("[{peer_name}] {rule_name}"), severity, message);
    }

    fn on_sync_request(
        &self,
        _peer_name: &str,
        rgb_preset: Option<&str>,
        profile_id: Option<&str>,
    ) -> Result<String, String> {
        let mut parts = Vec::new();
        if let Some(id) = profile_id.map(str::trim).filter(|s| !s.is_empty()) {
            let (_, msg) = self
                .profiles
                .execute(profiles::ProfileAction::Activate { id: id.to_owned() })?;
            parts.push(msg);
        }
        if let Some(preset) = rgb_preset.map(str::trim).filter(|s| !s.is_empty()) {
            let _ = self.rgb.execute(rgb_studio::RgbAction::ApplyPreset {
                id: preset.to_owned(),
            })?;
            parts.push(format!("RGB preset '{preset}'"));
        }
        if parts.is_empty() {
            Ok("Sync acknowledged".into())
        } else {
            Ok(parts.join(" + "))
        }
    }

    fn on_clipboard_received(&self, _peer_name: &str, text: &str) -> Result<(), String> {
        lan_mesh::write_windows_clipboard_text(text)
    }

    fn on_file_received(&self, peer_name: &str, saved_path: &std::path::Path) {
        self.alerts.record_external_alert(
            &format!("LAN File Drop from {peer_name}"),
            "info",
            &format!("Saved to {}", saved_path.display()),
        );
    }

    fn on_chat_received(&self, peer_name: &str, text: &str) {
        use tauri::Emitter;
        self.alerts.record_external_alert(
            &format!("💬 LAN Message from {peer_name}"),
            "info",
            text,
        );
        let _ = self.app.emit(
            "lan-mesh-chat",
            serde_json::json!({ "from": peer_name, "text": text }),
        );
        smart_alerts::send_windows_chat_toast(
            &format!("💬 {peer_name} (CoreWatch LAN Mesh)"),
            text,
        );
    }

    fn on_lock_requested(&self, peer_name: &str) -> Result<(), String> {
        use std::os::windows::process::CommandExt;
        let status = std::process::Command::new("rundll32.exe")
            .args(["user32.dll,LockWorkStation"])
            .creation_flags(0x0800_0000)
            .status()
            .map_err(|e| format!("Failed invoking LockWorkStation: {e}"))?;
        if !status.success() {
            return Err("LockWorkStation returned non-zero status.".into());
        }
        self.alerts.record_external_alert(
            &format!("🔒 Workstation locked by {peer_name}"),
            "warn",
            "Remote lock executed via paired LAN Mesh peer.",
        );
        Ok(())
    }

    fn on_shutdown_requested(&self, peer_name: &str, delay_seconds: u32) -> Result<(), String> {
        use std::os::windows::process::CommandExt;
        let delay_secs = delay_seconds.clamp(5, 86_400);
        let secs_str = delay_secs.to_string();
        let comment = format!("RustCoreWatch LAN Mesh shutdown requested by {peer_name}");
        let status = std::process::Command::new("shutdown.exe")
            .args(["/s", "/t", &secs_str, "/c", &comment])
            .creation_flags(0x0800_0000)
            .status()
            .map_err(|e| format!("Failed invoking shutdown.exe: {e}"))?;
        if !status.success() {
            return Err("shutdown.exe returned non-zero status.".into());
        }
        let detail = if delay_secs >= 60 {
            format!(
                "Windows shutdown scheduled in {} minute(s) via paired LAN Mesh peer.",
                delay_secs / 60
            )
        } else {
            format!("Graceful {delay_secs}s Windows shutdown initiated via paired LAN Mesh peer.")
        };
        self.alerts.record_external_alert(
            &format!("⏻ Shutdown scheduled by {peer_name}"),
            "crit",
            &detail,
        );
        let _ = tauri::Emitter::emit_to(&self.app, "main", "lan-mesh-shutdown-changed", ());
        Ok(())
    }

    fn on_shutdown_cancel_requested(&self, actor: &str) -> Result<(), String> {
        use std::os::windows::process::CommandExt;
        let status = std::process::Command::new("shutdown.exe")
            .args(["/a"])
            .creation_flags(0x0800_0000)
            .status()
            .map_err(|e| format!("Failed invoking shutdown.exe /a: {e}"))?;
        // Exit code 1116 (ERROR_NO_SHUTDOWN_IN_PROGRESS) is safe to treat as already aborted.
        if !status.success() && status.code() != Some(1116) {
            return Err(format!(
                "shutdown.exe /a returned exit code {:?}.",
                status.code()
            ));
        }
        self.alerts.record_external_alert(
            "✅ Scheduled shutdown cancelled",
            "ok",
            &format!("Windows shutdown timer aborted by {actor}."),
        );
        let _ = tauri::Emitter::emit_to(&self.app, "main", "lan-mesh-shutdown-changed", ());
        Ok(())
    }

    fn on_update_offered(
        &self,
        update: &lan_mesh::PendingLanUpdate,
        cancel: Arc<AtomicBool>,
    ) {
        let ver_label = if update.version.is_empty() {
            String::new()
        } else {
            format!(" (v{})", update.version)
        };
        let mb = update.size_bytes as f64 / (1024.0 * 1024.0);
        let detail = format!(
            "{}{} · {:.1} MB · SHA-256 verified. Auto-closing RustCoreWatch to install and relaunch.",
            update.filename, ver_label, mb
        );
        self.alerts.record_external_alert(
            &format!("⬆️ Update ready from {}", update.from_peer),
            "info",
            &detail,
        );
        let _ = tauri::Emitter::emit_to(&self.app, "main", "lan-mesh-update-changed", ());
        if let Some(window) = self.app.get_webview_window("main") {
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
        }
        let app = self.app.clone();
        let expected_id = update.id.clone();
        let wait_ms = update
            .auto_apply_at_ms
            .map(|target| {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                target.saturating_sub(now)
            })
            .unwrap_or(5_000);
        let _ = thread::Builder::new()
            .name("corewatch-lan-update-auto".into())
            .spawn(move || {
                let deadline = Instant::now() + Duration::from_millis(wait_ms);
                while Instant::now() < deadline {
                    if cancel.load(Ordering::Acquire) {
                        return;
                    }
                    thread::sleep(Duration::from_millis(100));
                }
                if cancel.load(Ordering::Acquire) {
                    return;
                }
                if let Some(mesh) = app.try_state::<Arc<lan_mesh::LanMeshEngine>>()
                    && mesh
                        .pending_update()
                        .is_some_and(|cur| cur.id == expected_id)
                {
                    let _ = execute_verified_update_and_exit(&app, mesh.inner());
                }
            });
    }
}

fn execute_verified_update_and_exit(
    app: &tauri::AppHandle,
    mesh: &Arc<lan_mesh::LanMeshEngine>,
) -> Result<String, String> {
    if EXIT_REQUESTED.load(Ordering::Acquire) {
        return Ok("Update install already in progress…".into());
    }
    let (upd, path) = mesh.prepare_pending_update_launch()?;
    if EXIT_REQUESTED.swap(true, Ordering::AcqRel) {
        return Ok("Update install already in progress…".into());
    }
    let _ = tauri::Emitter::emit_to(app, "main", "lan-mesh-update-changed", ());
    let bounds = capture_main_window_bounds(app);
    popouts::close_all(app);
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
    }
    let handle = app.clone();
    let _ = thread::Builder::new()
        .name("corewatch-lan-update-handoff".into())
        .spawn(move || {
            if let Some(bounds) = bounds
                && let Some(store) = handle.try_state::<Arc<preferences::Store>>()
            {
                let mut changes = preferences::Changes::default();
                changes.window_bounds = Some(bounds);
                let _ = store.update(changes, |_| ());
            }
            thread::sleep(Duration::from_millis(120));
            release_single_instance_mutex();
            perform_safe_shutdown(&handle);
            let _ = std::process::Command::new(&path)
                .args([
                    "/SILENT",
                    "/CLOSEAPPLICATIONS",
                    "/FORCECLOSEAPPLICATIONS",
                    "/NORESTART",
                    "/RELAUNCH=1",
                ])
                .spawn();
            std::process::exit(0);
        });
    Ok(format!(
        "Verified '{}' — closing RustCoreWatch to install and relaunch.",
        upd.filename
    ))
}

#[tauri::command]
fn lan_mesh_state(mesh: State<'_, Arc<lan_mesh::LanMeshEngine>>) -> lan_mesh::LanMeshState {
    mesh.snapshot()
}

#[tauri::command]
fn lan_mesh_active_peer(
    mesh: State<'_, Arc<lan_mesh::LanMeshEngine>>,
) -> Option<lan_mesh::ActivePeerNotice> {
    mesh.active_peer_banner()
}

#[tauri::command]
fn lan_mesh_pending_shutdown(
    mesh: State<'_, Arc<lan_mesh::LanMeshEngine>>,
) -> Option<lan_mesh::PendingShutdownNotice> {
    mesh.pending_shutdown_banner()
}

#[tauri::command]
fn lan_mesh_pending_update(
    mesh: State<'_, Arc<lan_mesh::LanMeshEngine>>,
) -> Option<lan_mesh::PendingLanUpdate> {
    mesh.pending_update()
}

#[tauri::command]
async fn lan_mesh_apply_update(
    app: tauri::AppHandle,
    mesh: State<'_, Arc<lan_mesh::LanMeshEngine>>,
) -> Result<String, String> {
    let mesh = mesh.inner().clone();
    tauri::async_runtime::spawn_blocking(move || execute_verified_update_and_exit(&app, &mesh))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn lan_mesh_action(
    mesh: State<'_, Arc<lan_mesh::LanMeshEngine>>,
    action: lan_mesh::LanMeshAction,
) -> Result<(lan_mesh::LanMeshState, String), String> {
    let mesh = mesh.inner().clone();
    tauri::async_runtime::spawn_blocking(move || mesh.execute(action))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn wsl_state() -> Result<wsl::WslState, String> {
    tauri::async_runtime::spawn_blocking(wsl::load_state)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn wsl_action(action: wsl::WslAction) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || wsl::execute(action))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn sharing_list() -> Result<sharing::SharingState, String> {
    tauri::async_runtime::spawn_blocking(sharing::list)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn sharing_action(
    action: sharing::SharingAction,
) -> Result<(sharing::SharingState, String), String> {
    tauri::async_runtime::spawn_blocking(move || sharing::execute(action))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn devices_scan() -> Result<devices_tree::DevicesReport, String> {
    tauri::async_runtime::spawn_blocking(devices_tree::scan)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn devices_action(action: devices_tree::DeviceAction) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || devices_tree::execute(action))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn peripheral_recovery_snapshot() -> Result<peripheral_recovery::PeripheralRecoverySnapshot, String> {
    tauri::async_runtime::spawn_blocking(peripheral_recovery::snapshot)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn peripheral_recovery_action(
    action: peripheral_recovery::PeripheralRecoveryAction,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || peripheral_recovery::execute(action))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn organizer_state(
    mgr: State<'_, Arc<file_organizer::OrganizerManager>>,
) -> file_organizer::OrganizerState {
    mgr.snapshot()
}

#[tauri::command]
async fn organizer_action(
    mgr: State<'_, Arc<file_organizer::OrganizerManager>>,
    action: file_organizer::OrganizerAction,
) -> Result<file_organizer::OrganizerResult, String> {
    let mgr = mgr.inner().clone();
    tauri::async_runtime::spawn_blocking(move || mgr.execute(action))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn app_installer_catalog() -> Vec<app_installer::CatalogApp> {
    app_installer::catalog()
}

#[tauri::command]
async fn app_installer_managers() -> Result<Vec<app_installer::PackageManagerInfo>, String> {
    tauri::async_runtime::spawn_blocking(app_installer::package_managers)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn app_installer_action(
    action: app_installer::InstallerAction,
) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || match action {
        app_installer::InstallerAction::Search { query, manager } => {
            serde_json::to_value(app_installer::search(&query, manager.as_deref())?)
                .map_err(|e| e.to_string())
        }
        app_installer::InstallerAction::InstallBatch { ids, manager } => {
            serde_json::to_value(app_installer::install_batch(&ids, manager.as_deref())?)
                .map_err(|e| e.to_string())
        }
        app_installer::InstallerAction::InstallManager { manager } => {
            serde_json::to_value(app_installer::install_manager(&manager)?)
                .map_err(|e| e.to_string())
        }
        app_installer::InstallerAction::Uninstall {
            id,
            installed_app_id,
        } => serde_json::to_value(app_installer::uninstall_app(
            &id,
            installed_app_id.as_deref(),
        )?)
        .map_err(|e| e.to_string()),
        app_installer::InstallerAction::ExportBundle => {
            serde_json::to_value(app_installer::export_bundle()?).map_err(|e| e.to_string())
        }
        app_installer::InstallerAction::Launch { target } => {
            serde_json::to_value(app_installer::launch_app(&target)?).map_err(|e| e.to_string())
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn github_state(
    store: State<'_, Arc<preferences::Store>>,
) -> Result<github::GitHubState, String> {
    let root = store.state().settings.directories.projects_root;
    let data_dir = store.directory().map(std::path::Path::to_path_buf);
    tauri::async_runtime::spawn_blocking(move || github::scan_repos(&root, data_dir.as_deref()))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn github_action(
    store: State<'_, Arc<preferences::Store>>,
    action: github::GitHubAction,
) -> Result<String, String> {
    let dirs = store.state().settings.directories;
    let data_dir = store.directory().map(std::path::Path::to_path_buf);
    tauri::async_runtime::spawn_blocking(move || {
        github::execute(
            action,
            &dirs.projects_root,
            &dirs.editor_path,
            data_dir.as_deref(),
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn jira_config(mgr: State<'_, Arc<jira::JiraManager>>) -> jira::JiraPublicConfig {
    mgr.public_config()
}

#[tauri::command]
async fn jira_action(
    mgr: State<'_, Arc<jira::JiraManager>>,
    action: jira::JiraAction,
) -> Result<jira::JiraResponse, String> {
    let mgr = mgr.inner().clone();
    tauri::async_runtime::spawn_blocking(move || mgr.execute(action))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn wifi_analyzer_scan(
    active_scan: Option<bool>,
) -> Result<wifi_analyzer::WifiAnalyzerReport, String> {
    let trigger = active_scan.unwrap_or(true);
    tauri::async_runtime::spawn_blocking(move || wifi_analyzer::scan(trigger))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn wifi_open_location_settings() -> Result<(), String> {
    wifi_analyzer::open_location_settings()
}

#[tauri::command]
async fn pick_folder(
    window: tauri::WebviewWindow,
    dashboard: State<'_, Arc<Dashboard>>,
    initial: Option<String>,
) -> Result<Option<String>, String> {
    if dashboard.smoke_test {
        return Ok(None);
    }
    let owner = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    let start = initial
        .filter(|s| !s.trim().is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("USERPROFILE")
                .map(std::path::PathBuf::from)
                .unwrap_or_default()
        });
    tauri::async_runtime::spawn_blocking(move || {
        Ok(
            app_settings::pick(owner, start, app_settings::Picker::Directory)?
                .map(|p| p.to_string_lossy().into_owned()),
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn pick_file(
    window: tauri::WebviewWindow,
    dashboard: State<'_, Arc<Dashboard>>,
    initial: Option<String>,
) -> Result<Option<String>, String> {
    if dashboard.smoke_test {
        return Ok(None);
    }
    let owner = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    let start = initial
        .filter(|s| !s.trim().is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("USERPROFILE")
                .map(std::path::PathBuf::from)
                .unwrap_or_default()
        });
    tauri::async_runtime::spawn_blocking(move || {
        Ok(
            app_settings::pick(owner, start, app_settings::Picker::AnyFile)?
                .map(|p| p.to_string_lossy().into_owned()),
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn snapshots_export(
    window: tauri::WebviewWindow,
    dashboard: State<'_, Arc<Dashboard>>,
    store: State<'_, Arc<preferences::Store>>,
    markdown: String,
) -> Result<Option<String>, String> {
    if dashboard.smoke_test {
        return Err("File exports are disabled during smoke tests.".into());
    }
    let settings = store.state().settings;
    let initial_path = report_initial_path(&settings, "snapshots", "corewatch-snapshots-report.md");
    let owner = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    tauri::async_runtime::spawn_blocking(move || {
        let Some(path) = app_settings::pick(owner, initial_path, app_settings::Picker::ReportSave)?
        else {
            return Ok(None);
        };
        app_settings::write_export(&path, markdown.as_bytes())?;
        Ok(Some(path.to_string_lossy().into_owned()))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct BenchmarkStageSample {
    stage: String,
    dom_nodes: Option<usize>,
    p95_frame_ms: Option<f64>,
    cpu_pct: f64,
    host_ram_mb: f64,
    webview_ram_mb: f64,
    total_ram_mb: f64,
    #[serde(default)]
    host_private_mb: f64,
    #[serde(default)]
    webview_private_mb: f64,
    #[serde(default)]
    total_private_mb: f64,
    webview_processes: usize,
}

fn measure_process_tree_idle(duration_ms: u64) -> (f64, native::ProcessTreeMetrics) {
    let m0 = native::process_tree_metrics();
    let t0 = Instant::now();
    thread::sleep(Duration::from_millis(duration_ms.clamp(250, 10_000)));
    let m1 = native::process_tree_metrics();
    let elapsed_secs = t0.elapsed().as_secs_f64().max(0.05);
    let cpus = std::thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(1) as f64;
    let delta_secs = m1.cpu_time_100ns.saturating_sub(m0.cpu_time_100ns) as f64 / 10_000_000.0;
    let cpu_pct = ((delta_secs / (elapsed_secs * cpus)) * 100.0).clamp(0.0, 100.0);
    (cpu_pct, m1)
}

#[tauri::command]
fn benchmark_idle_prepare(
    window: tauri::WebviewWindow,
    state: State<'_, Arc<Dashboard>>,
    stage: String,
) -> Result<(), String> {
    if !state.benchmark_idle {
        return Err("Idle benchmark mode is not active.".into());
    }
    match stage.as_str() {
        "windowed" => {
            let _ = hud_win32::set_visible(false);
            let _ = window.unmaximize();
            let _ = window.set_size(tauri::LogicalSize::new(1080.0, 970.0));
            let _ = window.show();
            Ok(())
        }
        "maximized" => {
            let _ = hud_win32::set_visible(false);
            let _ = window.show();
            let _ = window.maximize();
            Ok(())
        }
        "micro_hud" => {
            let _ = window.unmaximize();
            let _ = window.set_size(tauri::LogicalSize::new(1080.0, 970.0));
            let _ = window.show();
            let _ = hud_win32::set_visible(true);
            Ok(())
        }
        _ => Err(format!("Unknown benchmark stage: {stage}")),
    }
}

#[tauri::command]
async fn benchmark_idle_sample(
    state: State<'_, Arc<Dashboard>>,
    stage: String,
    duration_ms: u64,
    dom_nodes: Option<usize>,
    p95_frame_ms: Option<f64>,
) -> Result<BenchmarkStageSample, String> {
    if !state.benchmark_idle {
        return Err("Idle benchmark mode is not active.".into());
    }
    let (cpu_pct, m) =
        tauri::async_runtime::spawn_blocking(move || measure_process_tree_idle(duration_ms))
            .await
            .map_err(|e| e.to_string())?;
    let to_mb = |b: u64| ((b as f64 / (1024.0 * 1024.0)) * 10.0).round() / 10.0;
    Ok(BenchmarkStageSample {
        stage,
        dom_nodes,
        p95_frame_ms: p95_frame_ms.map(|v| (v * 100.0).round() / 100.0),
        cpu_pct: (cpu_pct * 100.0).round() / 100.0,
        host_ram_mb: to_mb(m.host_working_set_bytes),
        webview_ram_mb: to_mb(m.webview_working_set_bytes),
        total_ram_mb: to_mb(m.total_working_set_bytes),
        host_private_mb: to_mb(m.host_private_bytes),
        webview_private_mb: to_mb(m.webview_private_bytes),
        total_private_mb: to_mb(m.total_private_bytes),
        webview_processes: m.webview_process_count,
    })
}

#[tauri::command]
fn benchmark_idle_finish(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    state: State<'_, Arc<Dashboard>>,
    mut stages: Vec<BenchmarkStageSample>,
    error: Option<String>,
) {
    if !state.benchmark_idle {
        return;
    }
    state.rendered.store(true, Ordering::Release);
    if let Some(err) = error {
        eprintln!("Idle benchmark failed: {err}");
        app.exit(1);
        std::process::exit(1);
    }
    let low_memory = state.low_memory_active;
    let dash = state.inner().clone();
    // Hide main window & suspend WebView2 cleanly, then measure true tray idle state in Rust!
    let _ = hud_win32::set_visible(false);
    let _ = window.hide();
    dash.observe_windows(&app, false, None);
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(2000));
        let (cpu_pct, m) = measure_process_tree_idle(2500);
        let to_mb = |b: u64| ((b as f64 / (1024.0 * 1024.0)) * 10.0).round() / 10.0;
        stages.push(BenchmarkStageSample {
            stage: "tray".into(),
            dom_nodes: None,
            p95_frame_ms: None,
            cpu_pct: (cpu_pct * 100.0).round() / 100.0,
            host_ram_mb: to_mb(m.host_working_set_bytes),
            webview_ram_mb: to_mb(m.webview_working_set_bytes),
            total_ram_mb: to_mb(m.total_working_set_bytes),
            host_private_mb: to_mb(m.host_private_bytes),
            webview_private_mb: to_mb(m.webview_private_bytes),
            total_private_mb: to_mb(m.total_private_bytes),
            webview_processes: m.webview_process_count,
        });
        let sys_ram_gb = native::memory_usage()
            .map(|(_, total)| ((total as f64 / (1024.0 * 1024.0 * 1024.0)) * 10.0).round() / 10.0)
            .unwrap_or(0.0);
        println!(
            "\n=== RustCoreWatch Idle Baseline Benchmark (v{}, lowMemory={}, systemRam={} GB) ===",
            env!("CARGO_PKG_VERSION"),
            low_memory,
            sys_ram_gb
        );
        println!(
            "{:<11} {:>6} {:>8} {:>7} {:>9} {:>9} {:>10} {:>10} {:>5}",
            "Stage",
            "DOM",
            "p95(ms)",
            "CPU(%)",
            "Host(WS)",
            "WV2(WS)",
            "Total(WS)",
            "Priv(MB)",
            "WV2#"
        );
        for s in &stages {
            let dom = s.dom_nodes.map_or_else(|| "-".into(), |v| v.to_string());
            let p95 = s
                .p95_frame_ms
                .map_or_else(|| "-".into(), |v| format!("{v:.2}"));
            println!(
                "{:<11} {:>6} {:>8} {:>7.2} {:>9.1} {:>9.1} {:>10.1} {:>10.1} {:>5}",
                s.stage,
                dom,
                p95,
                s.cpu_pct,
                s.host_ram_mb,
                s.webview_ram_mb,
                s.total_ram_mb,
                s.total_private_mb,
                s.webview_processes
            );
        }
        let report = serde_json::json!({
            "version": env!("CARGO_PKG_VERSION"),
            "lowMemory": low_memory,
            "systemRamGb": sys_ram_gb,
            "stages": stages,
        });
        println!("BENCHMARK_JSON:{}", report);
        app.exit(0);
        std::process::exit(0);
    });
}

#[tauri::command]
fn finish_dashboard_smoke(
    app: tauri::AppHandle,
    state: State<'_, Arc<Dashboard>>,
    error: Option<String>,
) {
    if state.smoke_test {
        state.rendered.store(true, Ordering::Release);
        if let Some(error) = error {
            eprintln!("Dashboard smoke test: {error}");
            app.exit(1);
            std::process::exit(1);
        } else {
            println!(
                "WebView2 verified Dashboard, Settings, Font Size, Command Palette, Theme Studio, Disk Partitioner, RGB Studio, Thermal Lab, Network, Tasks & Ports, UltimaDiagX, Disk Map, and all 25 Rust Modules."
            );
            app.exit(0);
            std::process::exit(0);
        }
    }
}

fn build_blackbox_sample_from_frame(
    state: &Dashboard,
    frame: &fast::FastSample,
) -> game_blackbox::TimelineSample {
    let sensor = state.sensors.latest();
    let cpu_temp = sensor.as_ref().and_then(|s| s.cpu_temp).map(|v| v as f32);
    let gpu_temp = sensor.as_ref().and_then(|s| s.gpu_temp).map(|v| v as f32);
    let (thermal_throttle, power_throttle) = {
        let det = lock_or_recover(&state.details);
        match det.as_ref().and_then(|(_, d)| d.field("throttle")) {
            Some("Thermal/Power") => (true, true),
            Some("Thermal") => (true, false),
            Some("Power") => (false, true),
            _ => (false, false),
        }
    };
    let net_kbps = frame
        .traffic
        .as_ref()
        .map(|t| {
            let (rx, tx) = t.rx_tx();
            ((rx / 1024.0) as f32, (tx / 1024.0) as f32)
        })
        .unwrap_or((0.0, 0.0));
    let top_proc = frame.top_process.as_ref().map(|tp| {
        let (name, cpu, mem) = tp.hud_summary();
        (name, cpu, mem, tp.is_cpu_spike())
    });
    let ram = frame.ram.as_ref().map(|r| (r.used, r.total));
    let commit = frame.commit.as_ref().map(|c| (c.used, c.total));
    let (fg_pid, fg_app) = game_blackbox::foreground_process_info();
    let (etw_pid, frame_deltas_ms, _etw_src) = hud_fps::drain_blackbox_frame_deltas(fg_pid);
    let eff_pid = if fg_pid != 0 { fg_pid } else { etw_pid };
    game_blackbox::build_live_sample(game_blackbox::LiveSampleInput {
        fps: Some(hud_fps::latest()),
        frame_deltas_ms,
        cpu_pct: frame.cpu_percent,
        cpu_mhz: frame.cpu_mhz,
        ram,
        commit,
        net_kbps,
        top_proc,
        temps_c: (cpu_temp, gpu_temp),
        throttling: (thermal_throttle, power_throttle),
        fg: Some((eff_pid, fg_app)),
    })
}

fn build_blackbox_sample_from_state(state: &Dashboard) -> game_blackbox::TimelineSample {
    let frame = lock_or_recover(&state.fast)
        .as_deref()
        .cloned()
        .unwrap_or_default();
    build_blackbox_sample_from_frame(state, &frame)
}

fn start_fast_worker(
    app: tauri::AppHandle,
    state: Arc<Dashboard>,
    blackbox: Arc<game_blackbox::BlackboxEngine>,
    hub: Arc<telemetry_hub::TelemetryHub>,
) {
    thread::spawn(move || {
        let mut collector = fast::Collector::default();
        let mut next = Instant::now();
        let mut next_process = next;
        let mut handled = Schedule::default();
        loop {
            if state.is_shutting_down() {
                break;
            }
            let schedule = state.wait(next, handled);
            if state.is_shutting_down() {
                break;
            }
            let start = Instant::now();
            if start.saturating_duration_since(next) > handled.polling_profile.fast_interval() * 3 {
                collector.reset_baseline();
            }
            let mut frame = lock_or_recover(&state.fast)
                .as_deref()
                .cloned()
                .unwrap_or_default();
            let refresh_process = start >= next_process || handled.requested != schedule.requested;
            collector.sample(refresh_process, &mut frame);
            let (ram_used, ram_total) = frame.ram.as_ref().map_or((0, 0), |r| (r.used, r.total));
            let (rx_bps, tx_bps) = frame.traffic.as_ref().map_or((0.0, 0.0), |t| t.rx_tx());
            hub.publish_fast(
                frame.cpu_percent,
                frame.cpu_mhz,
                ram_used,
                ram_total,
                rx_bps,
                tx_bps,
            );
            if refresh_process {
                next_process = start + PROCESS_INTERVAL;
            }
            if blackbox.is_armed() {
                let sample = build_blackbox_sample_from_frame(&state, &frame);
                if let Some(reason) = blackbox.record_tick(sample) {
                    let handle = app.clone();
                    thread::spawn(move || stamp_blackbox_with_diagx(&handle, reason, None, None));
                }
            }
            *lock_or_recover(&state.fast) = Some(Arc::new(frame));
            handled = schedule;
            next = start + schedule.polling_profile.fast_interval();
        }
    });
}

struct WatchdogProbeCache {
    last_ww: Option<Instant>,
    disk_write_mbps: Option<f64>,
    writewatch_burn_gb_day: Option<f64>,
    process_write_mbps: Vec<(String, f64)>,

    last_net: Option<Instant>,
    app_traffic_mbps: Vec<(String, f64)>,

    last_bat: Option<Instant>,
    battery_pct: Option<f64>,
    on_battery: Option<bool>,

    last_pad: Option<Instant>,
    min_gamepad_battery_pct: Option<(String, f64)>,

    last_ping: Option<Instant>,
    ping_results_ms: std::collections::HashMap<String, f64>,

    last_homelab: Option<Instant>,
    offline_homelab_nodes: Vec<String>,
}

impl WatchdogProbeCache {
    fn new() -> Self {
        Self {
            last_ww: None,
            disk_write_mbps: None,
            writewatch_burn_gb_day: None,
            process_write_mbps: Vec::new(),
            last_net: None,
            app_traffic_mbps: Vec::new(),
            last_bat: None,
            battery_pct: None,
            on_battery: None,
            last_pad: None,
            min_gamepad_battery_pct: None,
            last_ping: None,
            ping_results_ms: std::collections::HashMap::new(),
            last_homelab: None,
            offline_homelab_nodes: Vec::new(),
        }
    }

    fn refresh_needed(
        &mut self,
        needs: &smart_alerts::MetricNeeds,
        app: &tauri::AppHandle,
        state: &Arc<Dashboard>,
    ) {
        let now = Instant::now();
        if needs.write_watch
            && self
                .last_ww
                .is_none_or(|t| now.duration_since(t) >= Duration::from_secs(5))
        {
            self.last_ww = Some(now);
            let ww = state.write_watch.sample(Vec::new());
            self.disk_write_mbps = Some(ww.total_write_bps as f64 / (1024.0 * 1024.0));
            self.writewatch_burn_gb_day = Some(ww.total_projected_gb_day);
            self.process_write_mbps = ww
                .processes
                .into_iter()
                .take(40)
                .map(|p| (p.name, p.write_bps as f64 / (1024.0 * 1024.0)))
                .collect();
        }
        if needs.app_traffic
            && self
                .last_net
                .is_none_or(|t| now.duration_since(t) >= Duration::from_secs(5))
        {
            self.last_net = Some(now);
            let nt = state.net_traffic.sample();
            self.app_traffic_mbps = nt
                .apps
                .into_iter()
                .take(40)
                .map(|a| (a.name, (a.rx_bps + a.tx_bps) * 8.0 / 1_000_000.0))
                .collect();
        }
        if needs.battery
            && self
                .last_bat
                .is_none_or(|t| now.duration_since(t) >= Duration::from_secs(15))
        {
            self.last_bat = Some(now);
            let snap = battery::snapshot();
            self.battery_pct = snap
                .batteries
                .iter()
                .filter_map(|b| b.charge_percent.map(|p| p as f64))
                .min_by(f64::total_cmp);
            self.on_battery = if snap.has_battery {
                Some(snap.batteries.iter().any(|b| b.ac_online == Some(false)))
            } else {
                None
            };
        }
        if needs.gamepad_battery
            && self
                .last_pad
                .is_none_or(|t| now.duration_since(t) >= Duration::from_secs(30))
        {
            self.last_pad = Some(now);
            let mut min_pad: Option<(String, f64)> = None;
            for p in battery::bluetooth_peripherals_cached() {
                if p.category.to_ascii_lowercase().contains("controller")
                    || p.category.to_ascii_lowercase().contains("gamepad")
                {
                    let pct = f64::from(p.battery_percent);
                    if min_pad.as_ref().is_none_or(|(_, cur)| pct < *cur) {
                        min_pad = Some((p.name, pct));
                    }
                }
            }
            let (_, slots) = gamepad::poll_xinput_slots();
            for s in slots {
                if !s.connected || s.battery_type.eq_ignore_ascii_case("Wired") {
                    continue;
                }
                let pct = match s.battery_level.as_str() {
                    "Empty" => Some(5.0),
                    "Low" => Some(20.0),
                    "Medium" => Some(55.0),
                    "Full" => Some(95.0),
                    _ => None,
                };
                if let Some(pct) = pct
                    && min_pad.as_ref().is_none_or(|(_, cur)| pct < *cur)
                {
                    min_pad = Some((format!("XInput Pad #{}", s.slot + 1), pct));
                }
            }
            self.min_gamepad_battery_pct = min_pad;
        }
        if !needs.ping_targets.is_empty()
            && self
                .last_ping
                .is_none_or(|t| now.duration_since(t) >= Duration::from_secs(15))
        {
            self.last_ping = Some(now);
            self.ping_results_ms.clear();
            for target in &needs.ping_targets {
                if let Some(ms) = tcp_ping_ms(target) {
                    self.ping_results_ms.insert(target.clone(), ms);
                }
            }
        }
        if needs.homelab
            && self
                .last_homelab
                .is_none_or(|t| now.duration_since(t) >= Duration::from_secs(30))
        {
            self.last_homelab = Some(now);
            self.offline_homelab_nodes.clear();
            if let Some(hl) = app.try_state::<Arc<homelab::HomelabManager>>() {
                for node in hl.list() {
                    let addr = format!("{}:{}", node.host.trim(), node.port);
                    let reachable = std::net::ToSocketAddrs::to_socket_addrs(&addr.as_str())
                        .ok()
                        .and_then(|mut it| it.next())
                        .is_some_and(|sock| {
                            std::net::TcpStream::connect_timeout(&sock, Duration::from_millis(1200))
                                .is_ok()
                        });
                    if !reachable {
                        self.offline_homelab_nodes.push(node.name);
                    }
                }
            }
        }
    }
}

fn tcp_ping_ms(target: &str) -> Option<f64> {
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return None;
    }
    let addr_str = if trimmed.contains(':') {
        trimmed.to_owned()
    } else {
        format!("{trimmed}:443")
    };
    let sock = std::net::ToSocketAddrs::to_socket_addrs(&addr_str.as_str())
        .ok()
        .and_then(|mut it| it.next())?;
    let t0 = Instant::now();
    if std::net::TcpStream::connect_timeout(&sock, Duration::from_millis(1500)).is_ok() {
        Some(t0.elapsed().as_secs_f64() * 1000.0)
    } else {
        Some(1500.0)
    }
}

fn windows_uptime_hours() -> Option<f64> {
    let ms = unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() };
    Some((ms as f64) / 3_600_000.0)
}

fn collect_running_process_names(proc_sys: &mut sysinfo::System) -> Vec<String> {
    proc_sys.refresh_processes_specifics(
        sysinfo::ProcessesToUpdate::All,
        true,
        sysinfo::ProcessRefreshKind::nothing(),
    );
    proc_sys
        .processes()
        .values()
        .map(|p| p.name().to_string_lossy().to_ascii_lowercase())
        .collect()
}

fn thermal_watchdog_metrics(
    app: &tauri::AppHandle,
    store: &preferences::Store,
    state: &Dashboard,
) -> (Option<(String, u32)>, Option<f64>) {
    app.try_state::<Arc<thermal::ThermalEngine>>()
        .filter(|_| store.module_available("thermal") && state.hardware_modules.usable("thermal"))
        .map(|th| {
            let ts = th.snapshot();
            let min_fan = ts
                .fans
                .iter()
                .filter(|f| !f.hidden)
                .filter_map(|f| f.rpm.map(|rpm| (f.name.clone(), rpm)))
                .min_by_key(|(_, rpm)| *rpm);
            let nvme_max = ts
                .temperatures
                .iter()
                .filter(|t| !t.hidden && t.category == "storage")
                .map(|t| t.value_c)
                .reduce(f64::max);
            (min_fan, nvme_max)
        })
        .unwrap_or((None, None))
}

fn start_details_worker(
    app: tauri::AppHandle,
    state: Arc<Dashboard>,
    alerts: Arc<smart_alerts::AlertsEngine>,
    rgb: Arc<rgb_studio::RgbEngine>,
    historian: Arc<historian::HistorianEngine>,
    scenes: Arc<scenes::ScenesEngine>,
    hub: Arc<telemetry_hub::TelemetryHub>,
) {
    thread::spawn(move || {
        let _com = devices::ComApartment::enter();
        let mut collector = details::Collector::new();
        let mut next = Instant::now();
        let mut handled = Schedule::default();
        let mut revision = 0;
        let mut last_scene_check = Instant::now();
        let mut proc_sys = sysinfo::System::new();
        let mut probe_cache = WatchdogProbeCache::new();
        let store = app.state::<Arc<preferences::Store>>();
        loop {
            if state.is_shutting_down() {
                break;
            }
            let alerts_active = store.module_available("alerts");
            let rgb_active =
                store.module_available("rgbstudio") && state.hardware_modules.usable("rgbstudio");
            let bg_watchdog = !state.smoke_test
                && ((alerts_active && alerts.has_enabled_rules())
                    || (rgb_active && rgb.needs_thermal_telemetry()));
            let (schedule, background_tick) = state.wait_details(next, handled, bg_watchdog);
            if state.is_shutting_down() {
                break;
            }
            if background_tick {
                // Lightweight tray tick: feed sensors & RAM/CPU to Smart Alerts + RGB Thermal
                // without running heavy UI display/network/volume enumeration.
                let sensor = state.sensors.latest();
                let cpu_temp = sensor.as_ref().and_then(|s| s.cpu_temp);
                let gpu_temp = sensor.as_ref().and_then(|s| s.gpu_temp);
                if rgb_active {
                    rgb.update_telemetry(cpu_temp, gpu_temp);
                }
                let ram_pct = native::memory_usage()
                    .filter(|&(_, total)| total > 0)
                    .map(|(used, total)| (used as f64 / total as f64) * 100.0);
                hub.publish_details(cpu_temp, gpu_temp, None, None, true);
                let fired_any = if alerts_active && alerts.has_enabled_rules() {
                    let needs = alerts.active_metric_needs();
                    probe_cache.refresh_needed(&needs, &app, &state);
                    let running_processes = if needs.processes {
                        collect_running_process_names(&mut proc_sys)
                    } else {
                        Vec::new()
                    };
                    let (min_fan_rpm, nvme_max_temp) = if needs.thermal {
                        thermal_watchdog_metrics(&app, store.inner(), &state)
                    } else {
                        (None, None)
                    };
                    let anticheat_active = needs
                        .anticheat
                        .then(game_profiles::detect_active_anticheat_now)
                        .flatten()
                        .map(str::to_owned);
                    let shared = hub.latest();
                    alerts.evaluate(&smart_alerts::LiveTelemetryInput {
                        cpu_temp,
                        gpu_temp,
                        ram_pct,
                        cpu_load: shared.cpu_pct.map(f64::from),
                        min_drive_free_pct: None,
                        has_default_route: true,
                        net_rx_mbps: Some(shared.rx_bps * 8.0 / 1_000_000.0),
                        net_tx_mbps: Some(shared.tx_bps * 8.0 / 1_000_000.0),
                        min_fan_rpm,
                        nvme_max_temp,
                        disk_write_mbps: probe_cache.disk_write_mbps,
                        writewatch_burn_gb_day: probe_cache.writewatch_burn_gb_day,
                        process_write_mbps: probe_cache.process_write_mbps.clone(),
                        app_traffic_mbps: probe_cache.app_traffic_mbps.clone(),
                        running_processes,
                        uptime_hours: windows_uptime_hours(),
                        battery_pct: probe_cache.battery_pct,
                        on_battery: probe_cache.on_battery,
                        anticheat_active,
                        min_gamepad_battery_pct: probe_cache.min_gamepad_battery_pct.clone(),
                        ping_results_ms: probe_cache.ping_results_ms.clone(),
                        offline_homelab_nodes: probe_cache.offline_homelab_nodes.clone(),
                        ..Default::default()
                    })
                } else {
                    false
                };
                if fired_any {
                    if rgb_active {
                        rgb.trigger_alert_flash();
                    }
                    if let Some(mesh) = app.try_state::<Arc<lan_mesh::LanMeshEngine>>()
                        && mesh.is_enabled()
                        && let Some(ev) = alerts.latest_events(1).into_iter().next()
                    {
                        mesh.forward_alert(&ev.rule_name, &ev.severity, &ev.message);
                    }
                }
                continue;
            }
            let start = Instant::now();
            if schedule.requested != handled.requested {
                collector.invalidate();
            }
            let details = collector.sample(state.sensors.latest().as_ref());
            if !state.smoke_test {
                let cpu_temp = details.field("cpuTemp").and_then(|s| s.parse().ok());
                let gpu_temp = details.field("gpuTemp").and_then(|s| s.parse().ok());
                if rgb_active {
                    rgb.update_telemetry(cpu_temp, gpu_temp);
                }
                let shared = hub.latest();
                let ram_pct = shared.ram_pct;
                let cpu_load = shared.cpu_pct.map(f64::from);
                let drives_free_pct: Vec<(String, f64)> = details
                    .volumes
                    .iter()
                    .filter(|v| v.drive_type == "Local Volume" && v.total > 0)
                    .map(|v| {
                        let free_pct =
                            (v.total.saturating_sub(v.used) as f64 / v.total as f64) * 100.0;
                        (v.mount.clone(), free_pct)
                    })
                    .collect();
                let min_drive_free_pct = drives_free_pct
                    .iter()
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .cloned();
                let gpu_power_w = details
                    .field("gpuPower")
                    .and_then(|s| s.parse::<f32>().ok());
                let gpu_vram_pct = details
                    .field("vramUsed")
                    .and_then(|u| u.parse::<f64>().ok())
                    .zip(
                        details
                            .field("vramTotal")
                            .and_then(|t| t.parse::<f64>().ok()),
                    )
                    .filter(|(_, t)| *t > 0.0)
                    .map(|(u, t)| (u / t) * 100.0);
                let pending_reboot = details.field("pendingReboot") == Some("Yes");
                let diagx_error_count = lock_or_recover(&state.diagnostics_report)
                    .as_ref()
                    .map(|rep| rep.events.iter().filter(|e| e.record.level <= 2).count());
                hub.publish_details(
                    cpu_temp,
                    gpu_temp,
                    gpu_power_w,
                    min_drive_free_pct.clone(),
                    details.dns_uplink.is_some(),
                );
                let fired_any = if alerts_active && alerts.has_enabled_rules() {
                    let needs = alerts.active_metric_needs();
                    probe_cache.refresh_needed(&needs, &app, &state);
                    let running_processes = if needs.processes {
                        collect_running_process_names(&mut proc_sys)
                    } else {
                        Vec::new()
                    };
                    let (min_fan_rpm, nvme_max_temp) = if needs.thermal {
                        thermal_watchdog_metrics(&app, store.inner(), &state)
                    } else {
                        (None, None)
                    };
                    let anticheat_active = needs
                        .anticheat
                        .then(game_profiles::detect_active_anticheat_now)
                        .flatten()
                        .map(str::to_owned);
                    alerts.evaluate(&smart_alerts::LiveTelemetryInput {
                        cpu_temp,
                        gpu_temp,
                        ram_pct,
                        cpu_load,
                        min_drive_free_pct,
                        drives_free_pct,
                        has_default_route: details.dns_uplink.is_some(),
                        gpu_power_w: gpu_power_w.map(f64::from),
                        gpu_vram_pct,
                        min_fan_rpm,
                        nvme_max_temp,
                        net_rx_mbps: Some(shared.rx_bps * 8.0 / 1_000_000.0),
                        net_tx_mbps: Some(shared.tx_bps * 8.0 / 1_000_000.0),
                        disk_write_mbps: probe_cache.disk_write_mbps,
                        writewatch_burn_gb_day: probe_cache.writewatch_burn_gb_day,
                        process_write_mbps: probe_cache.process_write_mbps.clone(),
                        app_traffic_mbps: probe_cache.app_traffic_mbps.clone(),
                        running_processes,
                        uptime_hours: windows_uptime_hours(),
                        battery_pct: probe_cache.battery_pct,
                        on_battery: probe_cache.on_battery,
                        pending_reboot,
                        diagx_error_count,
                        anticheat_active,
                        min_gamepad_battery_pct: probe_cache.min_gamepad_battery_pct.clone(),
                        ping_results_ms: probe_cache.ping_results_ms.clone(),
                        offline_homelab_nodes: probe_cache.offline_homelab_nodes.clone(),
                    })
                } else {
                    false
                };
                if fired_any {
                    if rgb_active {
                        rgb.trigger_alert_flash();
                    }
                    if let Some(mesh) = app.try_state::<Arc<lan_mesh::LanMeshEngine>>()
                        && mesh.is_enabled()
                        && let Some(ev) = alerts.latest_events(1).into_iter().next()
                    {
                        mesh.forward_alert(&ev.rule_name, &ev.severity, &ev.message);
                    }
                }
                // Feed Long-Term Telemetry Historian (auto-throttled to 30s buckets)
                let (pump_rpm, top_fan_rpm, cooling_health, storage_max_c) = app
                    .try_state::<Arc<thermal::ThermalEngine>>()
                    .filter(|_| {
                        store.module_available("thermal")
                            && state.hardware_modules.usable("thermal")
                    })
                    .map(|th| {
                        let ts = th.snapshot();
                        let pump = ts.aio_summary.max_pump_rpm;
                        let fan = ts
                            .fans
                            .iter()
                            .filter(|f| !f.hidden)
                            .filter_map(|f| f.rpm)
                            .max();
                        let s_max = ts
                            .temperatures
                            .iter()
                            .filter(|t| !t.hidden && t.category == "storage")
                            .map(|t| t.value_c as f32)
                            .reduce(f32::max);
                        (pump, fan, ts.overall_health_score, s_max)
                    })
                    .unwrap_or((None, None, 100, None));
                historian.maybe_record(historian::HistorianPoint {
                    ts_ms: 0,
                    cpu_pct: cpu_load.unwrap_or(0.0) as f32,
                    ram_pct: ram_pct.unwrap_or(0.0) as f32,
                    cpu_temp_c: cpu_temp.map(|v| v as f32),
                    gpu_temp_c: gpu_temp.map(|v| v as f32),
                    gpu_power_w,
                    storage_max_c,
                    pump_rpm,
                    top_fan_rpm,
                    cooling_health,
                });
                // Evaluate process-triggered Automation Scenes & Per-Game Profiles every 6s
                let gp_engine = app.try_state::<Arc<game_profiles::GameProfilesEngine>>();
                let check_gp = store.module_available("gameprofiles")
                    && gp_engine.as_ref().is_some_and(|e| e.has_enabled_profiles());
                let check_scenes =
                    store.module_available("profiles") && scenes.has_active_triggers();
                if (check_scenes || check_gp)
                    && last_scene_check.elapsed() >= Duration::from_secs(6)
                {
                    last_scene_check = Instant::now();
                    proc_sys.refresh_processes_specifics(
                        sysinfo::ProcessesToUpdate::All,
                        true,
                        sysinfo::ProcessRefreshKind::nothing(),
                    );
                    let procs: Vec<(u32, String)> = proc_sys
                        .processes()
                        .values()
                        .map(|p| {
                            (
                                p.pid().as_u32(),
                                p.name().to_string_lossy().to_ascii_lowercase(),
                            )
                        })
                        .collect();
                    if check_scenes {
                        let names: Vec<String> = procs.iter().map(|(_, n)| n.clone()).collect();
                        if let Some((scene, trig)) = scenes.evaluate_process_triggers(&names) {
                            let _ = apply_scene_orchestration(&app, &scene, false);
                            let _ = scenes.mark_active(&scene.id, trig);
                        }
                    }
                    if check_gp && let Some(gp) = gp_engine {
                        let (to_activate, to_revert) = gp.evaluate_processes(&procs);
                        if let Some((rev, proc_receipts)) = to_revert {
                            revert_game_profile_effects(&app, &rev, proc_receipts);
                        }
                        if let Some((prof, pid)) = to_activate {
                            let _ = apply_game_profile_orchestration(&app, &prof.id, pid);
                        }
                    }
                }
            }
            revision += 1;
            *lock_or_recover(&state.details) = Some((revision, Arc::new(details)));
            handled = schedule;
            next = (start + schedule.polling_profile.details_interval())
                .max(Instant::now() + Duration::from_millis(250));
        }
    });
}

fn print_snapshot() {
    let interval = PollingProfile::default().fast_interval();
    let mut collector = fast::Collector::default();
    let mut sample = fast::FastSample::default();
    collector.sample(true, &mut sample);
    let _com = devices::ComApartment::enter();
    let mut details_collector = details::Collector::new();
    let live_sensors = sensors::instant_readings();
    let mut details = details_collector.sample(live_sensors.as_ref());
    thread::sleep(interval);
    collector.sample(true, &mut sample);
    details.volumes = details_collector.sample_volumes();
    println!(
        "{}",
        serde_json::to_string_pretty(&Snapshot {
            live: Some(Arc::new(sample)),
            details: Some(Arc::new(details)),
            revision: 1,
            poll_interval_ms: interval.as_millis() as u64,
            telemetry_paused: false,
            telemetry_mode: TelemetryMode::Live,
            partitioner_paused: false,
            unread_alerts: 0,
            smoke_test: false,
            benchmark_idle: false,
        })
        .expect("serialize snapshot")
    );
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn AttachConsole(process_id: u32) -> i32;
    fn GetStdHandle(std_handle: u32) -> *mut core::ffi::c_void;
    fn GetFileType(handle: *mut core::ffi::c_void) -> u32;
    fn CreateMutexW(
        attributes: *const core::ffi::c_void,
        initial_owner: i32,
        name: *const u16,
    ) -> *mut core::ffi::c_void;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn EnumWindows(
        enum_func: unsafe extern "system" fn(*mut core::ffi::c_void, isize) -> i32,
        lparam: isize,
    ) -> i32;
    fn GetWindowTextW(hwnd: *mut core::ffi::c_void, text: *mut u16, max_count: i32) -> i32;
    fn GetClassNameW(hwnd: *mut core::ffi::c_void, class_name: *mut u16, max_count: i32) -> i32;
    fn GetWindowThreadProcessId(hwnd: *mut core::ffi::c_void, process_id: *mut u32) -> u32;
    fn ShowWindow(hwnd: *mut core::ffi::c_void, cmd_show: i32) -> i32;
    fn IsIconic(hwnd: *mut core::ffi::c_void) -> i32;
    fn SetForegroundWindow(hwnd: *mut core::ffi::c_void) -> i32;
}

unsafe extern "system" fn focus_existing_enum(hwnd: *mut core::ffi::c_void, lparam: isize) -> i32 {
    const SW_SHOW: i32 = 5;
    const SW_RESTORE: i32 = 9;
    let mut title_buf = [0u16; 128];
    let title_len = unsafe { GetWindowTextW(hwnd, title_buf.as_mut_ptr(), title_buf.len() as i32) };
    if title_len <= 0 {
        return 1;
    }
    let title = String::from_utf16_lossy(&title_buf[..title_len as usize]);
    if title != "RustCoreWatch" {
        return 1;
    }
    let mut class_buf = [0u16; 128];
    let class_len = unsafe { GetClassNameW(hwnd, class_buf.as_mut_ptr(), class_buf.len() as i32) };
    let class = if class_len > 0 {
        String::from_utf16_lossy(&class_buf[..class_len as usize])
    } else {
        String::new()
    };
    // Never hijack File Explorer folders or unrelated browser tabs titled "RustCoreWatch".
    if class.eq_ignore_ascii_case("CabinetWClass")
        || class.eq_ignore_ascii_case("ExploreWClass")
        || class.starts_with("Chrome_WidgetWin")
    {
        return 1;
    }
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
    }
    if pid == 0 || pid == std::process::id() {
        return 1;
    }
    // Verify process executable name when accessible; if ACCESS_DENIED (existing instance elevated),
    // accept Tauri/Tao window classes.
    let mut verified =
        class == "Window Class" || class.starts_with("WRY") || class.starts_with("Tao");
    unsafe {
        use windows_sys::Win32::{
            Foundation::CloseHandle,
            System::Threading::{
                OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
            },
        };
        let proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if !proc.is_null() {
            let mut path_buf = [0u16; 520];
            let mut len = path_buf.len() as u32;
            if QueryFullProcessImageNameW(proc, 0, path_buf.as_mut_ptr(), &mut len) != 0 {
                let exe = String::from_utf16_lossy(&path_buf[..len as usize]);
                verified = exe.to_ascii_lowercase().ends_with("rustcorewatch.exe");
            }
            CloseHandle(proc);
        }
    }
    if !verified {
        return 1;
    }
    unsafe {
        ShowWindow(hwnd, SW_SHOW);
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        SetForegroundWindow(hwnd);
        if lparam != 0 {
            *(lparam as *mut bool) = true;
        }
    }
    0
}

fn focus_existing_window() {
    let mut found = false;
    unsafe {
        let _ = EnumWindows(focus_existing_enum, (&raw mut found) as isize);
    }
}

fn resolve_smoke_disk_root() -> std::path::PathBuf {
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let beside = dir.join("ui");
        if beside.is_dir() {
            return beside;
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        let ui = cwd.join("ui");
        if ui.is_dir() {
            return ui;
        }
    }
    #[cfg(any(debug_assertions, test))]
    {
        let manifest_ui = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui");
        if manifest_ui.is_dir() {
            return manifest_ui;
        }
    }
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
        .unwrap_or_else(|| std::path::PathBuf::from("."))
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct InstallManifest {
    #[serde(default)]
    installed_modules: Vec<String>,
}

fn read_installed_modules_manifest() -> Option<Vec<String>> {
    let exe = std::env::current_exe().ok()?;
    let path = exe.parent()?.join("installed-modules.json");
    let raw = std::fs::read_to_string(path).ok()?;
    let manifest: InstallManifest = serde_json::from_str(&raw).ok()?;
    let valid: Vec<String> = manifest
        .installed_modules
        .into_iter()
        .filter(|id| preferences::INSTALLED_MODULES.contains(&id.as_str()))
        .collect();
    Some(valid)
}

fn default_app_data_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(|root| std::path::PathBuf::from(root).join("com.corewatch.rust.dashboard"))
}

/// Headless CLI entry point invoked by the modular installer at the end of setup:
/// `RustCoreWatch.exe --configure-install [--apply-manifest | --enabled=id1,id2] [--startup=true|false] [--low-memory=true|false] [--run-as-admin=true|false] [--onboarding-completed=true|false] [--data-dir=PATH]`
fn run_configure_install(args: &[String]) -> Result<(), String> {
    let mut data_dir = default_app_data_dir();
    let mut apply_manifest = false;
    let mut enabled_override: Option<Vec<String>> = None;
    let mut startup: Option<bool> = None;
    let mut low_memory: Option<bool> = None;
    let mut run_as_admin: Option<bool> = None;
    let mut onboarding_completed: Option<bool> = None;

    for arg in args {
        if arg == "--apply-manifest" {
            apply_manifest = true;
        } else if let Some(val) = arg.strip_prefix("--enabled=") {
            let list: Vec<String> = val
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect();
            enabled_override = Some(list);
        } else if let Some(val) = arg.strip_prefix("--startup=") {
            startup = Some(matches!(
                val.to_ascii_lowercase().as_str(),
                "1" | "true" | "yes"
            ));
        } else if let Some(val) = arg.strip_prefix("--low-memory=") {
            low_memory = Some(matches!(
                val.to_ascii_lowercase().as_str(),
                "1" | "true" | "yes"
            ));
        } else if let Some(val) = arg.strip_prefix("--run-as-admin=") {
            run_as_admin = Some(matches!(
                val.to_ascii_lowercase().as_str(),
                "1" | "true" | "yes"
            ));
        } else if let Some(val) = arg.strip_prefix("--onboarding-completed=") {
            onboarding_completed = Some(matches!(
                val.to_ascii_lowercase().as_str(),
                "1" | "true" | "yes"
            ));
        } else if let Some(val) = arg.strip_prefix("--data-dir=")
            && !val.trim().is_empty()
        {
            data_dir = Some(std::path::PathBuf::from(val.trim()));
        }
    }

    let dir = data_dir.ok_or("Could not resolve %LOCALAPPDATA% for RustCoreWatch preferences.")?;
    let store = preferences::Store::open(Some(dir), None);
    let existing = store.state().settings;
    let mut changes = preferences::Changes::default();

    let enabled_list = if let Some(list) = enabled_override {
        Some(list)
    } else if apply_manifest {
        read_installed_modules_manifest()
    } else {
        None
    };

    if let Some(enabled) = enabled_list {
        let disabled: Vec<String> = preferences::INSTALLED_MODULES
            .iter()
            .filter(|&&id| !enabled.iter().any(|e| e.eq_ignore_ascii_case(id)))
            .map(|&id| id.to_owned())
            .collect();
        changes.modules = Some(preferences::Modules {
            disabled: existing.modules.disabled,
            uninstalled: Some(disabled),
        });
    }
    if let Some(flag) = low_memory {
        changes.low_memory_mode = Some(flag);
    }
    if let Some(flag) = run_as_admin {
        changes.run_as_admin = Some(flag);
    }
    if let Some(flag) = onboarding_completed {
        changes.onboarding_completed = Some(flag);
    }
    let effective_admin = run_as_admin.unwrap_or(existing.general.run_as_admin);
    if let Some(flag) = startup {
        changes.start_with_windows = Some(flag);
        app_settings::set_startup_for_current(flag, effective_admin)?;
    }

    store
        .update(changes, |_| ())
        .map_err(|e| format!("Failed saving install configuration: {e}"))?;
    Ok(())
}

fn attach_parent_console_for_cli() {
    const ATTACH_PARENT_PROCESS: u32 = 0xFFFF_FFFF;
    const STD_OUTPUT_HANDLE: u32 = (-11i32) as u32;
    const FILE_TYPE_UNKNOWN: u32 = 0;
    unsafe {
        let stdout = GetStdHandle(STD_OUTPUT_HANDLE);
        if stdout.is_null() || GetFileType(stdout) == FILE_TYPE_UNKNOWN {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

struct SingleInstanceGuard;

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        release_single_instance_mutex();
    }
}

fn acquire_single_instance(handoff: bool) -> Option<SingleInstanceGuard> {
    const ERROR_ACCESS_DENIED: i32 = 5;
    const ERROR_ALREADY_EXISTS: i32 = 183;
    let name = native::wide("Local\\RustCoreWatch_SingleInstance_v1");
    let attempts = if handoff { 50 } else { 1 };
    for attempt in 0..attempts {
        unsafe {
            let handle = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
            let err = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
            if handle.is_null() {
                if err != ERROR_ACCESS_DENIED {
                    return Some(SingleInstanceGuard);
                }
                // Existing instance is running elevated (Admin) — wait if handing off, else focus it.
            } else if err != ERROR_ALREADY_EXISTS {
                SINGLE_INSTANCE_HANDLE.store(handle, Ordering::Release);
                return Some(SingleInstanceGuard);
            } else {
                windows_sys::Win32::Foundation::CloseHandle(handle);
            }
        }
        if handoff && attempt + 1 < attempts {
            thread::sleep(Duration::from_millis(100));
            continue;
        }
        // Another instance is already running — bring its window (even if hidden in tray) to the front.
        focus_existing_window();
        return None;
    }
    None
}

fn build_webview2_memory_args(disable_gpu: bool) -> String {
    // Standard always-on WebView2 memory profile: strip unused Edge/Chromium subsystems,
    // cap disk/media caches (UI assets are embedded), share renderer site processes, and
    // optimize V8 heap for size while keeping GPU compositing enabled for smooth UI.
    let mut flags = String::from(
        "--disable-features=msSmartScreenProtection,msWebOOUI,msEdgeReadingView,Translate,MediaRouter \
         --disable-gpu-shader-disk-cache \
         --disk-cache-size=1048576 \
         --media-cache-size=1048576 \
         --disable-breakpad \
         --disable-metrics \
         --disable-metrics-reporting \
         --disable-domain-reliability \
         --renderer-process-limit=1 \
         --process-per-site \
         --js-flags=\"--max-old-space-size=192 --optimize-for-size\" \
         --disable-background-networking \
         --no-pings \
         --disable-extensions \
         --disable-component-update \
         --disable-sync \
         --disable-spell-checking",
    );
    // Optional troubleshooting fallback (--disable-gpu / legacy --low-memory CLI flag).
    if disable_gpu {
        flags.push_str(
            " --disable-gpu \
              --disable-gpu-compositing",
        );
    }
    flags
}

fn configure_webview2_memory_args(
    _isolated_session: bool,
    session_tag: &str,
    force_disable_gpu: bool,
) -> bool {
    let flags = build_webview2_memory_args(force_disable_gpu);
    let existing = std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").unwrap_or_default();
    let merged = if existing.trim().is_empty() {
        flags
    } else {
        format!("{existing} {flags}")
    };
    // SAFETY: Called once at the start of `main()` before spawning any worker threads or WebView2.
    unsafe {
        std::env::set_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", merged);
        // Isolate smoke/benchmark WebView2 user-data folders so tests never collide (HRESULT 0x800700AA)
        // with a live RustCoreWatch instance running different browser flags on the same machine.
        if _isolated_session && std::env::var_os("WEBVIEW2_USER_DATA_FOLDER").is_none() {
            let folder = std::env::temp_dir().join(if force_disable_gpu {
                format!("RustCoreWatch-{session_tag}-nogpu")
            } else {
                format!("RustCoreWatch-{session_tag}")
            });
            std::env::set_var("WEBVIEW2_USER_DATA_FOLDER", folder);
        }
    }
    force_disable_gpu
}

fn main() {
    let all_args: Vec<String> = std::env::args().skip(1).collect();
    let arg = all_args.first().map(String::as_str);
    let is_cli = matches!(
        arg,
        Some(
            "--snapshot"
                | "--diagnostics"
                | "--sensor-status"
                | "--rgb-probe"
                | "--rgb-test"
                | "--smoke-test"
                | "--benchmark-idle"
                | "--configure-install"
        )
    );
    if is_cli {
        attach_parent_console_for_cli();
    }
    if arg == Some("--configure-install") {
        if let Err(error) = run_configure_install(&all_args[1..]) {
            eprintln!("RustCoreWatch configure-install: {error}");
            std::process::exit(1);
        }
        println!("RustCoreWatch install configuration applied.");
        return;
    }
    if arg == Some("--snapshot") {
        print_snapshot();
        return;
    }
    if arg == Some("--diagnostics") {
        let hours = all_args
            .get(1)
            .and_then(|value| value.parse().ok())
            .unwrap_or(24);
        match diagnostics::scan(diagnostics::Options {
            hours,
            warnings: true,
        }) {
            Ok(report) => println!(
                "{}",
                serde_json::to_string_pretty(&report).expect("serialize diagnostics")
            ),
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(1);
            }
        }
        return;
    }
    if arg == Some("--sensor-status") {
        println!(
            "{}",
            serde_json::to_string_pretty(&sensors::status(None)).expect("serialize sensor status")
        );
        return;
    }
    if arg == Some("--rgb-probe") {
        println!("{}", rgb_studio::run_cli_probe(None));
        return;
    }
    if arg == Some("--rgb-test") {
        let hex = all_args
            .get(1)
            .cloned()
            .unwrap_or_else(|| "#00b4ff".to_owned());
        println!("{}", rgb_studio::run_cli_probe(Some(&hex)));
        return;
    }
    let smoke_test = all_args.iter().any(|a| a == "--smoke-test");
    let benchmark_idle = !smoke_test && all_args.iter().any(|a| a == "--benchmark-idle");
    let isolated_session = smoke_test || benchmark_idle;
    let narrow_smoke = smoke_test && all_args.iter().any(|a| a == "--narrow");
    let maximized_smoke = smoke_test && all_args.iter().any(|a| a == "--maximized");
    let handoff = all_args
        .iter()
        .any(|a| a == "--elevated" || a == "--relaunch");
    let no_auto_elevate = all_args
        .iter()
        .any(|a| a == "--elevated" || a == "--no-auto-elevate");
    let autostart = all_args.iter().any(|a| a == "--autostart");
    let force_low_memory = all_args
        .iter()
        .any(|a| a == "--disable-gpu" || a == "--low-memory");

    // If user enabled "Start as Administrator", elevate cleanly before mutex & WebView2 startup.
    // Declining UAC gracefully falls through and launches in Standard User mode without looping.
    if !isolated_session
        && !no_auto_elevate
        && !native::elevated()
        && default_app_data_dir().is_some_and(|dir| preferences::read_startup_flags(&dir).1)
    {
        let mut forward = vec!["--elevated"];
        if autostart {
            forward.push("--autostart");
        }
        if force_low_memory {
            forward.push("--low-memory");
        }
        if dashboard_actions::relaunch_elevated_with_args(&forward.join(" ")).is_ok() {
            return;
        }
    }

    let _instance_guard = if isolated_session {
        None
    } else {
        match acquire_single_instance(handoff) {
            Some(guard) => {
                hud_fps::cleanup_orphan_session();
                Some(guard)
            }
            None => return,
        }
    };
    let session_tag = if benchmark_idle { "bench" } else { "smoke" };
    let low_memory_active =
        configure_webview2_memory_args(isolated_session, session_tag, force_low_memory);
    app_icons::set_low_memory(low_memory_active);
    let state = Arc::new(Dashboard {
        smoke_test,
        benchmark_idle,
        low_memory_active,
        ..Default::default()
    });
    tauri::Builder::default()
        .manage(state.clone())
        .invoke_handler(module_access::guard(tauri::generate_handler![
            snapshot,
            refresh,
            slowdown_check,
            config_doctor_scan,
            build_diagnostic_summary,
            benchmark_idle_prepare,
            benchmark_idle_sample,
            benchmark_idle_finish,
            set_telemetry_paused,
            set_telemetry_mode,
            set_window_lock_mode,
            request_app_exit,
            dashboard_preferences,
            save_dashboard_preferences,
            popouts::dashboard_popouts,
            popouts::open_dashboard_popout,
            popouts::close_dashboard_popout,
            popouts::dashboard_popout_ready,
            popouts::navigate_main_dashboard,
            window_menu::window_menu_state,
            window_menu::window_menu_action,
            window_menu::window_is_fullscreen,
            window_menu::toggle_window_fullscreen,
            list_local_fonts,
            settings_action,
            diagnostics_scan,
            diagnostics_event,
            diagnostics_mark,
            diagnostics_mark_batch,
            diagnostics_restore_all,
            diagnostics_clear,
            diagnostics_code,
            diagnostics_open_dump,
            diagnostics_launch_tool,
            diagnostics_export,
            export_named_report,
            tasks_snapshot,
            tasks_action,
            power_tools_action,
            disk_map_drives,
            disk_map_scan,
            disk_map_cancel,
            disk_map_clear,
            disk_map_open,
            disk_map_node,
            disk_map_recycle,
            disk_map_recycle_batch,
            disk_map_known_folders,
            disk_map_find,
            writewatch_sample,
            writewatch_reset,
            writewatch_watch_start,
            writewatch_watch_stop,
            writewatch_action,
            dp_list_disks,
            dp_action,
            startup_list,
            startup_action,
            profiles_state,
            profiles_action,
            rgb_state,
            rgb_action,
            blackbox_status,
            blackbox_set_armed,
            blackbox_set_auto_stamp,
            blackbox_stamp_incident,
            blackbox_set_baseline,
            blackbox_compare_sessions,
            blackbox_delete_incident,
            blackbox_export_markdown,
            set_quick_run_module,
            detect_recommended_modules,
            anticheat_status,
            game_profiles_state,
            game_profiles_set_auto_watch,
            game_profiles_save,
            game_profiles_delete,
            game_profiles_toggle,
            game_profiles_activate,
            game_profiles_revert,
            game_profiles_verify_proof,
            thermal_state,
            thermal_action,
            historian_query,
            historian_export_csv,
            historian_clear,
            plugins_state,
            plugins_action,
            gamepad_snapshot,
            gaming_devices_snapshot,
            bluetooth_scan_nearby,
            gamepad_action,
            gamepad_vigem_status,
            gamepad_vigem_start,
            gamepad_vigem_update,
            gamepad_vigem_stop,
            gamepad_kbm_status,
            gamepad_kbm_save_profile,
            gamepad_kbm_launch,
            gamepad_kbm_stop,
            gamepad_kbm_export,
            input_lab_start,
            input_lab_stop,
            input_lab_poll,
            input_lab_reset,
            hud_action,
            scenes_state,
            scenes_action,
            live_system_logs,
            live_system_logs_reset,
            console_log_sources,
            console_add_log_source,
            console_toggle_log_source,
            console_remove_log_source,
            console_poll_external_logs,
            console_pick_log_file,
            alerts_state,
            alerts_action,
            battery_snapshot,
            battery_action,
            battery_sleep_analysis,
            snapshots_list,
            snapshots_capture,
            snapshots_diff,
            snapshots_delete,
            snapshots_timeline,
            snapshots_timeline_markdown,
            snapshots_get_auto_config,
            snapshots_set_auto_config,
            ssh_certs_state,
            ssh_certs_action,
            backup_state,
            backup_action,
            security_audit,
            security_repair_action,
            docker_state,
            docker_action,
            installed_apps_list,
            installed_apps_action,
            update_center_scan,
            update_center_action,
            steam_profile_load,
            steam_profile_action,
            game_stores_load,
            game_stores_action,
            check_gpu_driver_update,
            open_gpu_driver_url,
            open_board_manual_search,
            board_map_load,
            board_map_save,
            board_map_open_folder,
            board_map_export_file,
            board_map_import_file,
            install_gpu_driver,
            phone_link_snapshot,
            phone_link_action,
            homelab_list,
            homelab_action,
            proxmox_action,
            truenas_action,
            opnsense_action,
            home_assistant_action,
            creator_studio_action,
            camera_control_action,
            windows_system_snapshot,
            windows_system_action,
            obs_action,
            creator_on_air_orchestrate,
            lan_mesh_state,
            lan_mesh_active_peer,
            lan_mesh_pending_shutdown,
            lan_mesh_pending_update,
            lan_mesh_apply_update,
            lan_mesh_action,
            wsl_state,
            wsl_action,
            sharing_list,
            sharing_action,
            devices_scan,
            devices_action,
            peripheral_recovery_snapshot,
            peripheral_recovery_action,
            organizer_state,
            organizer_action,
            app_installer_catalog,
            app_installer_managers,
            app_installer_action,
            github_state,
            github_action,
            jira_config,
            jira_action,
            pick_folder,
            pick_file,
            wifi_analyzer_scan,
            wifi_open_location_settings,
            snapshots_export,
            import_dashboard_preferences,
            set_dashboard_wallpaper,
            remove_dashboard_wallpaper,
            test_network,
            network_ordered_check,
            network_dropout_start,
            network_dropout_stop,
            network_dropout_status,
            network_dropout_export,
            network_traffic_sample,
            network_traffic_action,
            network_adapters,
            network_tables,
            run_network_diagnostic,
            configure_network_adapter,
            flush_dns_cache,
            check_dns,
            set_dashboard_dns,
            refresh_dashboard_arp,
            set_discovery_sharing,
            cpu_sensor_status,
            external_ipv4,
            apply_dashboard_change,
            display_scale_options,
            java_runtimes,
            powershell_update,
            identify_displays,
            apply_display_layout,
            pagefile_config,
            set_pagefile_config,
            display_modes,
            preview_display,
            confirm_display,
            set_advanced_color,
            elevate,
            relaunch_app,
            relaunch_unelevated,
            open_volume,
            label_volume,
            power_plans,
            set_power_plan,
            rename_computer,
            change_workgroup,
            finish_dashboard_smoke
        ]))
        .register_uri_scheme_protocol(preferences::WALLPAPER_SCHEME, |context, request| {
            if context.webview_label() == "main"
                && let Some(store) = context.app_handle().try_state::<Arc<preferences::Store>>()
            {
                return store.serve_wallpaper(&request);
            }
            tauri::http::Response::builder()
                .status(404)
                .body(Vec::new())
                .unwrap()
        })
        .register_uri_scheme_protocol(app_icons::ICON_SCHEME, |context, request| {
            if context.webview_label() == "main" || popouts::is_popout(context.webview_label()) {
                return app_icons::serve_icon(&request);
            }
            tauri::http::Response::builder()
                .status(404)
                .body(Vec::new())
                .unwrap()
        })
        .on_window_event(|window, event| {
            if popouts::is_popout(window.label()) {
                if matches!(event, WindowEvent::Destroyed) {
                    popouts::publish(window.app_handle(), Some(window.label()));
                    popouts::refresh_schedule(window.app_handle(), Some(window.label()));
                } else if matches!(event, WindowEvent::Resized(_) | WindowEvent::Focused(_)) {
                    popouts::refresh_schedule(window.app_handle(), None);
                }
                return;
            }
            if window.label() != "main" {
                return;
            }
            let state = window.state::<Arc<Dashboard>>();
            if let WindowEvent::Moved(pos) = event {
                let skip = window.is_minimized().unwrap_or(false)
                    || window.is_maximized().unwrap_or(false)
                    || !window.is_visible().unwrap_or(true);
                if !skip {
                    let lock = *lock_or_recover(&state.window_lock_mode);
                    let locked_position = *lock_or_recover(&state.locked_position);
                    if matches!(
                        lock,
                        preferences::WindowLockMode::Position | preferences::WindowLockMode::All
                    ) && let Some(locked) = locked_position
                        && (pos.x != locked.x || pos.y != locked.y)
                    {
                        let _ = window.set_position(locked);
                    } else {
                        if let Ok(hwnd) = window.hwnd()
                            && let Some(rect) = capture_normal_window_rect_hwnd(
                                hwnd.0 as windows_sys::Win32::Foundation::HWND,
                            )
                        {
                            *lock_or_recover(&state.last_normal_bounds) = Some(rect);
                        }
                        schedule_debounced_window_bounds_save(window.app_handle(), state.inner());
                    }
                }
            }
            if let WindowEvent::Resized(_) = event
                && window.is_visible().unwrap_or(false)
                && !window.is_minimized().unwrap_or(false)
            {
                if let Ok(hwnd) = window.hwnd()
                    && let Some(rect) = capture_normal_window_rect_hwnd(
                        hwnd.0 as windows_sys::Win32::Foundation::HWND,
                    )
                {
                    *lock_or_recover(&state.last_normal_bounds) = Some(rect);
                }
                schedule_debounced_window_bounds_save(window.app_handle(), state.inner());
            }
            if let WindowEvent::CloseRequested { api, .. } = event {
                let app_handle = window.app_handle();
                if state.smoke_test {
                    popouts::close_all(app_handle);
                } else if app_handle.tray_by_id("corewatch").is_some()
                    && window
                        .state::<Arc<preferences::Store>>()
                        .state()
                        .settings
                        .general
                        .minimize_to_tray_on_close
                {
                    let bounds = capture_main_window_bounds(app_handle);
                    persist_window_bounds_async(app_handle, bounds);
                    api.prevent_close();
                    if window.hide().is_ok() {
                        let bg_active = window
                            .state::<Arc<smart_alerts::AlertsEngine>>()
                            .has_enabled_rules()
                            || window
                                .state::<Arc<rgb_studio::RgbEngine>>()
                                .needs_thermal_telemetry()
                            || window
                                .state::<Arc<game_blackbox::BlackboxEngine>>()
                                .is_armed();
                        state.observe_windows(app_handle, bg_active, None);
                    }
                } else {
                    api.prevent_close();
                    initiate_app_exit(app_handle);
                }
            }
            if let WindowEvent::Focused(focused) = event
                && let Some(wv) = window.app_handle().get_webview_window("main")
            {
                webview_mem::set_memory_usage_target(&wv, !focused);
            }
            if matches!(event, WindowEvent::Resized(_) | WindowEvent::Focused(_)) {
                let bg_active = !state.smoke_test
                    && (window
                        .state::<Arc<smart_alerts::AlertsEngine>>()
                        .has_enabled_rules()
                        || window
                            .state::<Arc<rgb_studio::RgbEngine>>()
                            .needs_thermal_telemetry()
                        || window
                            .state::<Arc<game_blackbox::BlackboxEngine>>()
                            .is_armed());
                state.observe_windows(window.app_handle(), bg_active, None);
            }
        })
        .setup(move |app| {
            let isolated = state.smoke_test || state.benchmark_idle;
            let (directory, legacy_directory) = if isolated {
                (None, None)
            } else {
                (
                    Some(app.path().app_local_data_dir()?),
                    Some(app.path().local_data_dir()?.join("CoreWatch")),
                )
            };
            let store_dir_for_auto_snapshot = directory.clone();
            let store = Arc::new(preferences::Store::open(directory, legacy_directory));
            if !isolated {
                if let Some(dir) = store.directory()
                    && let Some(defaults) = preferences::read_install_defaults(dir)
                {
                    let mut changes = preferences::Changes::default();
                    if defaults.apply_manifest
                        && let Some(enabled) = read_installed_modules_manifest()
                    {
                        changes.modules = Some(preferences::Modules {
                            disabled: store.state().settings.modules.disabled,
                            uninstalled: Some(
                                preferences::INSTALLED_MODULES
                                    .iter()
                                    .filter(|id| {
                                        !enabled.iter().any(|m| m.eq_ignore_ascii_case(id))
                                    })
                                    .map(|id| (*id).to_owned())
                                    .collect(),
                            ),
                        });
                    }
                    if let Some(v) = defaults.low_memory_mode {
                        changes.low_memory_mode = Some(v);
                    }
                    if let Some(v) = defaults.run_as_admin {
                        changes.run_as_admin = Some(v);
                    }
                    if let Some(v) = defaults.start_with_windows {
                        changes.start_with_windows = Some(v);
                    }
                    let _ = store.update(changes, |_| ());
                    let _ = std::fs::remove_file(dir.join(preferences::INSTALL_DEFAULTS_FILE));
                } else if store.state().settings.modules.uninstalled.is_none()
                    && let Some(enabled) = read_installed_modules_manifest()
                {
                    let modules = preferences::Modules {
                        disabled: store.state().settings.modules.disabled,
                        uninstalled: Some(
                            preferences::INSTALLED_MODULES
                                .iter()
                                .filter(|id| !enabled.iter().any(|module| module == **id))
                                .map(|id| (*id).to_owned())
                                .collect(),
                        ),
                    };
                    let mut changes = preferences::Changes::default();
                    changes.modules = Some(modules);
                    store.update(changes, |_| ())?;
                }
            }
            state
                .hardware_modules
                .initialize(&store.state().settings.modules);
            let data_dir = store.directory().map(std::path::Path::to_path_buf);
            let profiles_mgr = Arc::new(profiles::ProfileManager::open(data_dir.as_deref()));
            let rgb_engine = rgb_studio::RgbEngine::open(
                data_dir.as_deref(),
                state.smoke_test || !state.hardware_modules.usable("rgbstudio"),
            );
            let thermal_engine = thermal::ThermalEngine::open(
                data_dir.as_deref(),
                state.smoke_test || !state.hardware_modules.usable("thermal"),
            );
            let historian_engine = Arc::new(historian::HistorianEngine::open(data_dir.as_deref()));
            historian_engine.configure(store.privacy());
            let blackbox_engine =
                Arc::new(game_blackbox::BlackboxEngine::open(data_dir.as_deref()));
            let game_profiles_engine =
                Arc::new(game_profiles::GameProfilesEngine::open(data_dir.as_deref()));
            let plugins_engine = Arc::new(plugins::PluginsEngine::open(data_dir.as_deref()));
            let scenes_engine = Arc::new(scenes::ScenesEngine::open(data_dir.as_deref()));
            let log_tailer = Arc::new(system_log::SystemLogTailer::default());
            let alerts_engine = Arc::new(smart_alerts::AlertsEngine::open(data_dir.as_deref()));
            let backup_mgr = Arc::new(backup_sync::BackupManager::open(data_dir.as_deref()));
            let homelab_mgr = Arc::new(homelab::HomelabManager::open(data_dir.as_deref()));
            let ha_rules = Arc::new(home_assistant::HaRuleStore::open(data_dir.as_deref()));
            let creator_mgr = Arc::new(creator_studio::CreatorManager::open(data_dir.as_deref()));
            let camera_mgr = Arc::new(camera_control::CameraManager::open(data_dir.as_deref()));
            let windows_system_mgr =
                Arc::new(windows_system::WindowsSystemManager::open(data_dir.as_deref()));
            let obs_mgr = Arc::new(obs_ws::ObsManager::open(data_dir.as_deref()));
            app.manage(ha_rules);
            app.manage(creator_mgr);
            app.manage(camera_mgr);
            app.manage(windows_system_mgr);
            app.manage(obs_mgr);
            let organizer_mgr =
                Arc::new(file_organizer::OrganizerManager::open(data_dir.as_deref()));
            let jira_mgr = Arc::new(jira::JiraManager::open(data_dir.as_deref()));
            state.set_polling_profile(store.polling_profile());
            let initial = store.state().settings;
            *lock_or_recover(&state.window_lock_mode) = initial.window_lock_mode;
            app.manage(store);
            app.manage(profiles_mgr.clone());
            app.manage(rgb_engine.clone());
            app.manage(thermal_engine.clone());
            if !state.smoke_test {
                let thermal_wake = thermal_engine.clone();
                let rgb_wake = rgb_engine.clone();
                let power_watcher = Arc::new(power_resume::PowerResumeWatcher::start(Arc::new(
                    move || {
                        let th = thermal_wake.clone();
                        let rgb = rgb_wake.clone();
                        let _ = std::thread::Builder::new()
                            .name("corewatch-thermal-wake".into())
                            .spawn(move || th.on_power_resume());
                        let _ = std::thread::Builder::new()
                            .name("corewatch-rgb-wake".into())
                            .spawn(move || rgb.on_power_resume());
                    },
                )));
                app.manage(power_watcher);
            }
            app.manage(historian_engine.clone());
            app.manage(blackbox_engine.clone());
            app.manage(game_profiles_engine);
            app.manage(plugins_engine);
            app.manage(scenes_engine.clone());
            app.manage(log_tailer);
            app.manage(alerts_engine.clone());
            app.manage(backup_mgr);
            app.manage(homelab_mgr);
            app.manage(organizer_mgr);
            app.manage(jira_mgr);
            if let Some(window) = app.get_webview_window("main") {
                window_menu::install(&window)?;
                if state.low_memory_active {
                    webview_mem::set_memory_usage_target(&window, true);
                }
            }
            let tray_ready = app_settings::tray(app.handle())
                .map_err(|error| eprintln!("CoreWatch tray: {error}"))
                .is_ok();
            if narrow_smoke && let Some(window) = app.get_webview_window("main") {
                window.set_size(tauri::LogicalSize::new(480.0, 720.0))?;
            }
            let start_in_tray =
                !isolated && !handoff && tray_ready && initial.general.start_minimized;
            if start_in_tray {
                let bg_active =
                    alerts_engine.has_enabled_rules() || rgb_engine.needs_thermal_telemetry();
                state.minimize(true, bg_active);
            }
            if !state.smoke_test {
                state.sensors.start();
                let auto_snap_dir = store_dir_for_auto_snapshot;
                let _ = std::thread::Builder::new()
                    .name("corewatch-auto-snapshot".into())
                    .spawn(move || {
                        loop {
                            snapshots::wait_for_auto_snapshot_turn(auto_snap_dir.as_deref());
                            let _ = snapshots::maybe_run_auto_snapshot(auto_snap_dir.as_deref());
                        }
                    });
            }
            if let Some(window) = app.get_webview_window("main") {
                let mut restored_maximized = false;
                if !isolated && !narrow_smoke {
                    if let Some(bounds) = initial.window_bounds {
                        let applied = apply_main_window_bounds(&window, &state, bounds);
                        restored_maximized = applied.maximized;
                    }
                    if matches!(
                        initial.window_lock_mode,
                        preferences::WindowLockMode::Position | preferences::WindowLockMode::All
                    ) && let Ok(pos) = window.outer_position()
                    {
                        *lock_or_recover(&state.locked_position) = Some(pos);
                    }
                    if matches!(initial.window_lock_mode, preferences::WindowLockMode::All) {
                        let _ = window.set_resizable(false);
                    }
                }
                app_settings::set_opacity(&window, initial.opacity)
                    .map_err(std::io::Error::other)?;
                if !start_in_tray {
                    state.window_shown_once.store(true, Ordering::Release);
                    window.show()?;
                    if maximized_smoke || restored_maximized {
                        window.maximize()?;
                    }
                } else {
                    webview_mem::suspend_if_hidden(&window);
                }
            }
            hud_win32::init(state.clone());
            hud_win32::attach_app(
                app.handle().clone(),
                initial.hud.clone(),
                initial.theme.accent_light.clone(),
                initial.telemetry.temperature_unit,
            );
            let telemetry_hub = telemetry_hub::TelemetryHub::new();
            app.manage(telemetry_hub.clone());
            let mesh_host = Arc::new(MainMeshHost {
                app: app.handle().clone(),
                state: state.clone(),
                hub: telemetry_hub.clone(),
                alerts: alerts_engine.clone(),
                profiles: profiles_mgr,
                rgb: rgb_engine.clone(),
            });
            let lan_mesh_engine = lan_mesh::LanMeshEngine::open(data_dir.as_deref(), mesh_host);
            lan_mesh_engine.start_if_opted_in(
                state.smoke_test,
                app.state::<Arc<preferences::Store>>()
                    .module_available("homelab"),
            );
            app.manage(lan_mesh_engine);
            start_fast_worker(
                app.handle().clone(),
                state.clone(),
                blackbox_engine,
                telemetry_hub.clone(),
            );
            start_details_worker(
                app.handle().clone(),
                state.clone(),
                alerts_engine,
                rgb_engine,
                historian_engine,
                scenes_engine,
                telemetry_hub,
            );
            if state.smoke_test || state.benchmark_idle {
                let app = app.handle().clone();
                let timeout_secs = if state.benchmark_idle { 120 } else { 105 };
                thread::spawn(move || {
                    thread::sleep(Duration::from_secs(timeout_secs));
                    if !state.rendered.load(Ordering::Acquire) {
                        eprintln!(
                            "Dashboard automated session timed out after {timeout_secs}s before completing."
                        );
                        app.exit(1);
                        std::process::exit(1);
                    }
                });
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("launch CoreWatch dashboard")
        .run(|app, event| {
            if matches!(event, tauri::RunEvent::Exit) {
                perform_safe_shutdown(app);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::{build_webview2_memory_args, clamp_bounds_to_work_area};
    use crate::preferences::WindowBounds;

    #[test]
    fn clamp_bounds_recovers_offscreen_and_keeps_valid_multi_monitor_rect() {
        let on_screen = WindowBounds {
            x: 1920 + 100,
            y: 80,
            width: 1200,
            height: 860,
            maximized: true,
        };
        let kept = clamp_bounds_to_work_area(on_screen, 1920, 0, 3840, 1040);
        assert_eq!(kept, on_screen);

        let offscreen = WindowBounds {
            x: 5000,
            y: -400,
            width: 2400,
            height: 1600,
            maximized: false,
        };
        let clamped = clamp_bounds_to_work_area(offscreen, 0, 0, 1920, 1040);
        assert_eq!(clamped.width, 1920);
        assert_eq!(clamped.height, 1040);
        assert_eq!(clamped.x, 0);
        assert_eq!(clamped.y, 0);
    }

    #[test]
    fn webview2_memory_args_include_tier1_and_conditional_low_memory_flags() {
        let normal = build_webview2_memory_args(false);
        assert!(normal.contains("--renderer-process-limit=1"));
        assert!(normal.contains("--process-per-site"));
        assert!(normal.contains("--js-flags=\"--max-old-space-size=192 --optimize-for-size\""));
        assert!(normal.contains("--disable-extensions"));
        assert!(normal.contains("--disable-spell-checking"));
        assert!(!normal.contains("--disable-gpu "));

        let no_gpu = build_webview2_memory_args(true);
        assert!(no_gpu.contains("--disable-gpu"));
        assert!(no_gpu.contains("--disable-gpu-compositing"));
        assert!(no_gpu.contains("--disk-cache-size=1048576"));
        assert!(no_gpu.contains("--media-cache-size=1048576"));
        assert!(no_gpu.contains("--process-per-site"));
        assert!(!no_gpu.contains("--disable-software-rasterizer"));
    }

    #[test]
    fn diagnostic_summary_redacts_user_host_and_non_loopback_ips() {
        let sample = "User C:\\Users\\Alice\\AppData on WORKSTATION-PC IP 192.168.1.44 and local 127.0.0.1 (build 10.0.22631.4169)";
        let redacted =
            super::redact_diagnostic_text(sample, Some(r"C:\Users\Alice"), Some("WORKSTATION-PC"));
        assert!(!redacted.contains("Alice"));
        assert!(!redacted.contains("WORKSTATION-PC"));
        assert!(!redacted.contains("192.168.1.44"));
        assert!(redacted.contains("<USER>"));
        assert!(redacted.contains("<HOST>"));
        assert!(redacted.contains("<IP>"));
        assert!(redacted.contains("127.0.0.1"));
        assert!(redacted.contains("10.0.22631.4169"));
    }
}
