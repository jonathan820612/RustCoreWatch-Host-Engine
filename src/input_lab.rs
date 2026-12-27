//! Pure-Rust Foreground-Only Win32 Raw Input & Generic HID Diagnostics Engine
//!
//! Zero external crates:
//! - Captures `RIM_TYPEMOUSE`, `RIM_TYPEKEYBOARD`, and `RIM_TYPEHID` on a dedicated
//!   `HWND_MESSAGE` thread using `QueryPerformanceCounter` (microsecond precision).
//! - Privacy & AV guardrail: Raw Input is only registered while the Input & HID Lab
//!   is open, and every `WM_INPUT` packet is dropped unless CoreWatch's main window
//!   is the active foreground window (`GetForegroundWindow()` / `GA_ROOTOWNER`).
//!   Keyboard capture tracks only canonical ANSI scan-code key IDs, hold/chatter
//!   timing, and rollover counts in memory — never logged or persisted to disk.
//! - Uses `HidP_*` (`hid.dll`) to parse arbitrary HID joysticks, HOTAS, throttles,
//!   racing wheels, and controllers dynamically from their HID report descriptor.

use serde::Serialize;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    ffi::{OsString, c_void},
    mem,
    os::windows::ffi::{OsStrExt, OsStringExt},
    ptr,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
};
use windows_sys::Win32::{
    Devices::HumanInterfaceDevice::{
        HIDP_BUTTON_CAPS, HIDP_CAPS, HIDP_STATUS_SUCCESS, HIDP_VALUE_CAPS, HidD_GetProductString,
        HidP_GetButtonCaps, HidP_GetCaps, HidP_GetScaledUsageValue, HidP_GetUsageValue,
        HidP_GetUsages, HidP_GetValueCaps, HidP_Input, PHIDP_PREPARSED_DATA,
    },
    Foundation::{CloseHandle, HANDLE, HWND, INVALID_HANDLE_VALUE, LPARAM, LRESULT, WPARAM},
    Storage::FileSystem::{CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING},
    System::{
        LibraryLoader::GetModuleHandleW,
        Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
    },
    UI::{
        Input::{
            GetRawInputData, GetRawInputDeviceInfoW, GetRawInputDeviceList, HRAWINPUT, RAWHID,
            RAWINPUT, RAWINPUTDEVICE, RAWINPUTDEVICELIST, RAWINPUTHEADER, RAWKEYBOARD, RAWMOUSE,
            RID_DEVICE_INFO, RID_INPUT, RIDEV_DEVNOTIFY, RIDEV_INPUTSINK, RIDEV_NOHOTKEYS,
            RIDEV_REMOVE,
            RIDI_DEVICEINFO, RIDI_DEVICENAME, RIDI_PREPARSEDDATA, RIM_TYPEHID, RIM_TYPEKEYBOARD,
            RIM_TYPEMOUSE, RegisterRawInputDevices,
        },
        WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GA_ROOTOWNER,
            GetAncestor, GetForegroundWindow, GetMessageW, HWND_MESSAGE, MSG, PostMessageW,
            PostQuitMessage, RegisterClassExW, TranslateMessage, WM_APP, WM_INPUT,
            WM_INPUT_DEVICE_CHANGE, WM_QUIT, WNDCLASSEXW,
        },
    },
};

const WM_APP_UPDATE_REG: u32 = WM_APP + 1;
const WM_APP_RESCAN: u32 = WM_APP + 2;

const RI_MOUSE_LEFT_BUTTON_DOWN: u16 = 0x0001;
const RI_MOUSE_LEFT_BUTTON_UP: u16 = 0x0002;
const RI_MOUSE_RIGHT_BUTTON_DOWN: u16 = 0x0004;
const RI_MOUSE_RIGHT_BUTTON_UP: u16 = 0x0008;
const RI_MOUSE_MIDDLE_BUTTON_DOWN: u16 = 0x0010;
const RI_MOUSE_MIDDLE_BUTTON_UP: u16 = 0x0020;
const RI_MOUSE_BUTTON_4_DOWN: u16 = 0x0040;
const RI_MOUSE_BUTTON_4_UP: u16 = 0x0080;
const RI_MOUSE_BUTTON_5_DOWN: u16 = 0x0100;
const RI_MOUSE_BUTTON_5_UP: u16 = 0x0200;
const RI_MOUSE_WHEEL: u16 = 0x0400;
const RI_MOUSE_HWHEEL: u16 = 0x0800;
const MOUSE_MOVE_ABSOLUTE: u16 = 0x0001;

const RI_KEY_BREAK: u16 = 0x0001;
const RI_KEY_E0: u16 = 0x0002;
const RI_KEY_E1: u16 = 0x0004;

const MAX_RECENT_INTERVALS: usize = 120;
const MAX_MOUSE_SAMPLES: usize = 64;
const MAX_KEY_EVENTS: usize = 20;
const MAX_HID_AXES: usize = 12;
const MAX_REPORT_HEX_BYTES: usize = 64;
const MOUSE_CHATTER_MS: f64 = 40.0;
const KEY_CHATTER_MS: f64 = 35.0;
const STALE_HZ_US: u64 = 500_000;

// =========================================================================
// 1. PUBLIC SERIALIZABLE TELEMETRY MODELS
// =========================================================================

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InputLabStatus {
    pub active: bool,
    pub capture_keyboard: bool,
    pub capture_mouse: bool,
    pub capture_hid: bool,
    pub device_count: usize,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RawInputDeviceSummary {
    pub handle_id: String,
    pub kind: String,
    pub name: String,
    pub vid: String,
    pub pid: String,
    pub usage_page: u16,
    pub usage: u16,
    pub usage_name: String,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PollingStats {
    pub current_hz: u32,
    pub peak_hz: u32,
    pub avg_ms: f64,
    pub min_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
    pub jitter_ms: f64,
    pub sample_count: u64,
    pub recent_intervals_ms: Vec<f64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatterEntry {
    pub id: String,
    pub label: String,
    pub count: u32,
    pub shortest_ms: f64,
    pub last_ms: f64,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MouseTelemetry {
    pub buttons_mask: u16,
    pub delta_x: i32,
    pub delta_y: i32,
    pub total_x: i64,
    pub total_y: i64,
    pub total_dist_counts: f64,
    pub wheel_delta: i32,
    pub hwheel_delta: i32,
    pub polling: PollingStats,
    pub click_counts: [u32; 5],
    pub chatter: Vec<ChatterEntry>,
    pub recent_samples: Vec<[i32; 2]>,
    pub last_event_qpc_us: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyEventSample {
    pub code: String,
    pub pressed: bool,
    pub hold_ms: Option<f64>,
    pub interval_ms: Option<f64>,
    pub chatter: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyboardTelemetry {
    pub pressed_keys: Vec<String>,
    pub tested_keys: Vec<String>,
    pub current_rollover: usize,
    pub max_rollover: usize,
    pub polling: PollingStats,
    pub last_hold_ms: Option<f64>,
    pub shortest_hold_ms: Option<f64>,
    pub chatter: Vec<ChatterEntry>,
    pub recent_events: Vec<KeyEventSample>,
    pub last_key_code: Option<String>,
    pub last_event_qpc_us: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HidAxisValue {
    pub name: String,
    pub usage: u16,
    pub raw: i32,
    pub min: i32,
    pub max: i32,
    pub normalized: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HidHatValue {
    pub raw: i32,
    pub angle_deg: Option<f64>,
    pub direction: String,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NormalizedHidGamepad {
    pub lx: f64,
    pub ly: f64,
    pub rx: f64,
    pub ry: f64,
    pub lt: f64,
    pub rt: f64,
    pub buttons_mask: u32,
    pub shell_style: String,
    pub model: String,
    pub has_touchpad: bool,
    pub battery_percent: Option<u8>,
    pub battery_charging: bool,
}

type HidBatteryMap = HashMap<(u16, u16), (u8, bool)>;
static LIVE_HID_BATTERY: OnceLock<Mutex<HidBatteryMap>> = OnceLock::new();

fn record_hid_battery(vid: u16, pid: u16, pct: u8, charging: bool) {
    let map = LIVE_HID_BATTERY.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut guard) = map.lock() {
        guard.insert((vid, pid), (pct.min(100), charging));
    }
}

pub fn latest_hid_battery(vid: u16, pid: u16) -> Option<(u8, bool)> {
    let map = LIVE_HID_BATTERY.get()?;
    map.lock().ok()?.get(&(vid, pid)).copied()
}

pub fn any_live_sony_battery() -> Option<(u8, bool)> {
    let map = LIVE_HID_BATTERY.get()?;
    let guard = map.lock().ok()?;
    guard
        .iter()
        .find(|((vid, _), _)| *vid == 0x054C)
        .map(|(_, &v)| v)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GenericHidState {
    pub handle_id: String,
    pub name: String,
    pub vid: String,
    pub pid: String,
    pub usage_name: String,
    pub button_count: usize,
    pub pressed_buttons: Vec<u16>,
    pub tested_buttons: Vec<u16>,
    pub axes: Vec<HidAxisValue>,
    pub hat: Option<HidHatValue>,
    pub normalized_gamepad: Option<NormalizedHidGamepad>,
    pub polling: PollingStats,
    pub last_report_hex: String,
    pub report_count: u64,
    pub last_event_qpc_us: u64,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InputLabSnapshot {
    pub active: bool,
    pub foreground_ok: bool,
    pub qpc_now_us: u64,
    pub devices: Vec<RawInputDeviceSummary>,
    pub mouse: MouseTelemetry,
    pub keyboard: KeyboardTelemetry,
    pub hid_devices: Vec<GenericHidState>,
}

// =========================================================================
// 2. INTERNAL ACCUMULATORS (QPC TIMING, POLLING, CHATTER, HID CACHE)
// =========================================================================

#[derive(Default)]
struct PollingTracker {
    last_qpc_us: u64,
    peak_hz: u32,
    sample_count: u64,
    intervals_ms: VecDeque<f64>,
}

impl PollingTracker {
    fn record(&mut self, qpc_us: u64) -> Option<f64> {
        self.sample_count = self.sample_count.saturating_add(1);
        let prev = self.last_qpc_us;
        self.last_qpc_us = qpc_us;
        if prev == 0 || qpc_us <= prev {
            return None;
        }
        let dt_ms = (qpc_us - prev) as f64 / 1000.0;
        if (0.05..=250.0).contains(&dt_ms) {
            self.intervals_ms.push_back(dt_ms);
            while self.intervals_ms.len() > MAX_RECENT_INTERVALS {
                self.intervals_ms.pop_front();
            }
            if let Some(stats_hz) = self.window_avg_hz()
                && stats_hz > self.peak_hz
            {
                self.peak_hz = stats_hz;
            }
        }
        Some(dt_ms)
    }

    fn window_avg_hz(&self) -> Option<u32> {
        let count = self.intervals_ms.len().min(20);
        if count == 0 {
            return None;
        }
        let sum: f64 = self.intervals_ms.iter().rev().take(count).sum();
        let avg = sum / count as f64;
        if avg > 0.01 {
            Some((1000.0 / avg).round().clamp(1.0, 16000.0) as u32)
        } else {
            None
        }
    }

    fn snapshot(&self, now_qpc_us: u64) -> PollingStats {
        let is_live =
            self.last_qpc_us > 0 && now_qpc_us.saturating_sub(self.last_qpc_us) <= STALE_HZ_US;
        let current_hz = if is_live {
            self.window_avg_hz().unwrap_or(0)
        } else {
            0
        };
        if self.intervals_ms.is_empty() {
            return PollingStats {
                current_hz,
                peak_hz: self.peak_hz,
                sample_count: self.sample_count,
                ..PollingStats::default()
            };
        }
        let mut sorted: Vec<f64> = self.intervals_ms.iter().copied().collect();
        sorted.sort_by(f64::total_cmp);
        let n = sorted.len() as f64;
        let avg_ms = sorted.iter().sum::<f64>() / n;
        let min_ms = sorted[0];
        let max_ms = sorted[sorted.len() - 1];
        let p99_idx = ((sorted.len() - 1) as f64 * 0.99).round() as usize;
        let p99_ms = sorted[p99_idx.min(sorted.len() - 1)];
        let var = sorted
            .iter()
            .map(|&v| {
                let d = v - avg_ms;
                d * d
            })
            .sum::<f64>()
            / n;
        PollingStats {
            current_hz,
            peak_hz: self.peak_hz,
            avg_ms: round2(avg_ms),
            min_ms: round2(min_ms),
            p99_ms: round2(p99_ms),
            max_ms: round2(max_ms),
            jitter_ms: round2(var.sqrt()),
            sample_count: self.sample_count,
            recent_intervals_ms: self.intervals_ms.iter().copied().map(round2).collect(),
        }
    }

    fn reset(&mut self) {
        *self = Self::default();
    }
}

#[derive(Default, Clone)]
struct ChatterTracker {
    entries: HashMap<String, (String, ChatterState)>,
}

#[derive(Default, Clone)]
struct ChatterState {
    count: u32,
    shortest_ms: f64,
    last_ms: f64,
    last_press_qpc_us: u64,
}

impl ChatterTracker {
    fn record_press(
        &mut self,
        id: &str,
        label: &str,
        qpc_us: u64,
        threshold_ms: f64,
    ) -> (Option<f64>, bool) {
        let entry = self
            .entries
            .entry(id.to_string())
            .or_insert_with(|| (label.to_string(), ChatterState::default()));
        let state = &mut entry.1;
        let dt_ms = if state.last_press_qpc_us > 0 && qpc_us > state.last_press_qpc_us {
            Some((qpc_us - state.last_press_qpc_us) as f64 / 1000.0)
        } else {
            None
        };
        state.last_press_qpc_us = qpc_us;
        if let Some(ms) = dt_ms {
            state.last_ms = ms;
            if state.shortest_ms == 0.0 || ms < state.shortest_ms {
                state.shortest_ms = ms;
            }
            if ms > 0.05 && ms < threshold_ms {
                state.count = state.count.saturating_add(1);
                return (Some(round2(ms)), true);
            }
        }
        (dt_ms.map(round2), false)
    }

    fn snapshot(&self) -> Vec<ChatterEntry> {
        let mut out: Vec<ChatterEntry> = self
            .entries
            .iter()
            .filter(|(_, (_, s))| s.shortest_ms > 0.0)
            .map(|(id, (label, s))| ChatterEntry {
                id: id.clone(),
                label: label.clone(),
                count: s.count,
                shortest_ms: round2(s.shortest_ms),
                last_ms: round2(s.last_ms),
            })
            .collect();
        out.sort_by(|a, b| {
            b.count
                .cmp(&a.count)
                .then_with(|| a.shortest_ms.total_cmp(&b.shortest_ms))
        });
        out
    }
}

#[derive(Default)]
struct MouseAccumulator {
    buttons_mask: u16,
    delta_x: i32,
    delta_y: i32,
    total_x: i64,
    total_y: i64,
    total_dist_counts: f64,
    wheel_delta: i32,
    hwheel_delta: i32,
    polling: PollingTracker,
    click_counts: [u32; 5],
    chatter: ChatterTracker,
    recent_samples: VecDeque<[i32; 2]>,
    last_event_qpc_us: u64,
}

impl MouseAccumulator {
    fn reset(&mut self) {
        let mask = self.buttons_mask;
        *self = Self::default();
        self.buttons_mask = mask;
    }
}

#[derive(Default)]
struct KeyboardAccumulator {
    pressed_order: Vec<String>,
    press_qpc: HashMap<String, u64>,
    tested_keys: HashSet<String>,
    max_rollover: usize,
    polling: PollingTracker,
    last_hold_ms: Option<f64>,
    shortest_hold_ms: Option<f64>,
    chatter: ChatterTracker,
    recent_events: VecDeque<KeyEventSample>,
    last_key_code: Option<String>,
    last_event_qpc_us: u64,
}

impl KeyboardAccumulator {
    fn reset(&mut self) {
        *self = Self::default();
    }
}

struct CachedHidValueCap {
    usage_page: u16,
    usage: u16,
    link_collection: u16,
    logical_min: i32,
    logical_max: i32,
    is_signed: bool,
    is_hat: bool,
    name: String,
}

struct CachedHidButtonCap {
    usage_page: u16,
    link_collection: u16,
    usage_min: u16,
    usage_max: u16,
}

struct CachedHidDevice {
    handle_id: String,
    name: String,
    vid: String,
    pid: String,
    usage_name: String,
    preparsed: Vec<u8>,
    button_caps: Vec<CachedHidButtonCap>,
    value_caps: Vec<CachedHidValueCap>,
    button_count: usize,
    pressed_buttons: Vec<u16>,
    tested_buttons: HashSet<u16>,
    axes: Vec<HidAxisValue>,
    hat: Option<HidHatValue>,
    normalized_gamepad: Option<NormalizedHidGamepad>,
    polling: PollingTracker,
    last_report_hex: String,
    report_count: u64,
    last_event_qpc_us: u64,
}

#[derive(Default)]
struct InputLabState {
    active: bool,
    foreground_ok: bool,
    main_hwnd: isize,
    capture_keyboard: bool,
    capture_mouse: bool,
    capture_hid: bool,
    suppress_hotkeys: bool,
    devices: Vec<RawInputDeviceSummary>,
    mouse: MouseAccumulator,
    keyboard: KeyboardAccumulator,
    hid_devices: HashMap<usize, CachedHidDevice>,
}

struct EngineRuntime {
    listener_hwnd: isize,
    thread: Option<JoinHandle<()>>,
    state: Arc<Mutex<InputLabState>>,
}

static ENGINE: OnceLock<Mutex<Option<EngineRuntime>>> = OnceLock::new();
static QPC_FREQ: OnceLock<i64> = OnceLock::new();
static KEYBOARD_HOTKEY_LOCK: AtomicBool = AtomicBool::new(false);

pub fn is_keyboard_hotkey_lock_active() -> bool {
    KEYBOARD_HOTKEY_LOCK.load(Ordering::Acquire)
}

fn engine_mutex() -> &'static Mutex<Option<EngineRuntime>> {
    ENGINE.get_or_init(|| Mutex::new(None))
}

fn qpc_now_us() -> u64 {
    let freq = *QPC_FREQ.get_or_init(|| {
        let mut f = 0i64;
        unsafe { QueryPerformanceFrequency(&mut f) };
        f.max(1)
    });
    let mut counter = 0i64;
    unsafe { QueryPerformanceCounter(&mut counter) };
    ((counter as i128 * 1_000_000) / freq as i128).max(0) as u64
}

#[inline]
fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn is_window_foreground(main_hwnd: isize) -> bool {
    if main_hwnd == 0 {
        return false;
    }
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_null() {
            return false;
        }
        let fg_id = fg as isize;
        if fg_id == main_hwnd {
            return true;
        }
        let root = GetAncestor(fg, GA_ROOTOWNER);
        !root.is_null() && (root as isize) == main_hwnd
    }
}

// =========================================================================
// 3. PUBLIC CONTROL & POLLING API
// =========================================================================

pub fn is_running() -> bool {
    engine_mutex()
        .lock()
        .ok()
        .and_then(|g| {
            g.as_ref()
                .and_then(|rt| rt.state.lock().ok().map(|s| s.active))
        })
        .unwrap_or(false)
}

pub fn start(
    main_hwnd: isize,
    capture_keyboard: bool,
    capture_mouse: bool,
    capture_hid: bool,
    suppress_hotkeys: bool,
) -> Result<InputLabStatus, String> {
    if let Some(ac) = crate::game_profiles::detect_active_anticheat_now() {
        stop_if_running();
        return Ok(InputLabStatus {
            active: false,
            capture_keyboard: false,
            capture_mouse: false,
            capture_hid: false,
            device_count: 0,
            message: format!(
                "Anti-Cheat Safe Mode ({ac} active): Raw Input capture is paused while an anti-cheat is running."
            ),
        });
    }

    let hotkey_lock = capture_keyboard && suppress_hotkeys;
    let mut guard = engine_mutex()
        .lock()
        .map_err(|_| "Input Lab lock poisoned")?;

    if let Some(rt) = guard.as_ref() {
        {
            let mut st = rt.state.lock().map_err(|_| "Input Lab state poisoned")?;
            st.main_hwnd = main_hwnd;
            st.capture_keyboard = capture_keyboard;
            st.capture_mouse = capture_mouse;
            st.capture_hid = capture_hid;
            st.suppress_hotkeys = hotkey_lock;
            st.active = capture_keyboard || capture_mouse || capture_hid;
            st.foreground_ok = is_window_foreground(main_hwnd);
        }
        KEYBOARD_HOTKEY_LOCK.store(hotkey_lock, Ordering::Release);
        if rt.listener_hwnd != 0 {
            unsafe {
                PostMessageW(rt.listener_hwnd as HWND, WM_APP_UPDATE_REG, 0, 0);
            }
        }
        let st = rt.state.lock().map_err(|_| "Input Lab state poisoned")?;
        return Ok(InputLabStatus {
            active: st.active,
            capture_keyboard,
            capture_mouse,
            capture_hid,
            device_count: st.devices.len(),
            message: status_message(&st),
        });
    }

    let state = Arc::new(Mutex::new(InputLabState {
        active: capture_keyboard || capture_mouse || capture_hid,
        foreground_ok: is_window_foreground(main_hwnd),
        main_hwnd,
        capture_keyboard,
        capture_mouse,
        capture_hid,
        suppress_hotkeys: hotkey_lock,
        devices: enumerate_raw_devices(),
        ..InputLabState::default()
    }));
    KEYBOARD_HOTKEY_LOCK.store(hotkey_lock, Ordering::Release);

    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<isize, String>>();
    let thread_state = Arc::clone(&state);
    let handle = thread::Builder::new()
        .name("corewatch-input-lab".into())
        .spawn(move || run_raw_input_loop(thread_state, ready_tx))
        .map_err(|e| format!("Failed to spawn Input Lab listener thread: {e}"))?;

    let hwnd_res = ready_rx
        .recv()
        .map_err(|_| "Input Lab listener exited before initialization".to_string())?;
    let listener_hwnd = match hwnd_res {
        Ok(h) => h,
        Err(err) => {
            let _ = handle.join();
            return Err(err);
        }
    };

    *guard = Some(EngineRuntime {
        listener_hwnd,
        thread: Some(handle),
        state: Arc::clone(&state),
    });

    let st = state.lock().map_err(|_| "Input Lab state poisoned")?;
    Ok(InputLabStatus {
        active: st.active,
        capture_keyboard,
        capture_mouse,
        capture_hid,
        device_count: st.devices.len(),
        message: status_message(&st),
    })
}

pub fn stop_if_running() {
    KEYBOARD_HOTKEY_LOCK.store(false, Ordering::Release);
    let Ok(mut guard) = engine_mutex().lock() else {
        return;
    };
    let Some(mut rt) = guard.take() else {
        return;
    };
    if let Ok(mut st) = rt.state.lock() {
        st.active = false;
        st.capture_keyboard = false;
        st.capture_mouse = false;
        st.capture_hid = false;
        st.suppress_hotkeys = false;
    }
    if rt.listener_hwnd != 0 {
        unsafe {
            PostMessageW(rt.listener_hwnd as HWND, WM_QUIT, 0, 0);
        }
    }
    if let Some(handle) = rt.thread.take() {
        let _ = handle.join();
    }
}

pub fn poll_snapshot() -> InputLabSnapshot {
    let now_us = qpc_now_us();
    let Ok(guard) = engine_mutex().lock() else {
        return InputLabSnapshot::default();
    };
    let Some(rt) = guard.as_ref() else {
        return InputLabSnapshot {
            qpc_now_us: now_us,
            devices: enumerate_raw_devices(),
            ..InputLabSnapshot::default()
        };
    };
    let Ok(mut st) = rt.state.lock() else {
        return InputLabSnapshot::default();
    };
    st.foreground_ok = is_window_foreground(st.main_hwnd);

    let mouse = MouseTelemetry {
        buttons_mask: st.mouse.buttons_mask,
        delta_x: st.mouse.delta_x,
        delta_y: st.mouse.delta_y,
        total_x: st.mouse.total_x,
        total_y: st.mouse.total_y,
        total_dist_counts: round2(st.mouse.total_dist_counts),
        wheel_delta: st.mouse.wheel_delta,
        hwheel_delta: st.mouse.hwheel_delta,
        polling: st.mouse.polling.snapshot(now_us),
        click_counts: st.mouse.click_counts,
        chatter: st.mouse.chatter.snapshot(),
        recent_samples: st.mouse.recent_samples.drain(..).collect(),
        last_event_qpc_us: st.mouse.last_event_qpc_us,
    };
    // Clear incremental per-poll deltas after reading
    st.mouse.delta_x = 0;
    st.mouse.delta_y = 0;
    st.mouse.wheel_delta = 0;
    st.mouse.hwheel_delta = 0;

    let mut tested_keys: Vec<String> = st.keyboard.tested_keys.iter().cloned().collect();
    tested_keys.sort();
    let keyboard = KeyboardTelemetry {
        pressed_keys: st.keyboard.pressed_order.clone(),
        tested_keys,
        current_rollover: st.keyboard.pressed_order.len(),
        max_rollover: st.keyboard.max_rollover,
        polling: st.keyboard.polling.snapshot(now_us),
        last_hold_ms: st.keyboard.last_hold_ms.map(round2),
        shortest_hold_ms: st.keyboard.shortest_hold_ms.map(round2),
        chatter: st.keyboard.chatter.snapshot(),
        recent_events: st.keyboard.recent_events.iter().cloned().collect(),
        last_key_code: st.keyboard.last_key_code.clone(),
        last_event_qpc_us: st.keyboard.last_event_qpc_us,
    };

    let mut hid_devices: Vec<GenericHidState> = st
        .hid_devices
        .values()
        .map(|h| {
            let mut tested: Vec<u16> = h.tested_buttons.iter().copied().collect();
            tested.sort_unstable();
            GenericHidState {
                handle_id: h.handle_id.clone(),
                name: h.name.clone(),
                vid: h.vid.clone(),
                pid: h.pid.clone(),
                usage_name: h.usage_name.clone(),
                button_count: h.button_count,
                pressed_buttons: h.pressed_buttons.clone(),
                tested_buttons: tested,
                axes: h.axes.clone(),
                hat: h.hat.clone(),
                normalized_gamepad: h.normalized_gamepad.clone(),
                polling: h.polling.snapshot(now_us),
                last_report_hex: h.last_report_hex.clone(),
                report_count: h.report_count,
                last_event_qpc_us: h.last_event_qpc_us,
            }
        })
        .collect();
    hid_devices.sort_by(|a, b| {
        a.name
            .cmp(&b.name)
            .then_with(|| a.handle_id.cmp(&b.handle_id))
    });

    InputLabSnapshot {
        active: st.active,
        foreground_ok: st.foreground_ok,
        qpc_now_us: now_us,
        devices: st.devices.clone(),
        mouse,
        keyboard,
        hid_devices,
    }
}

pub fn reset(scope: &str) -> Result<(), String> {
    let guard = engine_mutex()
        .lock()
        .map_err(|_| "Input Lab lock poisoned")?;
    let Some(rt) = guard.as_ref() else {
        return Ok(());
    };
    let rescan = scope == "rescan";
    {
        let mut st = rt.state.lock().map_err(|_| "Input Lab state poisoned")?;
        match scope {
            "mouse" => st.mouse.reset(),
            "keyboard" => st.keyboard.reset(),
            "hid" => {
                for dev in st.hid_devices.values_mut() {
                    dev.tested_buttons.clear();
                    dev.polling.reset();
                    dev.report_count = 0;
                }
            }
            "rescan" => {
                st.devices = enumerate_raw_devices();
            }
            _ => {
                st.mouse.reset();
                st.keyboard.reset();
                for dev in st.hid_devices.values_mut() {
                    dev.tested_buttons.clear();
                    dev.polling.reset();
                    dev.report_count = 0;
                }
            }
        }
    }
    if rescan && rt.listener_hwnd != 0 {
        unsafe {
            PostMessageW(rt.listener_hwnd as HWND, WM_APP_RESCAN, 0, 0);
        }
    }
    Ok(())
}

fn status_message(st: &InputLabState) -> String {
    if !st.active {
        return "Raw Input capture paused (standby).".to_string();
    }
    let mut parts = Vec::new();
    if st.capture_mouse {
        parts.push("Mouse");
    }
    if st.capture_keyboard {
        if st.suppress_hotkeys {
            parts.push("ANSI Keyboard · Hotkeys Locked");
        } else {
            parts.push("ANSI Keyboard");
        }
    }
    if st.capture_hid {
        parts.push("Generic HID");
    }
    format!(
        "Foreground-only Raw Input active ({}) · {} devices enumerated.",
        parts.join(" + "),
        st.devices.len()
    )
}

// =========================================================================
// 4. DEDICATED RAW INPUT MESSAGE WINDOW LOOP
// =========================================================================

struct WindowLoopCtx {
    state: Arc<Mutex<InputLabState>>,
    raw_buf: Vec<u8>,
    hid_usages_buf: Vec<u16>,
}

fn run_raw_input_loop(
    state: Arc<Mutex<InputLabState>>,
    ready_tx: std::sync::mpsc::Sender<Result<isize, String>>,
) {
    let h_instance = unsafe { GetModuleHandleW(ptr::null()) };
    let class_name = crate::native::wide("CoreWatchInputLabRawMsg");
    let wc = WNDCLASSEXW {
        cbSize: mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(raw_input_wnd_proc),
        hInstance: h_instance,
        lpszClassName: class_name.as_ptr(),
        ..unsafe { mem::zeroed() }
    };
    unsafe { RegisterClassExW(&wc) };

    let mut ctx = Box::new(WindowLoopCtx {
        state: Arc::clone(&state),
        raw_buf: vec![0u8; 256],
        hid_usages_buf: vec![0u16; 256],
    });
    let ctx_ptr = (&mut *ctx) as *mut WindowLoopCtx as *const c_void;

    let hwnd = unsafe {
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            class_name.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            ptr::null_mut(),
            h_instance,
            ctx_ptr,
        )
    };
    if hwnd.is_null() {
        let _ = ready_tx.send(Err(
            "Failed to create Win32 Raw Input message window.".into()
        ));
        return;
    }

    // Store raw pointer cleanly via SetWindowLongPtrW? Not needed if we register via GWLP_USERDATA
    // Let's keep it ultra-simple: store ctx_ptr in thread-local! Zero GetWindowLongPtrW calls needed.
    RAW_CTX.with(|cell| cell.set(ctx_ptr as usize));

    apply_raw_input_registration(hwnd, &state);
    let _ = ready_tx.send(Ok(hwnd as isize));

    let mut msg: MSG = unsafe { mem::zeroed() };
    loop {
        let res = unsafe { GetMessageW(&mut msg, ptr::null_mut(), 0, 0) };
        if res <= 0 {
            break;
        }
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    unregister_all_raw_input();
    RAW_CTX.with(|cell| cell.set(0));
    unsafe {
        DestroyWindow(hwnd);
    }
}

thread_local! {
    static RAW_CTX: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

unsafe extern "system" fn raw_input_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_INPUT => {
            RAW_CTX.with(|cell| {
                let p = cell.get();
                if p != 0 {
                    let ctx = unsafe { &mut *(p as *mut WindowLoopCtx) };
                    handle_wm_input(ctx, lparam as HRAWINPUT);
                }
            });
            0
        }
        WM_INPUT_DEVICE_CHANGE => {
            RAW_CTX.with(|cell| {
                let p = cell.get();
                if p != 0 {
                    let ctx = unsafe { &mut *(p as *mut WindowLoopCtx) };
                    if let Ok(mut st) = ctx.state.lock() {
                        // On removal (GIDC_REMOVAL = 2), drop stale cached HID descriptor
                        if wparam == 2 {
                            st.hid_devices.remove(&(lparam as usize));
                        }
                        st.devices = enumerate_raw_devices();
                    }
                }
            });
            0
        }
        WM_APP_UPDATE_REG => {
            RAW_CTX.with(|cell| {
                let p = cell.get();
                if p != 0 {
                    let ctx = unsafe { &*(p as *const WindowLoopCtx) };
                    apply_raw_input_registration(hwnd, &ctx.state);
                }
            });
            0
        }
        WM_APP_RESCAN => {
            RAW_CTX.with(|cell| {
                let p = cell.get();
                if p != 0 {
                    let ctx = unsafe { &*(p as *const WindowLoopCtx) };
                    if let Ok(mut st) = ctx.state.lock() {
                        st.devices = enumerate_raw_devices();
                    }
                }
            });
            0
        }
        WM_QUIT => {
            unsafe { PostQuitMessage(0) };
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn keyboard_raw_input_flags(enabled: bool, suppress_hotkeys: bool) -> u32 {
    if !enabled {
        RIDEV_REMOVE
    } else if suppress_hotkeys {
        RIDEV_INPUTSINK | RIDEV_DEVNOTIFY | RIDEV_NOHOTKEYS
    } else {
        RIDEV_INPUTSINK | RIDEV_DEVNOTIFY
    }
}

fn apply_raw_input_registration(hwnd: HWND, state: &Arc<Mutex<InputLabState>>) {
    let (kb, mouse, hid, suppress_hotkeys) = state
        .lock()
        .map(|s| {
            (
                s.capture_keyboard,
                s.capture_mouse,
                s.capture_hid,
                s.suppress_hotkeys,
            )
        })
        .unwrap_or((false, false, false, false));

    let hotkey_lock = kb && suppress_hotkeys;
    KEYBOARD_HOTKEY_LOCK.store(hotkey_lock, Ordering::Release);

    let dev = |usage: u16, enabled: bool| -> RAWINPUTDEVICE {
        RAWINPUTDEVICE {
            usUsagePage: 0x01,
            usUsage: usage,
            dwFlags: if enabled {
                RIDEV_INPUTSINK | RIDEV_DEVNOTIFY
            } else {
                RIDEV_REMOVE
            },
            hwndTarget: if enabled { hwnd } else { ptr::null_mut() },
        }
    };
    let kb_dev = |with_nohotkeys: bool| -> RAWINPUTDEVICE {
        RAWINPUTDEVICE {
            usUsagePage: 0x01,
            usUsage: 0x06,
            dwFlags: keyboard_raw_input_flags(kb, with_nohotkeys),
            hwndTarget: if kb { hwnd } else { ptr::null_mut() },
        }
    };

    let mut devices = [
        dev(0x02, mouse),      // Mouse (never set 0x0200 here — that is RIDEV_CAPTUREMOUSE)
        kb_dev(hotkey_lock),   // Keyboard
        dev(0x04, hid),        // Joystick
        dev(0x05, hid),        // Gamepad
        dev(0x08, hid),        // Multi-axis Controller
    ];
    let ok = unsafe {
        RegisterRawInputDevices(
            devices.as_ptr(),
            devices.len() as u32,
            mem::size_of::<RAWINPUTDEVICE>() as u32,
        )
    };
    if ok == 0 && hotkey_lock {
        devices[1] = kb_dev(false);
        unsafe {
            RegisterRawInputDevices(
                devices.as_ptr(),
                devices.len() as u32,
                mem::size_of::<RAWINPUTDEVICE>() as u32,
            );
        }
    }
}

fn unregister_all_raw_input() {
    let devices = [0x02u16, 0x06, 0x04, 0x05, 0x08].map(|usage| RAWINPUTDEVICE {
        usUsagePage: 0x01,
        usUsage: usage,
        dwFlags: RIDEV_REMOVE,
        hwndTarget: ptr::null_mut(),
    });
    unsafe {
        RegisterRawInputDevices(
            devices.as_ptr(),
            devices.len() as u32,
            mem::size_of::<RAWINPUTDEVICE>() as u32,
        );
    }
}

// =========================================================================
// 5. PACKET DECODERS (FOREGROUND-GATED)
// =========================================================================

fn handle_wm_input(ctx: &mut WindowLoopCtx, h_raw: HRAWINPUT) {
    let mut size: u32 = 0;
    let hdr_size = mem::size_of::<RAWINPUTHEADER>() as u32;
    let r = unsafe { GetRawInputData(h_raw, RID_INPUT, ptr::null_mut(), &mut size, hdr_size) };
    if r == u32::MAX || size == 0 || size > 65536 {
        return;
    }
    if ctx.raw_buf.len() < size as usize {
        ctx.raw_buf.resize(size as usize, 0);
    }
    let copied = unsafe {
        GetRawInputData(
            h_raw,
            RID_INPUT,
            ctx.raw_buf.as_mut_ptr().cast(),
            &mut size,
            hdr_size,
        )
    };
    if copied == u32::MAX || copied < hdr_size {
        return;
    }

    let qpc_us = qpc_now_us();
    let raw = unsafe { &*(ctx.raw_buf.as_ptr() as *const RAWINPUT) };
    let dw_type = raw.header.dwType;
    let h_device = raw.header.hDevice;

    let Ok(mut st) = ctx.state.lock() else {
        return;
    };
    if !st.active {
        return;
    }
    let fg_ok = is_window_foreground(st.main_hwnd);
    st.foreground_ok = fg_ok;
    if !fg_ok {
        return;
    }

    if dw_type == RIM_TYPEMOUSE && st.capture_mouse {
        let mouse = unsafe { raw.data.mouse };
        process_mouse_packet(&mut st.mouse, &mouse, qpc_us);
    } else if dw_type == RIM_TYPEKEYBOARD && st.capture_keyboard {
        let kb = unsafe { raw.data.keyboard };
        process_keyboard_packet(&mut st.keyboard, &kb, qpc_us);
    } else if dw_type == RIM_TYPEHID && st.capture_hid {
        let hid_ptr = unsafe { &raw.data.hid as *const RAWHID };
        let (dw_size_hid, dw_count) = unsafe { ((*hid_ptr).dwSizeHid, (*hid_ptr).dwCount) };
        let data_offset = unsafe {
            (&(*hid_ptr).bRawData as *const u8 as usize)
                .saturating_sub(ctx.raw_buf.as_ptr() as usize)
        };
        let report_total = (dw_size_hid as usize).saturating_mul(dw_count as usize);
        if data_offset + report_total <= copied as usize && dw_size_hid > 0 && dw_count > 0 {
            let mut report_copy =
                ctx.raw_buf[data_offset..data_offset + dw_size_hid as usize].to_vec();
            process_hid_packet(
                &mut st,
                h_device,
                &mut report_copy,
                &mut ctx.hid_usages_buf,
                qpc_us,
            );
        }
    }
}

fn process_mouse_packet(acc: &mut MouseAccumulator, m: &RAWMOUSE, qpc_us: u64) {
    acc.last_event_qpc_us = qpc_us;
    acc.polling.record(qpc_us);

    let flags = unsafe { m.Anonymous.Anonymous.usButtonFlags };
    let data = unsafe { m.Anonymous.Anonymous.usButtonData } as i16;

    const BTNS: [(u16, u16, u16, usize, &str, &str); 5] = [
        (
            RI_MOUSE_LEFT_BUTTON_DOWN,
            RI_MOUSE_LEFT_BUTTON_UP,
            0x01,
            0,
            "lmb",
            "LMB",
        ),
        (
            RI_MOUSE_RIGHT_BUTTON_DOWN,
            RI_MOUSE_RIGHT_BUTTON_UP,
            0x02,
            1,
            "rmb",
            "RMB",
        ),
        (
            RI_MOUSE_MIDDLE_BUTTON_DOWN,
            RI_MOUSE_MIDDLE_BUTTON_UP,
            0x04,
            2,
            "mmb",
            "MMB",
        ),
        (
            RI_MOUSE_BUTTON_4_DOWN,
            RI_MOUSE_BUTTON_4_UP,
            0x08,
            3,
            "x1",
            "Side Back (X1)",
        ),
        (
            RI_MOUSE_BUTTON_5_DOWN,
            RI_MOUSE_BUTTON_5_UP,
            0x10,
            4,
            "x2",
            "Side Fwd (X2)",
        ),
    ];
    for (down, up, mask, idx, id, label) in BTNS {
        if (flags & down) != 0 {
            acc.buttons_mask |= mask;
            acc.click_counts[idx] = acc.click_counts[idx].saturating_add(1);
            acc.chatter
                .record_press(id, label, qpc_us, MOUSE_CHATTER_MS);
        }
        if (flags & up) != 0 {
            acc.buttons_mask &= !mask;
        }
    }

    if (flags & RI_MOUSE_WHEEL) != 0 {
        acc.wheel_delta += data as i32;
    }
    if (flags & RI_MOUSE_HWHEEL) != 0 {
        acc.hwheel_delta += data as i32;
    }

    let is_abs = (m.usFlags & MOUSE_MOVE_ABSOLUTE) != 0;
    if !is_abs && (m.lLastX != 0 || m.lLastY != 0) {
        acc.delta_x = acc.delta_x.saturating_add(m.lLastX);
        acc.delta_y = acc.delta_y.saturating_add(m.lLastY);
        acc.total_x = acc.total_x.saturating_add(m.lLastX as i64);
        acc.total_y = acc.total_y.saturating_add(m.lLastY as i64);
        acc.total_dist_counts += ((m.lLastX as f64).powi(2) + (m.lLastY as f64).powi(2)).sqrt();
        acc.recent_samples.push_back([m.lLastX, m.lLastY]);
        while acc.recent_samples.len() > MAX_MOUSE_SAMPLES {
            acc.recent_samples.pop_front();
        }
    }
}

fn process_keyboard_packet(acc: &mut KeyboardAccumulator, kb: &RAWKEYBOARD, qpc_us: u64) {
    // Windows sends 0xFF make codes for certain fake shift sequences (e.g. NumLock state).
    if kb.MakeCode == 0x00FF || kb.VKey == 0x00FF {
        return;
    }
    let Some(code) = decode_ansi_key(kb.MakeCode, kb.Flags, kb.VKey) else {
        return;
    };
    let is_break = (kb.Flags & RI_KEY_BREAK) != 0;
    let is_already_pressed = acc.press_qpc.contains_key(code);

    if is_break {
        acc.last_event_qpc_us = qpc_us;
        acc.polling.record(qpc_us);
        let hold_ms = acc.press_qpc.remove(code).and_then(|start| {
            if qpc_us > start {
                let ms = (qpc_us - start) as f64 / 1000.0;
                acc.last_hold_ms = Some(ms);
                if acc.shortest_hold_ms.is_none_or(|prev| ms < prev) && ms >= 0.2 {
                    acc.shortest_hold_ms = Some(ms);
                }
                Some(round2(ms))
            } else {
                None
            }
        });
        acc.pressed_order.retain(|k| k != code);
        push_key_event(
            acc,
            KeyEventSample {
                code: code.to_string(),
                pressed: false,
                hold_ms,
                interval_ms: None,
                chatter: false,
            },
        );
        return;
    }

    // Filter OS key auto-repeat while key is still physically held down
    if is_already_pressed {
        return;
    }

    acc.last_event_qpc_us = qpc_us;
    acc.polling.record(qpc_us);
    acc.press_qpc.insert(code.to_string(), qpc_us);
    acc.pressed_order.push(code.to_string());
    acc.tested_keys.insert(code.to_string());
    acc.last_key_code = Some(code.to_string());
    if acc.pressed_order.len() > acc.max_rollover {
        acc.max_rollover = acc.pressed_order.len();
    }

    let (interval_ms, chatter) = acc.chatter.record_press(code, code, qpc_us, KEY_CHATTER_MS);
    push_key_event(
        acc,
        KeyEventSample {
            code: code.to_string(),
            pressed: true,
            hold_ms: None,
            interval_ms,
            chatter,
        },
    );
}

fn push_key_event(acc: &mut KeyboardAccumulator, ev: KeyEventSample) {
    acc.recent_events.push_front(ev);
    while acc.recent_events.len() > MAX_KEY_EVENTS {
        acc.recent_events.pop_back();
    }
}

/// Maps Win32 `RAWKEYBOARD` `(MakeCode, Flags, VKey)` to canonical ANSI DOM `KeyboardEvent.code` names.
pub fn decode_ansi_key(make_code: u16, flags: u16, vkey: u16) -> Option<&'static str> {
    let e0 = (flags & RI_KEY_E0) != 0;
    let e1 = (flags & RI_KEY_E1) != 0;

    if e1 || vkey == 0x13 {
        return Some("Pause");
    }
    // PrintScreen emits E0 + 0x37 (or VKey 0x2C without E1)
    if (e0 && make_code == 0x37) || vkey == 0x2C {
        return Some("PrintScreen");
    }

    if e0 {
        return match make_code {
            0x1C => Some("NumpadEnter"),
            0x1D => Some("ControlRight"),
            0x35 => Some("NumpadDivide"),
            0x38 => Some("AltRight"),
            0x47 => Some("Home"),
            0x48 => Some("ArrowUp"),
            0x49 => Some("PageUp"),
            0x4B => Some("ArrowLeft"),
            0x4D => Some("ArrowRight"),
            0x4F => Some("End"),
            0x50 => Some("ArrowDown"),
            0x51 => Some("PageDown"),
            0x52 => Some("Insert"),
            0x53 => Some("Delete"),
            0x5B => Some("MetaLeft"),
            0x5C => Some("MetaRight"),
            0x5D => Some("ContextMenu"),
            _ => match vkey {
                0x5B => Some("MetaLeft"),
                0x5C => Some("MetaRight"),
                0x5D => Some("ContextMenu"),
                0x2D => Some("Insert"),
                0x2E => Some("Delete"),
                0x24 => Some("Home"),
                0x23 => Some("End"),
                0x21 => Some("PageUp"),
                0x22 => Some("PageDown"),
                0x26 => Some("ArrowUp"),
                0x28 => Some("ArrowDown"),
                0x25 => Some("ArrowLeft"),
                0x27 => Some("ArrowRight"),
                _ => None,
            },
        };
    }

    match make_code {
        0x01 => Some("Escape"),
        0x02 => Some("Digit1"),
        0x03 => Some("Digit2"),
        0x04 => Some("Digit3"),
        0x05 => Some("Digit4"),
        0x06 => Some("Digit5"),
        0x07 => Some("Digit6"),
        0x08 => Some("Digit7"),
        0x09 => Some("Digit8"),
        0x0A => Some("Digit9"),
        0x0B => Some("Digit0"),
        0x0C => Some("Minus"),
        0x0D => Some("Equal"),
        0x0E => Some("Backspace"),
        0x0F => Some("Tab"),
        0x10 => Some("KeyQ"),
        0x11 => Some("KeyW"),
        0x12 => Some("KeyE"),
        0x13 => Some("KeyR"),
        0x14 => Some("KeyT"),
        0x15 => Some("KeyY"),
        0x16 => Some("KeyU"),
        0x17 => Some("KeyI"),
        0x18 => Some("KeyO"),
        0x19 => Some("KeyP"),
        0x1A => Some("BracketLeft"),
        0x1B => Some("BracketRight"),
        0x1C => Some("Enter"),
        0x1D => Some("ControlLeft"),
        0x1E => Some("KeyA"),
        0x1F => Some("KeyS"),
        0x20 => Some("KeyD"),
        0x21 => Some("KeyF"),
        0x22 => Some("KeyG"),
        0x23 => Some("KeyH"),
        0x24 => Some("KeyJ"),
        0x25 => Some("KeyK"),
        0x26 => Some("KeyL"),
        0x27 => Some("Semicolon"),
        0x28 => Some("Quote"),
        0x29 => Some("Backquote"),
        0x2A => Some("ShiftLeft"),
        0x2B => Some("Backslash"),
        0x2C => Some("KeyZ"),
        0x2D => Some("KeyX"),
        0x2E => Some("KeyC"),
        0x2F => Some("KeyV"),
        0x30 => Some("KeyB"),
        0x31 => Some("KeyN"),
        0x32 => Some("KeyM"),
        0x33 => Some("Comma"),
        0x34 => Some("Period"),
        0x35 => Some("Slash"),
        0x36 => Some("ShiftRight"),
        0x37 => Some("NumpadMultiply"),
        0x38 => Some("AltLeft"),
        0x39 => Some("Space"),
        0x3A => Some("CapsLock"),
        0x3B => Some("F1"),
        0x3C => Some("F2"),
        0x3D => Some("F3"),
        0x3E => Some("F4"),
        0x3F => Some("F5"),
        0x40 => Some("F6"),
        0x41 => Some("F7"),
        0x42 => Some("F8"),
        0x43 => Some("F9"),
        0x44 => Some("F10"),
        0x45 => Some("NumLock"),
        0x46 => Some("ScrollLock"),
        0x47 => Some("Numpad7"),
        0x48 => Some("Numpad8"),
        0x49 => Some("Numpad9"),
        0x4A => Some("NumpadSubtract"),
        0x4B => Some("Numpad4"),
        0x4C => Some("Numpad5"),
        0x4D => Some("Numpad6"),
        0x4E => Some("NumpadAdd"),
        0x4F => Some("Numpad1"),
        0x50 => Some("Numpad2"),
        0x51 => Some("Numpad3"),
        0x52 => Some("Numpad0"),
        0x53 => Some("NumpadDecimal"),
        0x57 => Some("F11"),
        0x58 => Some("F12"),
        _ => None,
    }
}

// =========================================================================
// 6. GENERIC HID REPORT DESCRIPTOR PARSER (HidP_*)
// =========================================================================

fn process_hid_packet(
    st: &mut InputLabState,
    h_device: HANDLE,
    report: &mut [u8],
    usages_buf: &mut Vec<u16>,
    qpc_us: u64,
) {
    let key = h_device as usize;
    if !st.hid_devices.contains_key(&key) {
        let Some(cached) = build_cached_hid_device(h_device, &st.devices) else {
            return;
        };
        st.hid_devices.insert(key, cached);
    }
    let Some(dev) = st.hid_devices.get_mut(&key) else {
        return;
    };

    dev.last_event_qpc_us = qpc_us;
    dev.report_count = dev.report_count.saturating_add(1);
    dev.polling.record(qpc_us);
    dev.last_report_hex = report
        .iter()
        .take(MAX_REPORT_HEX_BYTES)
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ");

    let preparsed = dev.preparsed.as_ptr() as PHIDP_PREPARSED_DATA;

    // Parse active buttons across all Button caps (e.g. UsagePage 0x09 Button)
    let mut pressed = Vec::new();
    for bc in &dev.button_caps {
        let max_len = (bc.usage_max.saturating_sub(bc.usage_min) as usize + 1).max(16);
        if usages_buf.len() < max_len {
            usages_buf.resize(max_len, 0);
        }
        let mut usage_len = max_len as u32;
        let status = unsafe {
            HidP_GetUsages(
                HidP_Input,
                bc.usage_page,
                bc.link_collection,
                usages_buf.as_mut_ptr(),
                &mut usage_len,
                preparsed,
                report.as_mut_ptr(),
                report.len() as u32,
            )
        };
        if status == HIDP_STATUS_SUCCESS {
            for &u in &usages_buf[..usage_len as usize] {
                if u > 0 {
                    pressed.push(u);
                    dev.tested_buttons.insert(u);
                }
            }
        }
    }
    pressed.sort_unstable();
    pressed.dedup();
    dev.pressed_buttons = pressed;

    // Parse analog axes and POV hat switch
    let mut axes = Vec::new();
    let mut hat = None;
    for vc in &dev.value_caps {
        if vc.is_hat {
            let mut raw = 0u32;
            let status = unsafe {
                HidP_GetUsageValue(
                    HidP_Input,
                    vc.usage_page,
                    vc.link_collection,
                    vc.usage,
                    &mut raw,
                    preparsed,
                    report.as_ptr(),
                    report.len() as u32,
                )
            };
            if status == HIDP_STATUS_SUCCESS {
                hat = Some(decode_hat_switch(
                    raw as i32,
                    vc.logical_min,
                    vc.logical_max,
                ));
            }
            continue;
        }

        if axes.len() >= MAX_HID_AXES {
            continue;
        }

        let (raw_val, ok) = if vc.is_signed {
            let mut val = 0i32;
            let st_s = unsafe {
                HidP_GetScaledUsageValue(
                    HidP_Input,
                    vc.usage_page,
                    vc.link_collection,
                    vc.usage,
                    &mut val,
                    preparsed,
                    report.as_ptr(),
                    report.len() as u32,
                )
            };
            if st_s == HIDP_STATUS_SUCCESS {
                (val, true)
            } else {
                let mut uval = 0u32;
                let st_u = unsafe {
                    HidP_GetUsageValue(
                        HidP_Input,
                        vc.usage_page,
                        vc.link_collection,
                        vc.usage,
                        &mut uval,
                        preparsed,
                        report.as_ptr(),
                        report.len() as u32,
                    )
                };
                (uval as i32, st_u == HIDP_STATUS_SUCCESS)
            }
        } else {
            let mut uval = 0u32;
            let st_u = unsafe {
                HidP_GetUsageValue(
                    HidP_Input,
                    vc.usage_page,
                    vc.link_collection,
                    vc.usage,
                    &mut uval,
                    preparsed,
                    report.as_ptr(),
                    report.len() as u32,
                )
            };
            (uval as i32, st_u == HIDP_STATUS_SUCCESS)
        };

        if ok {
            let max_eff = if vc.logical_max > vc.logical_min {
                vc.logical_max
            } else {
                255
            };
            let norm = normalize_hid_axis(raw_val, vc.logical_min, max_eff);
            axes.push(HidAxisValue {
                name: vc.name.clone(),
                usage: vc.usage,
                raw: raw_val,
                min: vc.logical_min,
                max: max_eff,
                normalized: round2(norm),
            });
        }
    }
    dev.axes = axes;
    dev.hat = hat;
    dev.normalized_gamepad = decode_normalized_gamepad(
        &dev.vid,
        &dev.pid,
        &dev.name,
        report,
        &dev.pressed_buttons,
        &dev.axes,
        dev.hat.as_ref(),
    );
}

fn norm_u8_axis(b: u8) -> f64 {
    ((f64::from(b) - 127.5) / 127.5).clamp(-1.0, 1.0)
}

fn norm_u8_trig(b: u8) -> f64 {
    (f64::from(b) / 255.0).clamp(0.0, 1.0)
}

fn dpad_nibble_bits(nibble: u8) -> u32 {
    match nibble & 0x0F {
        0 => 1 << 12,
        1 => (1 << 12) | (1 << 15),
        2 => 1 << 15,
        3 => (1 << 13) | (1 << 15),
        4 => 1 << 13,
        5 => (1 << 13) | (1 << 14),
        6 => 1 << 14,
        7 => (1 << 12) | (1 << 14),
        _ => 0,
    }
}

fn decode_normalized_gamepad(
    vid_hex: &str,
    pid_hex: &str,
    name: &str,
    report: &[u8],
    pressed_buttons: &[u16],
    axes: &[HidAxisValue],
    hat: Option<&HidHatValue>,
) -> Option<NormalizedHidGamepad> {
    let vid = u16::from_str_radix(
        vid_hex.trim_start_matches("0x").trim_start_matches("0X"),
        16,
    )
    .unwrap_or(0);
    let pid = u16::from_str_radix(
        pid_hex.trim_start_matches("0x").trim_start_matches("0X"),
        16,
    )
    .unwrap_or(0);
    let low_name = name.to_ascii_lowercase();
    if vid == 0x045E || low_name.contains("xbox") || low_name.contains("xinput") {
        return None;
    }
    let (model, _family, shell_style, has_touchpad) =
        crate::gamepad::identify_controller(vid, pid, name);

    // 1. Sony DualShock 4 (USB & Bluetooth basic 0x01 / Bluetooth extended 0x11)
    if vid == 0x054C && matches!(pid, 0x05C4 | 0x09CC | 0x0BA0) {
        let off = if report.first() == Some(&0x01) && report.len() >= 10 {
            Some(1usize)
        } else if report.first() == Some(&0x11) && report.len() >= 12 {
            Some(3usize)
        } else {
            None
        };
        if let Some(o) = off {
            let b0 = report[o + 4];
            let b1 = report[o + 5];
            let b2 = report[o + 6];
            let mut mask = dpad_nibble_bits(b0);
            if (b0 & 0x10) != 0 {
                mask |= 1 << 2;
            } // Square
            if (b0 & 0x20) != 0 {
                mask |= 1 << 0;
            } // Cross
            if (b0 & 0x40) != 0 {
                mask |= 1 << 1;
            } // Circle
            if (b0 & 0x80) != 0 {
                mask |= 1 << 3;
            } // Triangle
            if (b1 & 0x01) != 0 {
                mask |= 1 << 4;
            } // L1
            if (b1 & 0x02) != 0 {
                mask |= 1 << 5;
            } // R1
            if (b1 & 0x04) != 0 {
                mask |= 1 << 6;
            } // L2
            if (b1 & 0x08) != 0 {
                mask |= 1 << 7;
            } // R2
            if (b1 & 0x10) != 0 {
                mask |= 1 << 8;
            } // Share
            if (b1 & 0x20) != 0 {
                mask |= 1 << 9;
            } // Options
            if (b1 & 0x40) != 0 {
                mask |= 1 << 10;
            } // L3
            if (b1 & 0x80) != 0 {
                mask |= 1 << 11;
            } // R3
            if (b2 & 0x01) != 0 {
                mask |= 1 << 16;
            } // PS
            if (b2 & 0x02) != 0 {
                mask |= 1 << 17;
            } // Touchpad Click
            let (battery_percent, battery_charging) = if report.len() > o + 29 {
                let st = report[o + 29];
                let charging = (st & 0x10) != 0;
                let raw = st & 0x0F;
                let pct = if charging {
                    (raw.min(10) * 10).min(100)
                } else {
                    ((raw + 1).min(10) * 10).min(100)
                };
                record_hid_battery(vid, pid, pct, charging);
                (Some(pct), charging)
            } else {
                latest_hid_battery(vid, pid)
                    .map(|(p, c)| (Some(p), c))
                    .unwrap_or((None, false))
            };
            return Some(NormalizedHidGamepad {
                lx: norm_u8_axis(report[o]),
                ly: norm_u8_axis(report[o + 1]),
                rx: norm_u8_axis(report[o + 2]),
                ry: norm_u8_axis(report[o + 3]),
                lt: norm_u8_trig(report[o + 7]),
                rt: norm_u8_trig(report[o + 8]),
                buttons_mask: mask,
                shell_style: shell_style.into(),
                model,
                has_touchpad,
                battery_percent,
                battery_charging,
            });
        }
    }

    // 2. Sony DualSense / DualSense Edge (USB 0x01 >=11, BT basic 0x01 <=12, BT extended 0x31)
    if vid == 0x054C && matches!(pid, 0x0CE6 | 0x0DF2) {
        if report.first() == Some(&0x01) && report.len() <= 12 && report.len() >= 10 {
            let b0 = report[5];
            let b1 = report[6];
            let b2 = report[7];
            let mut mask = dpad_nibble_bits(b0);
            if (b0 & 0x10) != 0 {
                mask |= 1 << 2;
            }
            if (b0 & 0x20) != 0 {
                mask |= 1 << 0;
            }
            if (b0 & 0x40) != 0 {
                mask |= 1 << 1;
            }
            if (b0 & 0x80) != 0 {
                mask |= 1 << 3;
            }
            if (b1 & 0x01) != 0 {
                mask |= 1 << 4;
            }
            if (b1 & 0x02) != 0 {
                mask |= 1 << 5;
            }
            if (b1 & 0x04) != 0 {
                mask |= 1 << 6;
            }
            if (b1 & 0x08) != 0 {
                mask |= 1 << 7;
            }
            if (b1 & 0x10) != 0 {
                mask |= 1 << 8;
            }
            if (b1 & 0x20) != 0 {
                mask |= 1 << 9;
            }
            if (b1 & 0x40) != 0 {
                mask |= 1 << 10;
            }
            if (b1 & 0x80) != 0 {
                mask |= 1 << 11;
            }
            if (b2 & 0x01) != 0 {
                mask |= 1 << 16;
            }
            if (b2 & 0x02) != 0 {
                mask |= 1 << 17;
            }
            let (battery_percent, battery_charging) = latest_hid_battery(vid, pid)
                .map(|(p, c)| (Some(p), c))
                .unwrap_or((None, false));
            return Some(NormalizedHidGamepad {
                lx: norm_u8_axis(report[1]),
                ly: norm_u8_axis(report[2]),
                rx: norm_u8_axis(report[3]),
                ry: norm_u8_axis(report[4]),
                lt: norm_u8_trig(report[8]),
                rt: norm_u8_trig(report[9]),
                buttons_mask: mask,
                shell_style: shell_style.into(),
                model,
                has_touchpad,
                battery_percent,
                battery_charging,
            });
        }
        let off = if report.first() == Some(&0x01) && report.len() >= 11 {
            Some(1usize)
        } else if report.first() == Some(&0x31) && report.len() >= 12 {
            Some(2usize)
        } else {
            None
        };
        if let Some(o) = off {
            let b0 = report[o + 7];
            let b1 = report[o + 8];
            let b2 = report[o + 9];
            let mut mask = dpad_nibble_bits(b0);
            if (b0 & 0x10) != 0 {
                mask |= 1 << 2;
            }
            if (b0 & 0x20) != 0 {
                mask |= 1 << 0;
            }
            if (b0 & 0x40) != 0 {
                mask |= 1 << 1;
            }
            if (b0 & 0x80) != 0 {
                mask |= 1 << 3;
            }
            if (b1 & 0x01) != 0 {
                mask |= 1 << 4;
            }
            if (b1 & 0x02) != 0 {
                mask |= 1 << 5;
            }
            if (b1 & 0x04) != 0 {
                mask |= 1 << 6;
            }
            if (b1 & 0x08) != 0 {
                mask |= 1 << 7;
            }
            if (b1 & 0x10) != 0 {
                mask |= 1 << 8;
            }
            if (b1 & 0x20) != 0 {
                mask |= 1 << 9;
            }
            if (b1 & 0x40) != 0 {
                mask |= 1 << 10;
            }
            if (b1 & 0x80) != 0 {
                mask |= 1 << 11;
            }
            if (b2 & 0x01) != 0 {
                mask |= 1 << 16;
            } // PS
            if (b2 & 0x02) != 0 {
                mask |= 1 << 17;
            } // Touchpad
            if (b2 & 0x04) != 0 {
                mask |= 1 << 18;
            } // Mic Mute
            let (battery_percent, battery_charging) = if report.len() > o + 52 {
                let st = report[o + 52];
                let state = (st >> 4) & 0x0F;
                let raw = st & 0x0F;
                let charging = matches!(state, 1 | 2);
                let pct = if state == 2 {
                    100
                } else {
                    (raw.min(10) * 10 + 5).min(100)
                };
                record_hid_battery(vid, pid, pct, charging);
                (Some(pct), charging)
            } else {
                latest_hid_battery(vid, pid)
                    .map(|(p, c)| (Some(p), c))
                    .unwrap_or((None, false))
            };
            return Some(NormalizedHidGamepad {
                lx: norm_u8_axis(report[o]),
                ly: norm_u8_axis(report[o + 1]),
                rx: norm_u8_axis(report[o + 2]),
                ry: norm_u8_axis(report[o + 3]),
                lt: norm_u8_trig(report[o + 4]),
                rt: norm_u8_trig(report[o + 5]),
                buttons_mask: mask,
                shell_style: shell_style.into(),
                model,
                has_touchpad,
                battery_percent,
                battery_charging,
            });
        }
    }

    // 3. Generic HID Gamepad fallback (PS3/PS2/PS1, Switch, DirectInput)
    let axis_val = |names: &[&str]| -> f64 {
        axes.iter()
            .find(|a| names.iter().any(|n| a.name.eq_ignore_ascii_case(n)))
            .map_or(0.0, |a| a.normalized)
    };
    let lx = axis_val(&["X"]);
    let ly = axis_val(&["Y"]);
    let has_rz = axes.iter().any(|a| a.name.eq_ignore_ascii_case("Rz"));
    let (rx, ry, lt, rt) = if has_rz {
        let rx = axis_val(&["Z"]);
        let ry = axis_val(&["Rz"]);
        let lt = axes
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case("Rx") || a.name.eq_ignore_ascii_case("Slider"))
            .map_or(0.0, |a| ((a.normalized + 1.0) * 0.5).clamp(0.0, 1.0));
        let rt = axes
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case("Ry") || a.name.eq_ignore_ascii_case("Dial"))
            .map_or(0.0, |a| ((a.normalized + 1.0) * 0.5).clamp(0.0, 1.0));
        (rx, ry, lt, rt)
    } else {
        let rx = axis_val(&["Rx", "Z"]);
        let ry = axis_val(&["Ry"]);
        let lt = axes
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case("Slider"))
            .map_or(0.0, |a| ((a.normalized + 1.0) * 0.5).clamp(0.0, 1.0));
        let rt = axes
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case("Dial"))
            .map_or(0.0, |a| ((a.normalized + 1.0) * 0.5).clamp(0.0, 1.0));
        (rx, ry, lt, rt)
    };

    let mut mask: u32 = 0;
    if let Some(h) = hat {
        match h.direction.as_str() {
            "N" => mask |= 1 << 12,
            "NE" => mask |= (1 << 12) | (1 << 15),
            "E" => mask |= 1 << 15,
            "SE" => mask |= (1 << 13) | (1 << 15),
            "S" => mask |= 1 << 13,
            "SW" => mask |= (1 << 13) | (1 << 14),
            "W" => mask |= 1 << 14,
            "NW" => mask |= (1 << 12) | (1 << 14),
            _ => {}
        }
    }
    for &u in pressed_buttons {
        let idx = u.saturating_sub(1);
        if idx < 24 {
            mask |= 1u32 << idx;
        }
    }
    Some(NormalizedHidGamepad {
        lx,
        ly,
        rx,
        ry,
        lt,
        rt,
        buttons_mask: mask,
        shell_style: shell_style.into(),
        model,
        has_touchpad,
        battery_percent: None,
        battery_charging: false,
    })
}

fn build_cached_hid_device(
    h_device: HANDLE,
    summaries: &[RawInputDeviceSummary],
) -> Option<CachedHidDevice> {
    let mut size: u32 = 0;
    let r =
        unsafe { GetRawInputDeviceInfoW(h_device, RIDI_PREPARSEDDATA, ptr::null_mut(), &mut size) };
    if r == u32::MAX || size == 0 || size > 1_048_576 {
        return None;
    }
    let mut preparsed = vec![0u8; size as usize];
    let copied = unsafe {
        GetRawInputDeviceInfoW(
            h_device,
            RIDI_PREPARSEDDATA,
            preparsed.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if copied == u32::MAX {
        return None;
    }
    let p_ptr = preparsed.as_ptr() as PHIDP_PREPARSED_DATA;

    let mut caps: HIDP_CAPS = unsafe { mem::zeroed() };
    if unsafe { HidP_GetCaps(p_ptr, &mut caps) } != HIDP_STATUS_SUCCESS {
        return None;
    }

    let mut button_caps = Vec::new();
    let mut max_btn = 0u16;
    if caps.NumberInputButtonCaps > 0 {
        let mut raw_bc = vec![HIDP_BUTTON_CAPS::default(); caps.NumberInputButtonCaps as usize];
        let mut bc_len = caps.NumberInputButtonCaps;
        if unsafe { HidP_GetButtonCaps(HidP_Input, raw_bc.as_mut_ptr(), &mut bc_len, p_ptr) }
            == HIDP_STATUS_SUCCESS
        {
            for bc in raw_bc.into_iter().take(bc_len as usize) {
                let (umin, umax) = if bc.IsRange {
                    unsafe { (bc.Anonymous.Range.UsageMin, bc.Anonymous.Range.UsageMax) }
                } else {
                    let u = unsafe { bc.Anonymous.NotRange.Usage };
                    (u, u)
                };
                if umax > max_btn {
                    max_btn = umax;
                }
                button_caps.push(CachedHidButtonCap {
                    usage_page: bc.UsagePage,
                    link_collection: bc.LinkCollection,
                    usage_min: umin,
                    usage_max: umax,
                });
            }
        }
    }

    let mut value_caps = Vec::new();
    let mut seen_usages = HashSet::new();
    if caps.NumberInputValueCaps > 0 {
        let mut raw_vc = vec![HIDP_VALUE_CAPS::default(); caps.NumberInputValueCaps as usize];
        let mut vc_len = caps.NumberInputValueCaps;
        if unsafe { HidP_GetValueCaps(HidP_Input, raw_vc.as_mut_ptr(), &mut vc_len, p_ptr) }
            == HIDP_STATUS_SUCCESS
        {
            for vc in raw_vc.into_iter().take(vc_len as usize) {
                let (umin, umax) = if vc.IsRange {
                    unsafe { (vc.Anonymous.Range.UsageMin, vc.Anonymous.Range.UsageMax) }
                } else {
                    let u = unsafe { vc.Anonymous.NotRange.Usage };
                    (u, u)
                };
                for usage in umin..=umax {
                    if !seen_usages.insert((vc.UsagePage, vc.LinkCollection, usage)) {
                        continue;
                    }
                    let is_hat = vc.UsagePage == 0x01 && usage == 0x39;
                    let lmin = vc.LogicalMin;
                    let mut lmax = vc.LogicalMax;
                    if lmax <= lmin {
                        // Unsigned wrap (e.g. 16-bit 0..65535 where LogicalMax appears -1)
                        lmax = if vc.BitSize > 0 && vc.BitSize <= 16 {
                            ((1i32 << vc.BitSize) - 1).max(255)
                        } else {
                            65535
                        };
                    }
                    value_caps.push(CachedHidValueCap {
                        usage_page: vc.UsagePage,
                        usage,
                        link_collection: vc.LinkCollection,
                        logical_min: lmin,
                        logical_max: lmax,
                        is_signed: lmin < 0,
                        is_hat,
                        name: hid_axis_name(vc.UsagePage, usage),
                    });
                }
            }
        }
    }

    let handle_id = format!("0x{:X}", h_device as usize);
    let summary = summaries.iter().find(|d| d.handle_id == handle_id);
    Some(CachedHidDevice {
        handle_id,
        name: summary
            .map(|s| s.name.clone())
            .unwrap_or_else(|| "HID Controller".to_string()),
        vid: summary.map(|s| s.vid.clone()).unwrap_or_default(),
        pid: summary.map(|s| s.pid.clone()).unwrap_or_default(),
        usage_name: summary
            .map(|s| s.usage_name.clone())
            .unwrap_or_else(|| "HID".to_string()),
        preparsed,
        button_caps,
        value_caps,
        button_count: max_btn as usize,
        pressed_buttons: Vec::new(),
        tested_buttons: HashSet::new(),
        axes: Vec::new(),
        hat: None,
        normalized_gamepad: None,
        polling: PollingTracker::default(),
        last_report_hex: String::new(),
        report_count: 0,
        last_event_qpc_us: 0,
    })
}

pub fn normalize_hid_axis(raw: i32, min: i32, max: i32) -> f64 {
    if max <= min {
        return 0.0;
    }
    let span = (max - min) as f64;
    let clamped = (raw as f64).clamp(min as f64, max as f64);
    let unit = (clamped - min as f64) / span; // 0.0..=1.0
    (unit * 2.0 - 1.0).clamp(-1.0, 1.0)
}

pub fn decode_hat_switch(raw: i32, min: i32, max: i32) -> HidHatValue {
    let steps = (max - min + 1).max(4);
    if raw < min || raw > max {
        return HidHatValue {
            raw,
            angle_deg: None,
            direction: "Center".to_string(),
        };
    }
    let idx = raw - min;
    let deg = if steps == 4 {
        (idx as f64) * 90.0
    } else {
        (idx as f64) * 45.0
    };
    let dir = match ((deg / 45.0).round() as i32).rem_euclid(8) {
        0 => "N",
        1 => "NE",
        2 => "E",
        3 => "SE",
        4 => "S",
        5 => "SW",
        6 => "W",
        7 => "NW",
        _ => "Center",
    };
    HidHatValue {
        raw,
        angle_deg: Some(deg),
        direction: dir.to_string(),
    }
}

fn hid_axis_name(usage_page: u16, usage: u16) -> String {
    if usage_page == 0x01 {
        return match usage {
            0x30 => "X".into(),
            0x31 => "Y".into(),
            0x32 => "Z".into(),
            0x33 => "Rx".into(),
            0x34 => "Ry".into(),
            0x35 => "Rz".into(),
            0x36 => "Slider".into(),
            0x37 => "Dial".into(),
            0x38 => "Wheel".into(),
            other => format!("Axis 0x{other:02X}"),
        };
    }
    if usage_page == 0x02 {
        return match usage {
            0xB0 => "Rudder".into(),
            0xB1 => "Throttle".into(),
            0xBB => "Throttle".into(),
            0xC4 => "Accelerator".into(),
            0xC5 => "Brake".into(),
            0xC6 => "Clutch".into(),
            0xC8 => "Steering".into(),
            other => format!("Sim 0x{other:02X}"),
        };
    }
    format!("UP{usage_page:02X}:0x{usage:02X}")
}

// =========================================================================
// 7. DEVICE ENUMERATION
// =========================================================================

fn enumerate_raw_devices() -> Vec<RawInputDeviceSummary> {
    let mut count: u32 = 0;
    let item_size = mem::size_of::<RAWINPUTDEVICELIST>() as u32;
    if unsafe { GetRawInputDeviceList(ptr::null_mut(), &mut count, item_size) } == u32::MAX
        || count == 0
    {
        return Vec::new();
    }
    let mut list = vec![RAWINPUTDEVICELIST::default(); count as usize];
    let got = unsafe { GetRawInputDeviceList(list.as_mut_ptr(), &mut count, item_size) };
    if got == u32::MAX {
        return Vec::new();
    }

    let mut out = Vec::new();
    for entry in list.into_iter().take(got as usize) {
        let mut info = RID_DEVICE_INFO {
            cbSize: mem::size_of::<RID_DEVICE_INFO>() as u32,
            ..Default::default()
        };
        let mut info_size = info.cbSize;
        if unsafe {
            GetRawInputDeviceInfoW(
                entry.hDevice,
                RIDI_DEVICEINFO,
                (&mut info as *mut RID_DEVICE_INFO).cast(),
                &mut info_size,
            )
        } == u32::MAX
        {
            continue;
        }

        let path = read_raw_device_name(entry.hDevice);
        let (vid, pid) = extract_vid_pid(&path);
        let (kind, usage_page, usage, usage_name) = match entry.dwType {
            RIM_TYPEMOUSE => ("mouse".to_string(), 0x01, 0x02, "Mouse".to_string()),
            RIM_TYPEKEYBOARD => ("keyboard".to_string(), 0x01, 0x06, "Keyboard".to_string()),
            _ => {
                let h = unsafe { info.Anonymous.hid };
                let uname = match (h.usUsagePage, h.usUsage) {
                    (0x01, 0x04) => "Joystick",
                    (0x01, 0x05) => "Gamepad",
                    (0x01, 0x08) => "Multi-Axis Controller",
                    _ => "HID Input",
                };
                let (hvid, hpid) = if h.dwVendorId != 0 || h.dwProductId != 0 {
                    (
                        format!("{:04X}", h.dwVendorId),
                        format!("{:04X}", h.dwProductId),
                    )
                } else {
                    (vid.clone(), pid.clone())
                };
                let friendly = query_hid_product_string(&path).unwrap_or_else(|| {
                    if !hvid.is_empty() {
                        format!("{uname} ({hvid}:{hpid})")
                    } else {
                        uname.to_string()
                    }
                });
                out.push(RawInputDeviceSummary {
                    handle_id: format!("0x{:X}", entry.hDevice as usize),
                    kind: "hid".to_string(),
                    name: friendly,
                    vid: hvid,
                    pid: hpid,
                    usage_page: h.usUsagePage,
                    usage: h.usUsage,
                    usage_name: uname.to_string(),
                });
                continue;
            }
        };

        let friendly = query_hid_product_string(&path).unwrap_or_else(|| {
            if !vid.is_empty() {
                format!("{usage_name} ({vid}:{pid})")
            } else {
                format!("System {usage_name}")
            }
        });
        out.push(RawInputDeviceSummary {
            handle_id: format!("0x{:X}", entry.hDevice as usize),
            kind,
            name: friendly,
            vid,
            pid,
            usage_page,
            usage,
            usage_name,
        });
    }
    out.sort_by(|a, b| a.kind.cmp(&b.kind).then_with(|| a.name.cmp(&b.name)));
    out
}

fn read_raw_device_name(h_device: HANDLE) -> String {
    let mut chars: u32 = 0;
    if unsafe { GetRawInputDeviceInfoW(h_device, RIDI_DEVICENAME, ptr::null_mut(), &mut chars) }
        == u32::MAX
        || chars == 0
        || chars > 2048
    {
        return String::new();
    }
    let mut buf = vec![0u16; chars as usize];
    let copied = unsafe {
        GetRawInputDeviceInfoW(
            h_device,
            RIDI_DEVICENAME,
            buf.as_mut_ptr().cast(),
            &mut chars,
        )
    };
    if copied == u32::MAX {
        return String::new();
    }
    let nul = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    OsString::from_wide(&buf[..nul])
        .to_string_lossy()
        .into_owned()
}

fn extract_vid_pid(path: &str) -> (String, String) {
    let upper = path.to_ascii_uppercase();
    let grab = |tag: &str| -> String {
        upper
            .find(tag)
            .and_then(|i| upper.get(i + tag.len()..i + tag.len() + 4))
            .filter(|s| s.chars().all(|c| c.is_ascii_hexdigit()))
            .unwrap_or_default()
            .to_string()
    };
    (grab("VID_"), grab("PID_"))
}

fn query_hid_product_string(path: &str) -> Option<String> {
    if !path.starts_with(r"\\?\") && !path.starts_with(r"\??\") {
        return None;
    }
    let wide: Vec<u16> = OsString::from(path)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            ptr::null(),
            OPEN_EXISTING,
            0,
            ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE || handle.is_null() {
        return None;
    }
    let mut buf = [0u16; 128];
    let ok = unsafe { HidD_GetProductString(handle, buf.as_mut_ptr().cast(), 254) };
    unsafe { CloseHandle(handle) };
    if !ok {
        return None;
    }
    let nul = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let name = OsString::from_wide(&buf[..nul])
        .to_string_lossy()
        .trim()
        .to_string();
    (!name.is_empty()).then_some(name)
}

// =========================================================================
// 8. UNIT TESTS
// =========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ansi_scancode_mapping_distinguishes_sides_and_numpad() {
        assert_eq!(decode_ansi_key(0x2A, 0, 0x10), Some("ShiftLeft"));
        assert_eq!(decode_ansi_key(0x36, 0, 0x10), Some("ShiftRight"));
        assert_eq!(decode_ansi_key(0x1D, 0, 0x11), Some("ControlLeft"));
        assert_eq!(decode_ansi_key(0x1D, RI_KEY_E0, 0x11), Some("ControlRight"));
        assert_eq!(decode_ansi_key(0x38, 0, 0x12), Some("AltLeft"));
        assert_eq!(decode_ansi_key(0x38, RI_KEY_E0, 0x12), Some("AltRight"));
        assert_eq!(decode_ansi_key(0x5B, RI_KEY_E0, 0x5B), Some("MetaLeft"));
        assert_eq!(decode_ansi_key(0x5C, RI_KEY_E0, 0x5C), Some("MetaRight"));
        assert_eq!(decode_ansi_key(0x1C, 0, 0x0D), Some("Enter"));
        assert_eq!(decode_ansi_key(0x1C, RI_KEY_E0, 0x0D), Some("NumpadEnter"));
        assert_eq!(decode_ansi_key(0x48, 0, 0x68), Some("Numpad8"));
        assert_eq!(decode_ansi_key(0x48, RI_KEY_E0, 0x26), Some("ArrowUp"));
        assert_eq!(decode_ansi_key(0x37, RI_KEY_E0, 0x2C), Some("PrintScreen"));
        assert_eq!(decode_ansi_key(0x1D, RI_KEY_E1, 0x13), Some("Pause"));
    }

    #[test]
    fn polling_stats_computes_hz_p99_and_filters_idle_gaps() {
        let mut tracker = PollingTracker::default();
        // Simulated 1000 Hz mouse (1.0 ms intervals) + one large 400ms idle pause
        let mut t = 1_000_000u64;
        tracker.record(t);
        for _ in 0..25 {
            t += 1_000;
            tracker.record(t);
        }
        // Long idle pause > 250 ms should be excluded from interval stats
        t += 400_000;
        tracker.record(t);
        t += 1_000;
        tracker.record(t);

        let snap = tracker.snapshot(t + 10_000);
        assert_eq!(snap.current_hz, 1000);
        assert_eq!(snap.peak_hz, 1000);
        assert!((snap.avg_ms - 1.0).abs() < 0.05);
        assert!((snap.p99_ms - 1.0).abs() < 0.05);
        assert_eq!(snap.jitter_ms, 0.0);

        // Stale after > 500ms without packets -> current_hz resets to 0, peak_hz kept
        let stale = tracker.snapshot(t + 600_000);
        assert_eq!(stale.current_hz, 0);
        assert_eq!(stale.peak_hz, 1000);
    }

    #[test]
    fn chatter_detector_flags_rapid_bounce_and_ignores_normal_presses() {
        let mut tracker = ChatterTracker::default();
        let (_, ch1) = tracker.record_press("lmb", "LMB", 100_000, MOUSE_CHATTER_MS);
        assert!(!ch1);
        // Normal human click 180ms later -> not chatter
        let (dt2, ch2) = tracker.record_press("lmb", "LMB", 280_000, MOUSE_CHATTER_MS);
        assert!(!ch2);
        assert_eq!(dt2, Some(180.0));
        // Double-click fault 14ms later -> flagged!
        let (dt3, ch3) = tracker.record_press("lmb", "LMB", 294_000, MOUSE_CHATTER_MS);
        assert!(ch3);
        assert_eq!(dt3, Some(14.0));

        let list = tracker.snapshot();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].count, 1);
        assert_eq!(list[0].shortest_ms, 14.0);
    }

    #[test]
    fn hid_axis_normalization_and_hat_decoding() {
        assert_eq!(normalize_hid_axis(0, 0, 65535), -1.0);
        assert!((normalize_hid_axis(32768, 0, 65535) - 0.0).abs() < 0.01);
        assert_eq!(normalize_hid_axis(65535, 0, 65535), 1.0);
        assert_eq!(normalize_hid_axis(-512, -512, 512), -1.0);
        assert_eq!(normalize_hid_axis(0, -512, 512), 0.0);

        let hat_n = decode_hat_switch(0, 0, 7);
        assert_eq!(hat_n.direction, "N");
        assert_eq!(hat_n.angle_deg, Some(0.0));
        let hat_se = decode_hat_switch(3, 0, 7);
        assert_eq!(hat_se.direction, "SE");
        assert_eq!(hat_se.angle_deg, Some(135.0));
        let hat_center = decode_hat_switch(15, 0, 7);
        assert_eq!(hat_center.direction, "Center");
        assert_eq!(hat_center.angle_deg, None);
    }

    #[test]
    fn keyboard_raw_input_flags_apply_nohotkeys_only_when_locked() {
        assert_eq!(
            keyboard_raw_input_flags(true, true),
            RIDEV_INPUTSINK | RIDEV_DEVNOTIFY | RIDEV_NOHOTKEYS
        );
        assert_eq!(
            keyboard_raw_input_flags(true, false),
            RIDEV_INPUTSINK | RIDEV_DEVNOTIFY
        );
        assert_eq!(keyboard_raw_input_flags(false, true), RIDEV_REMOVE);
    }
}
