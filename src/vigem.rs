//! Pure-Rust ViGEmBus Virtual Xbox 360 Controller Correction Bridge
//!
//! Talks directly to Nefarius's signed `ViGEmBus` kernel driver via Win32
//! `SetupAPI` + `DeviceIoControl` (zero external crates, optional runtime detection).
//!
//! When active, reads raw XInput packets from a physical controller slot, applies:
//!   - Resting center-offset recentering `(cx, cy)`
//!   - Scaled radial inner deadzone & optional anti-deadzone
//!   - Analog trigger min/max travel rescaling (fixes weak triggers like 58% max -> 100%)
//!   - Per-button switch chatter debounce filtering (< N ms bounce suppression)
//!
//! Streams corrected reports to a virtual Xbox 360 controller at 250 Hz.

use serde::{Deserialize, Serialize};
use std::{
    ffi::c_void,
    ptr,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Devices::DeviceAndDriverInstallation::{
        DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA,
        SP_DEVICE_INTERFACE_DETAIL_DATA_W, SetupDiDestroyDeviceInfoList,
        SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
    },
    Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE},
    Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    },
};
use windows_sys::core::GUID;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn DeviceIoControl(
        device: HANDLE,
        io_control_code: u32,
        in_buffer: *const c_void,
        in_buffer_size: u32,
        out_buffer: *mut c_void,
        out_buffer_size: u32,
        bytes_returned: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
}

// Official MIT ViGEmBus GUID & IOCTL definitions (nefarius/ViGEmClient BusShared.h)
// {96E42B22-F5E9-42F8-B043-ED0F932F014F}
const GUID_DEVINTERFACE_BUSENUM_VIGEM: GUID = GUID {
    data1: 0x96E4_2B22,
    data2: 0xF5E9,
    data3: 0x42F8,
    data4: [0xB0, 0x43, 0xED, 0x0F, 0x93, 0x2F, 0x01, 0x4F],
};

const VIGEM_COMMON_VERSION: u32 = 0x0001;
const VIGEM_TARGET_XBOX360: u32 = 0;

// FILE_DEVICE_BUS_EXTENDER (0x2A), METHOD_BUFFERED (0), FILE_WRITE_DATA (2) / RW (3)
const IOCTL_VIGEM_PLUGIN_TARGET: u32 = 0x002A_A004;
const IOCTL_VIGEM_UNPLUG_TARGET: u32 = 0x002A_A008;
const IOCTL_VIGEM_CHECK_VERSION: u32 = 0x002A_A00C;
const IOCTL_VIGEM_WAIT_DEVICE_READY: u32 = 0x002A_A010;
const IOCTL_XUSB_SUBMIT_REPORT: u32 = 0x002A_A808;
const IOCTL_XUSB_GET_USER_INDEX: u32 = 0x002A_E81C;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct VigemCheckVersion {
    size: u32,
    version: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct VigemPluginTarget {
    size: u32,
    serial_no: u32,
    target_type: u32,
    vendor_id: u16,
    product_id: u16,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct VigemUnplugTarget {
    size: u32,
    serial_no: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct VigemWaitDeviceReady {
    size: u32,
    serial_no: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct XusbReport {
    pub w_buttons: u16,
    pub b_left_trigger: u8,
    pub b_right_trigger: u8,
    pub s_thumb_lx: i16,
    pub s_thumb_ly: i16,
    pub s_thumb_rx: i16,
    pub s_thumb_ry: i16,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct XusbSubmitReport {
    size: u32,
    serial_no: u32,
    report: XusbReport,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct XusbGetUserIndex {
    size: u32,
    serial_no: u32,
    user_index: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CorrectionProfile {
    #[serde(default)]
    pub source_slot: u32,
    #[serde(default = "default_dz")]
    pub left_deadzone_pct: u8,
    #[serde(default = "default_dz")]
    pub right_deadzone_pct: u8,
    #[serde(default)]
    pub left_center_x: f32,
    #[serde(default)]
    pub left_center_y: f32,
    #[serde(default)]
    pub right_center_x: f32,
    #[serde(default)]
    pub right_center_y: f32,
    #[serde(default)]
    pub lt_min_pct: u8,
    #[serde(default = "default_max")]
    pub lt_max_pct: u8,
    #[serde(default)]
    pub rt_min_pct: u8,
    #[serde(default = "default_max")]
    pub rt_max_pct: u8,
    #[serde(default = "default_debounce")]
    pub debounce_ms: u8,
    #[serde(default)]
    pub anti_deadzone_pct: u8,
    #[serde(default)]
    pub button_map: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub swap_sticks: bool,
    #[serde(default)]
    pub swap_triggers: bool,
    #[serde(default)]
    pub invert_left_y: bool,
    #[serde(default)]
    pub invert_right_y: bool,
}

fn default_dz() -> u8 {
    6
}
fn default_max() -> u8 {
    100
}
fn default_debounce() -> u8 {
    30
}

impl Default for CorrectionProfile {
    fn default() -> Self {
        Self {
            source_slot: 0,
            left_deadzone_pct: 6,
            right_deadzone_pct: 6,
            left_center_x: 0.0,
            left_center_y: 0.0,
            right_center_x: 0.0,
            right_center_y: 0.0,
            lt_min_pct: 0,
            lt_max_pct: 100,
            rt_min_pct: 0,
            rt_max_pct: 100,
            debounce_ms: 30,
            anti_deadzone_pct: 0,
            button_map: std::collections::BTreeMap::new(),
            swap_sticks: false,
            swap_triggers: false,
            invert_left_y: false,
            invert_right_y: false,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VigemBridgeStatus {
    pub vigem_installed: bool,
    pub active: bool,
    pub source_slot: u32,
    pub virtual_slot: Option<u32>,
    pub packets_sent: u64,
    pub profile: CorrectionProfile,
    pub message: String,
}

#[derive(Default)]
pub struct ButtonDebouncer {
    stable_mask: u16,
    last_change_ms: [u64; 16],
}

impl ButtonDebouncer {
    pub fn filter(&mut self, raw_mask: u16, debounce_ms: u8, now_ms: u64) -> u16 {
        if debounce_ms == 0 {
            self.stable_mask = raw_mask;
            return raw_mask;
        }
        let win = u64::from(debounce_ms);
        for bit in 0..16u16 {
            let mask = 1u16 << bit;
            let raw_on = (raw_mask & mask) != 0;
            let cur_on = (self.stable_mask & mask) != 0;
            if raw_on != cur_on && now_ms.saturating_sub(self.last_change_ms[bit as usize]) >= win {
                if raw_on {
                    self.stable_mask |= mask;
                } else {
                    self.stable_mask &= !mask;
                }
                self.last_change_ms[bit as usize] = now_ms;
            }
        }
        self.stable_mask
    }
}

fn norm_i16(val: i16) -> f32 {
    if val < 0 {
        (f32::from(val) / 32768.0).clamp(-1.0, 1.0)
    } else {
        (f32::from(val) / 32767.0).clamp(-1.0, 1.0)
    }
}

fn to_i16(val: f32) -> i16 {
    let clamped = val.clamp(-1.0, 1.0);
    if clamped < 0.0 {
        (clamped * 32768.0).round().clamp(-32768.0, 0.0) as i16
    } else {
        (clamped * 32767.0).round().clamp(0.0, 32767.0) as i16
    }
}

/// Applies center bias removal, scaled circular deadzone, and optional anti-deadzone.
pub fn correct_stick(
    raw_x: i16,
    raw_y: i16,
    center_x: f32,
    center_y: f32,
    deadzone_pct: u8,
    anti_dz_pct: u8,
) -> (i16, i16) {
    let cx = center_x.clamp(-0.5, 0.5);
    let cy = center_y.clamp(-0.5, 0.5);
    let dx = (norm_i16(raw_x) - cx).clamp(-1.0, 1.0);
    let dy = (norm_i16(raw_y) - cy).clamp(-1.0, 1.0);
    let mag = (dx * dx + dy * dy).sqrt();
    let dz = (f32::from(deadzone_pct.min(45)) / 100.0).clamp(0.0, 0.45);
    if mag <= dz || mag < 1e-6 {
        return (0, 0);
    }
    let norm_mag = ((mag - dz) / (1.0 - dz)).clamp(0.0, 1.0);
    let adz = (f32::from(anti_dz_pct.min(30)) / 100.0).clamp(0.0, 0.30);
    let out_mag = (adz + norm_mag * (1.0 - adz)).clamp(0.0, 1.0);
    let nx = (dx / mag) * out_mag;
    let ny = (dy / mag) * out_mag;
    (to_i16(nx), to_i16(ny))
}

/// Rescales raw analog trigger (0..255) from `[min_pct%, max_pct%]` into full `[0..255]`.
/// Fixes weak triggers (e.g., 58% max travel -> set `max_pct = 55` -> outputs full 100% / 255).
pub fn correct_trigger(raw: u8, min_pct: u8, max_pct: u8) -> u8 {
    let lo = f32::from(min_pct.min(90)) / 100.0;
    let hi = (f32::from(max_pct.clamp(10, 100)) / 100.0).max(lo + 0.05);
    let v = f32::from(raw) / 255.0;
    let scaled = ((v - lo) / (hi - lo)).clamp(0.0, 1.0);
    (scaled * 255.0).round() as u8
}

fn button_bit(name: &str) -> Option<u16> {
    match name {
        "DUp" => Some(0x0001),
        "DDown" => Some(0x0002),
        "DLeft" => Some(0x0004),
        "DRight" => Some(0x0008),
        "Start" => Some(0x0010),
        "Back" => Some(0x0020),
        "LS" => Some(0x0040),
        "RS" => Some(0x0080),
        "LB" => Some(0x0100),
        "RB" => Some(0x0200),
        "A" => Some(0x1000),
        "B" => Some(0x2000),
        "X" => Some(0x4000),
        "Y" => Some(0x8000),
        _ => None,
    }
}

/// Remaps physical XInput button bits to target virtual XInput buttons.
pub fn remap_buttons(mask: u16, map: &std::collections::BTreeMap<String, String>) -> u16 {
    if map.is_empty() {
        return mask;
    }
    const BUTTONS: [(&str, u16); 14] = [
        ("DUp", 0x0001),
        ("DDown", 0x0002),
        ("DLeft", 0x0004),
        ("DRight", 0x0008),
        ("Start", 0x0010),
        ("Back", 0x0020),
        ("LS", 0x0040),
        ("RS", 0x0080),
        ("LB", 0x0100),
        ("RB", 0x0200),
        ("A", 0x1000),
        ("B", 0x2000),
        ("X", 0x4000),
        ("Y", 0x8000),
    ];
    let mut out = 0u16;
    for (name, src_bit) in BUTTONS {
        if (mask & src_bit) == 0 {
            continue;
        }
        match map.get(name).map(String::as_str) {
            Some("None") => {}
            Some(target) => {
                if let Some(dst_bit) = button_bit(target) {
                    out |= dst_bit;
                } else {
                    out |= src_bit;
                }
            }
            None => out |= src_bit,
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
pub fn apply_correction_report(
    buttons: u16,
    lt: u8,
    rt: u8,
    lx: i16,
    ly: i16,
    rx: i16,
    ry: i16,
    profile: &CorrectionProfile,
    debouncer: &mut ButtonDebouncer,
    now_ms: u64,
) -> XusbReport {
    let debounced = debouncer.filter(buttons, profile.debounce_ms, now_ms);
    let w_buttons = remap_buttons(debounced, &profile.button_map);
    let mut b_left_trigger = correct_trigger(lt, profile.lt_min_pct, profile.lt_max_pct);
    let mut b_right_trigger = correct_trigger(rt, profile.rt_min_pct, profile.rt_max_pct);
    if profile.swap_triggers {
        std::mem::swap(&mut b_left_trigger, &mut b_right_trigger);
    }
    let (mut s_thumb_lx, mut s_thumb_ly) = correct_stick(
        lx,
        ly,
        profile.left_center_x,
        profile.left_center_y,
        profile.left_deadzone_pct,
        profile.anti_deadzone_pct,
    );
    let (mut s_thumb_rx, mut s_thumb_ry) = correct_stick(
        rx,
        ry,
        profile.right_center_x,
        profile.right_center_y,
        profile.right_deadzone_pct,
        profile.anti_deadzone_pct,
    );
    if profile.invert_left_y {
        s_thumb_ly = s_thumb_ly.saturating_neg();
    }
    if profile.invert_right_y {
        s_thumb_ry = s_thumb_ry.saturating_neg();
    }
    if profile.swap_sticks {
        std::mem::swap(&mut s_thumb_lx, &mut s_thumb_rx);
        std::mem::swap(&mut s_thumb_ly, &mut s_thumb_ry);
    }
    XusbReport {
        w_buttons,
        b_left_trigger,
        b_right_trigger,
        s_thumb_lx,
        s_thumb_ly,
        s_thumb_rx,
        s_thumb_ry,
    }
}

fn find_vigem_device_path() -> Option<Vec<u16>> {
    unsafe {
        let dev_info = SetupDiGetClassDevsW(
            &GUID_DEVINTERFACE_BUSENUM_VIGEM,
            ptr::null(),
            ptr::null_mut(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        );
        if dev_info == -1 || dev_info == 0 {
            return None;
        }
        let mut iface: SP_DEVICE_INTERFACE_DATA = std::mem::zeroed();
        iface.cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
        let ok = SetupDiEnumDeviceInterfaces(
            dev_info,
            ptr::null(),
            &GUID_DEVINTERFACE_BUSENUM_VIGEM,
            0,
            &mut iface,
        );
        if ok == 0 {
            SetupDiDestroyDeviceInfoList(dev_info);
            return None;
        }
        let mut req_len = 0u32;
        SetupDiGetDeviceInterfaceDetailW(
            dev_info,
            &iface,
            ptr::null_mut(),
            0,
            &mut req_len,
            ptr::null_mut(),
        );
        if req_len == 0 || req_len > 4096 {
            SetupDiDestroyDeviceInfoList(dev_info);
            return None;
        }
        let mut buf = vec![0u8; req_len as usize];
        let detail = buf.as_mut_ptr().cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
        (*detail).cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
        let res = SetupDiGetDeviceInterfaceDetailW(
            dev_info,
            &iface,
            detail,
            req_len,
            ptr::null_mut(),
            ptr::null_mut(),
        );
        let path = if res != 0 {
            let ptr_w = &raw const (*detail).DevicePath as *const u16;
            let mut len = 0usize;
            while len < 512 && *ptr_w.add(len) != 0 {
                len += 1;
            }
            let mut v = std::slice::from_raw_parts(ptr_w, len).to_vec();
            v.push(0);
            Some(v)
        } else {
            None
        };
        SetupDiDestroyDeviceInfoList(dev_info);
        path
    }
}

pub fn is_vigem_installed() -> bool {
    find_vigem_device_path().is_some()
}

struct VigemHandle(HANDLE);
unsafe impl Send for VigemHandle {}

impl VigemHandle {
    fn open() -> Result<Self, String> {
        let path = find_vigem_device_path().ok_or_else(|| {
            "ViGEmBus driver is not installed. Click 'Install ViGEmBus' to enable system-wide XInput drift & trigger correction."
                .to_owned()
        })?;
        let handle = unsafe {
            CreateFileW(
                path.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                ptr::null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            return Err("Could not open ViGEmBus device handle.".into());
        }
        let h = Self(handle);
        let ver = VigemCheckVersion {
            size: std::mem::size_of::<VigemCheckVersion>() as u32,
            version: VIGEM_COMMON_VERSION,
        };
        h.ioctl_in(IOCTL_VIGEM_CHECK_VERSION, &ver).map_err(|_| {
            "ViGEmBus driver version check failed (update ViGEmBus to v1.17+).".to_owned()
        })?;
        Ok(h)
    }

    fn ioctl_in<T>(&self, code: u32, input: &T) -> Result<(), String> {
        let mut returned = 0u32;
        let ok = unsafe {
            DeviceIoControl(
                self.0,
                code,
                (input as *const T).cast::<c_void>(),
                std::mem::size_of::<T>() as u32,
                ptr::null_mut(),
                0,
                &mut returned,
                ptr::null_mut(),
            )
        };
        if ok != 0 {
            Ok(())
        } else {
            Err(format!("ViGEmBus IOCTL 0x{code:08X} failed."))
        }
    }

    fn ioctl_inout<T>(&self, code: u32, payload: &mut T) -> Result<(), String> {
        let mut returned = 0u32;
        let ok = unsafe {
            DeviceIoControl(
                self.0,
                code,
                (payload as *const T).cast::<c_void>(),
                std::mem::size_of::<T>() as u32,
                (payload as *mut T).cast::<c_void>(),
                std::mem::size_of::<T>() as u32,
                &mut returned,
                ptr::null_mut(),
            )
        };
        if ok != 0 {
            Ok(())
        } else {
            Err(format!("ViGEmBus IOCTL 0x{code:08X} failed."))
        }
    }

    fn plugin_x360(&self, serial_no: u32) -> Result<(), String> {
        let req = VigemPluginTarget {
            size: std::mem::size_of::<VigemPluginTarget>() as u32,
            serial_no,
            target_type: VIGEM_TARGET_XBOX360,
            vendor_id: 0,
            product_id: 0,
        };
        self.ioctl_in(IOCTL_VIGEM_PLUGIN_TARGET, &req)?;
        let wait = VigemWaitDeviceReady {
            size: std::mem::size_of::<VigemWaitDeviceReady>() as u32,
            serial_no,
        };
        let _ = self.ioctl_in(IOCTL_VIGEM_WAIT_DEVICE_READY, &wait);
        // Submit one neutral report to wake xusb22.sys slot assignment immediately.
        let _ = self.submit_x360(serial_no, XusbReport::default());
        Ok(())
    }

    fn get_x360_user_index(&self, serial_no: u32) -> Option<u32> {
        let mut idx = XusbGetUserIndex {
            size: std::mem::size_of::<XusbGetUserIndex>() as u32,
            serial_no,
            user_index: 0,
        };
        self.ioctl_inout(IOCTL_XUSB_GET_USER_INDEX, &mut idx)
            .ok()
            .map(|_| idx.user_index)
    }

    fn submit_x360(&self, serial_no: u32, report: XusbReport) -> Result<(), String> {
        let req = XusbSubmitReport {
            size: std::mem::size_of::<XusbSubmitReport>() as u32,
            serial_no,
            report,
        };
        self.ioctl_in(IOCTL_XUSB_SUBMIT_REPORT, &req)
    }

    fn unplug(&self, serial_no: u32) {
        let req = VigemUnplugTarget {
            size: std::mem::size_of::<VigemUnplugTarget>() as u32,
            serial_no,
        };
        let _ = self.ioctl_in(IOCTL_VIGEM_UNPLUG_TARGET, &req);
    }
}

impl Drop for VigemHandle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

struct BridgeRuntime {
    stop: Arc<AtomicBool>,
    profile: Arc<Mutex<CorrectionProfile>>,
    packets: Arc<AtomicU64>,
    virtual_slot: Option<u32>,
    worker: Option<JoinHandle<()>>,
}

struct BridgeManager {
    runtime: Option<BridgeRuntime>,
    last_profile: CorrectionProfile,
    last_message: String,
}

static BRIDGE: OnceLock<Mutex<BridgeManager>> = OnceLock::new();

fn manager() -> &'static Mutex<BridgeManager> {
    BRIDGE.get_or_init(|| {
        Mutex::new(BridgeManager {
            runtime: None,
            last_profile: CorrectionProfile::default(),
            last_message: "Idle — start bridge to output a drift-free, full-travel virtual Xbox 360 controller.".into(),
        })
    })
}

pub fn bridge_status() -> VigemBridgeStatus {
    let installed = is_vigem_installed();
    let mgr = manager().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(ref rt) = mgr.runtime {
        let prof = rt.profile.lock().unwrap_or_else(|e| e.into_inner()).clone();
        VigemBridgeStatus {
            vigem_installed: installed,
            active: true,
            source_slot: prof.source_slot,
            virtual_slot: rt.virtual_slot,
            packets_sent: rt.packets.load(Ordering::Relaxed),
            profile: prof,
            message: mgr.last_message.clone(),
        }
    } else {
        VigemBridgeStatus {
            vigem_installed: installed,
            active: false,
            source_slot: mgr.last_profile.source_slot,
            virtual_slot: None,
            packets_sent: 0,
            profile: mgr.last_profile.clone(),
            message: if installed {
                mgr.last_message.clone()
            } else {
                "Optional ViGEmBus driver not detected (only needed for system-wide XInput correction outside Steam).".into()
            },
        }
    }
}

pub fn update_bridge_profile(profile: CorrectionProfile) -> VigemBridgeStatus {
    {
        let mut mgr = manager().lock().unwrap_or_else(|e| e.into_inner());
        mgr.last_profile = profile.clone();
        if let Some(ref rt) = mgr.runtime
            && let Ok(mut guard) = rt.profile.lock()
        {
            *guard = profile;
        }
    }
    bridge_status()
}

pub fn is_running() -> bool {
    manager()
        .lock()
        .map(|mgr| mgr.runtime.is_some())
        .unwrap_or(false)
}

/// Resolves which XInput slot belongs to the newly plugged-in virtual Xbox 360 target.
/// Prefers a slot that newly appeared in XInput after plug-in so stale `0` values returned
/// by `IOCTL_XUSB_GET_USER_INDEX` during `xusb22.sys` startup never cause false collisions.
fn resolve_virtual_slot(
    before: [bool; 4],
    after: [bool; 4],
    reported: Option<u32>,
    source_slot: u32,
) -> Option<u32> {
    for slot in 0..4 {
        if !before[slot] && after[slot] {
            return Some(slot as u32);
        }
    }
    if let Some(s) = reported
        && s < 4
        && s != source_slot
        && !before[s as usize]
    {
        return Some(s);
    }
    None
}

pub fn start_bridge(profile: CorrectionProfile) -> Result<VigemBridgeStatus, String> {
    if let Some(ac) = crate::game_profiles::detect_active_anticheat_now() {
        stop_bridge();
        return Err(format!(
            "Anti-Cheat Safe Mode ({ac} active): ViGEmBus virtual controller bridge is blocked while an anti-cheat is running."
        ));
    }
    stop_bridge();
    let before_slots = [
        crate::gamepad::read_raw_xinput_slot(0).is_some(),
        crate::gamepad::read_raw_xinput_slot(1).is_some(),
        crate::gamepad::read_raw_xinput_slot(2).is_some(),
        crate::gamepad::read_raw_xinput_slot(3).is_some(),
    ];
    if profile.source_slot >= 4 || !before_slots[profile.source_slot as usize] {
        return Err(format!(
            "No physical controller detected on XInput Slot {}. Connect or wake the controller first.",
            profile.source_slot + 1
        ));
    }
    if before_slots.iter().all(|&occupied| occupied) {
        return Err(
            "All 4 XInput slots are already occupied. Disconnect one controller before starting the Virtual Bridge."
                .into(),
        );
    }

    let bus = VigemHandle::open()?;
    let serial_no = 1u32;
    bus.plugin_x360(serial_no)?;

    let mut virtual_slot: Option<u32> = None;
    for _ in 0..80 {
        let after_slots = [
            crate::gamepad::read_raw_xinput_slot(0).is_some(),
            crate::gamepad::read_raw_xinput_slot(1).is_some(),
            crate::gamepad::read_raw_xinput_slot(2).is_some(),
            crate::gamepad::read_raw_xinput_slot(3).is_some(),
        ];
        let reported = bus.get_x360_user_index(serial_no);
        if let Some(slot) =
            resolve_virtual_slot(before_slots, after_slots, reported, profile.source_slot)
        {
            virtual_slot = Some(slot);
            break;
        }
        thread::sleep(Duration::from_millis(25));
    }
    if virtual_slot.is_none() {
        bus.unplug(serial_no);
        return Err(
            "ViGEmBus created a virtual Xbox 360 target, but Windows XInput did not expose a new slot within 2s. Check Device Manager for Xbox 360 Peripherals or restart the ViGEmBus service."
                .into(),
        );
    }

    let stop = Arc::new(AtomicBool::new(false));
    let prof_arc = Arc::new(Mutex::new(profile.clone()));
    let packets = Arc::new(AtomicU64::new(0));

    let stop_c = stop.clone();
    let prof_c = prof_arc.clone();
    let pkts_c = packets.clone();

    let worker = thread::spawn(move || {
        let mut debouncer = ButtonDebouncer::default();
        let started = Instant::now();
        let mut last_report: Option<XusbReport> = None;
        while !stop_c.load(Ordering::Acquire) {
            let p = prof_c.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if let Some(raw) = crate::gamepad::read_raw_xinput_slot(p.source_slot) {
                let now_ms = started.elapsed().as_millis() as u64;
                let report = apply_correction_report(
                    raw.buttons,
                    raw.left_trigger,
                    raw.right_trigger,
                    raw.thumb_lx,
                    raw.thumb_ly,
                    raw.thumb_rx,
                    raw.thumb_ry,
                    &p,
                    &mut debouncer,
                    now_ms,
                );
                if last_report != Some(report) {
                    if bus.submit_x360(serial_no, report).is_ok() {
                        pkts_c.fetch_add(1, Ordering::Relaxed);
                    }
                    last_report = Some(report);
                }
            }
            thread::sleep(Duration::from_millis(4)); // 250 Hz low-latency polling
        }
        bus.unplug(serial_no);
    });

    {
        let mut mgr = manager().lock().unwrap_or_else(|e| e.into_inner());
        mgr.last_profile = profile.clone();
        mgr.last_message = format!(
            "Active — correcting Slot {} -> Virtual Xbox 360 (Slot {}) at 250 Hz.",
            profile.source_slot + 1,
            virtual_slot.map(|s| s + 1).unwrap_or(2)
        );
        mgr.runtime = Some(BridgeRuntime {
            stop,
            profile: prof_arc,
            packets,
            virtual_slot,
            worker: Some(worker),
        });
    }
    Ok(bridge_status())
}

/// Fast shutdown hook for app exit or module disable; zero-cost if bridge is idle.
pub fn stop_if_running() {
    let Some(mgr_lock) = BRIDGE.get() else {
        return;
    };
    let rt = {
        let mut mgr = mgr_lock.lock().unwrap_or_else(|e| e.into_inner());
        mgr.runtime.take()
    };
    if let Some(mut rt) = rt {
        rt.stop.store(true, Ordering::Release);
        if let Some(handle) = rt.worker.take() {
            let _ = handle.join();
        }
    }
}

pub fn stop_bridge() -> VigemBridgeStatus {
    let rt = {
        let mut mgr = manager().lock().unwrap_or_else(|e| e.into_inner());
        mgr.last_message = "Virtual controller bridge stopped and unplugged cleanly.".into();
        mgr.runtime.take()
    };
    if let Some(mut rt) = rt {
        rt.stop.store(true, Ordering::Release);
        if let Some(handle) = rt.worker.take() {
            let _ = handle.join();
        }
    }
    bridge_status()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rescales_weak_58_percent_trigger_to_full_100_percent() {
        // 58% of 255 is ~148; with max_pct=55 it must reach full 255!
        assert_eq!(correct_trigger(148, 0, 55), 255);
        assert_eq!(correct_trigger(0, 5, 55), 0);
        // Halfway between 0% and 55% (~70) should map close to 50% (127)
        let mid = correct_trigger(70, 0, 55);
        assert!((120..=135).contains(&mid), "mid was {mid}");
    }

    #[test]
    fn recenter_and_deadzone_eliminates_stick_drift() {
        // Resting drift at (+0.12, -0.08) -> compensated with center bias + 8% deadzone => exact (0, 0)
        let raw_x = (0.12 * 32767.0) as i16;
        let raw_y = (-0.08 * 32768.0) as i16;
        assert_eq!(correct_stick(raw_x, raw_y, 0.12, -0.08, 8, 0), (0, 0));
        // Full right deflection still outputs full +32767
        let (fx, fy) = correct_stick(32767, 0, 0.0, 0.0, 10, 0);
        assert_eq!(fx, 32767);
        assert_eq!(fy, 0);
    }

    #[test]
    fn debouncer_suppresses_switch_chatter_spikes() {
        let mut db = ButtonDebouncer::default();
        assert_eq!(db.filter(0x1000, 35, 100), 0x1000); // Press accepted at t=100
        assert_eq!(db.filter(0x0000, 35, 112), 0x1000); // 12ms release bounce ignored
        assert_eq!(db.filter(0x0000, 35, 140), 0x0000); // 40ms release accepted
    }

    #[test]
    fn remaps_buttons_swaps_sticks_and_triggers_and_inverts_axes() {
        let mut profile = CorrectionProfile::default();
        profile.button_map.insert("A".into(), "B".into());
        profile.button_map.insert("X".into(), "None".into());
        profile.swap_triggers = true;
        profile.swap_sticks = true;
        profile.invert_left_y = true;

        let mut db = ButtonDebouncer::default();
        let report = apply_correction_report(
            0x1000 | 0x4000, // A + X pressed
            255,
            0,
            10000,
            20000,
            -15000,
            -5000,
            &profile,
            &mut db,
            100,
        );
        // A -> B (0x2000), X -> None
        assert_eq!(report.w_buttons, 0x2000);
        // Triggers swapped
        assert_eq!(report.b_left_trigger, 0);
        assert_eq!(report.b_right_trigger, 255);
        // Left stick inverted Y then swapped with Right stick
        assert!(report.s_thumb_rx > 0);
        assert!(report.s_thumb_ry < 0);
        assert!(report.s_thumb_lx < 0);
        assert!(report.s_thumb_ly < 0);
    }

    #[test]
    fn resolves_virtual_slot_ignoring_stale_zero_index() {
        // Physical on slot 0; driver reports stale Some(0), XInput shows slot 1 appeared -> Some(1)
        assert_eq!(
            resolve_virtual_slot(
                [true, false, false, false],
                [true, true, false, false],
                Some(0),
                0
            ),
            Some(1)
        );
        // Physical on slot 0; driver reports Some(1) before XInput polls -> Some(1)
        assert_eq!(
            resolve_virtual_slot(
                [true, false, false, false],
                [true, false, false, false],
                Some(1),
                0
            ),
            Some(1)
        );
        // Physical on slot 1; slot 0 free and newly populated -> Some(0)
        assert_eq!(
            resolve_virtual_slot(
                [false, true, false, false],
                [true, true, false, false],
                Some(1),
                1
            ),
            Some(0)
        );
        // No new slot appeared and driver returned stale Some(0) -> None
        assert_eq!(
            resolve_virtual_slot(
                [true, false, false, false],
                [true, false, false, false],
                Some(0),
                0
            ),
            None
        );
    }
}
