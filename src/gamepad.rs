//! Native Rust Gamepad Diagnostics (XInput + HID) & Gaming/Wireless Device Manager
//!
//! Zero external crates:
//! - Dynamically loads `xinput1_4.dll` / `xinput1_3.dll` / `xinput9_1_0.dll` for live 4-slot
//!   controller telemetry, wireless battery state, and dual-motor rumble testing.
//! - Enumerates all wired & wireless controllers, gaming peripherals, wireless earbuds/headsets,
//!   and paired phones via Win32 SetupAPI/HID, WMI PnP, Bluetooth battery levels, and Audio endpoints.

use crate::{battery, dashboard_actions, devices, system_controls};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap, ffi::c_void, os::windows::process::CommandExt, process::Command, ptr,
    sync::OnceLock, thread, time::Duration,
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE},
    Storage::FileSystem::{CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING},
    System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

// =========================================================================
// 1. NATIVE XINPUT DYNAMIC LOADER (xinput1_4 -> xinput1_3 -> xinput9_1_0)
// =========================================================================

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct XInputGamepad {
    buttons: u16,
    left_trigger: u8,
    right_trigger: u8,
    thumb_lx: i16,
    thumb_ly: i16,
    thumb_rx: i16,
    thumb_ry: i16,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct XInputState {
    packet_number: u32,
    gamepad: XInputGamepad,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct XInputVibration {
    left_motor_speed: u16,
    right_motor_speed: u16,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct XInputBatteryInfo {
    battery_type: u8,
    battery_level: u8,
}

type FnXInputGetState = unsafe extern "system" fn(u32, *mut XInputState) -> u32;
type FnXInputSetState = unsafe extern "system" fn(u32, *mut XInputVibration) -> u32;
type FnXInputGetBattery = unsafe extern "system" fn(u32, u8, *mut XInputBatteryInfo) -> u32;

struct XInputApi {
    get_state: FnXInputGetState,
    set_state: FnXInputSetState,
    get_battery: Option<FnXInputGetBattery>,
    dll_name: &'static str,
}

unsafe impl Send for XInputApi {}
unsafe impl Sync for XInputApi {}

static XINPUT_API: OnceLock<Option<XInputApi>> = OnceLock::new();

fn xinput_api() -> Option<&'static XInputApi> {
    XINPUT_API
        .get_or_init(|| {
            for dll in ["xinput1_4.dll", "xinput1_3.dll", "xinput9_1_0.dll"] {
                let wide = crate::native::wide(dll);
                let module = unsafe {
                    LoadLibraryExW(wide.as_ptr(), ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32)
                };
                if module.is_null() {
                    continue;
                }
                let p_get = unsafe { GetProcAddress(module, c"XInputGetState".as_ptr().cast()) };
                let p_set = unsafe { GetProcAddress(module, c"XInputSetState".as_ptr().cast()) };
                let p_bat = unsafe {
                    GetProcAddress(module, c"XInputGetBatteryInformation".as_ptr().cast())
                };
                if let (Some(g), Some(s)) = (p_get, p_set) {
                    type RawProc = unsafe extern "system" fn() -> isize;
                    return Some(XInputApi {
                        get_state: unsafe { std::mem::transmute::<RawProc, FnXInputGetState>(g) },
                        set_state: unsafe { std::mem::transmute::<RawProc, FnXInputSetState>(s) },
                        get_battery: p_bat.map(|b| unsafe {
                            std::mem::transmute::<RawProc, FnXInputGetBattery>(b)
                        }),
                        dll_name: dll,
                    });
                }
            }
            None
        })
        .as_ref()
}

// =========================================================================
// 2. PUBLIC SERIALIZABLE MODELS
// =========================================================================

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct XInputSlotState {
    pub slot: u32,
    pub connected: bool,
    pub packet_number: u32,
    pub buttons: u16,
    pub left_trigger: f64,
    pub right_trigger: f64,
    pub lx: f64,
    pub ly: f64,
    pub rx: f64,
    pub ry: f64,
    pub battery_type: String,
    pub battery_level: String,
    pub battery_percent: Option<u8>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HidControllerInfo {
    pub name: String,
    pub vendor: String,
    pub vid: String,
    pub pid: String,
    pub transport: String,
    pub model: String,
    pub family: String,
    pub shell_style: String,
    pub has_touchpad: bool,
    pub battery_percent: Option<u8>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GamepadSnapshot {
    pub xinput_dll: Option<String>,
    pub slots: Vec<XInputSlotState>,
    pub hid_controllers: Vec<HidControllerInfo>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BluetoothAdapterInfo {
    pub instance_id: String,
    pub name: String,
    pub manufacturer: String,
    pub status: String,
    pub enabled: bool,
    pub has_issue: bool,
    pub error_code: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GamingWirelessDevice {
    pub id: String,
    pub name: String,
    pub category: String, // "controller" | "peripheral" | "audio" | "phone" | "bluetooth"
    pub connection: String, // "Bluetooth" | "USB" | "XInput" | "Audio"
    pub status: String,
    pub manufacturer: String,
    pub battery_percent: Option<u8>,
    pub xinput_slot: Option<u32>,
    pub audio_endpoint_id: Option<String>,
    pub is_default_audio: bool,
    pub bluetooth_address: Option<String>,
    pub bluetooth_connected: Option<bool>,
    pub has_issue: bool,
    pub issue_detail: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NearbyBluetoothDevice {
    pub id: String,
    pub name: String,
    pub address_hex: Option<String>,
    pub protocol: String,
    pub can_pair: bool,
    pub is_paired: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GamingDevicesSnapshot {
    pub devices: Vec<GamingWirelessDevice>,
    pub bluetooth_adapters: Vec<BluetoothAdapterInfo>,
    pub total: usize,
    pub controllers_count: usize,
    pub audio_count: usize,
    pub phones_count: usize,
    pub issues_count: usize,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GamepadAction {
    Rumble {
        slot: u32,
        left_pct: u8,
        right_pct: u8,
        #[serde(default = "default_rumble_ms")]
        duration_ms: u64,
    },
    StopAllRumble,
    OpenJoyCpl,
    OpenBluetoothSettings,
    OpenSoundSettings,
    OpenPhoneLink,
    OpenDeviceManager,
    RestartBluetoothService,
    SetDefaultAudio {
        endpoint_id: String,
    },
    AddBluetoothDevice,
    PairBluetoothDevice {
        #[serde(default)]
        device_id: Option<String>,
        #[serde(default)]
        address_hex: Option<String>,
        #[serde(default)]
        name: Option<String>,
    },
    ConnectBluetoothDevice {
        address_hex: String,
        #[serde(default)]
        name: Option<String>,
    },
    DisconnectBluetoothDevice {
        address_hex: String,
        #[serde(default)]
        name: Option<String>,
    },
    RemoveBluetoothDevice {
        address_hex: String,
    },
    SetBluetoothAdapter {
        instance_id: String,
        op: String, // "enable" | "disable" | "restart" | "remove"
    },
    ScanHardwareChanges,
    ResetWindowsCalibration {
        vid_pid: Option<String>,
    },
    WriteWindowsCalibration {
        vid_pid: String,
        lt_max_pct: u8,
        rt_max_pct: u8,
        lx_center: f32,
        ly_center: f32,
        rx_center: f32,
        ry_center: f32,
    },
    DisableGamepadPowerSaving,
    OpenSteamController,
    OpenXboxAccessories,
    OpenVigemInstall,
}

fn default_rumble_ms() -> u64 {
    600
}

// =========================================================================
// 3. XINPUT POLLING & RUMBLE CONTROL
// =========================================================================

fn norm_axis(val: i16) -> f64 {
    if val < 0 {
        (f64::from(val) / 32768.0).clamp(-1.0, 1.0)
    } else {
        (f64::from(val) / 32767.0).clamp(-1.0, 1.0)
    }
}

fn decode_battery(btype: u8, blevel: u8) -> (String, String, Option<u8>) {
    let t = match btype {
        0x00 => "Disconnected",
        0x01 => "Wired",
        0x02 => "Alkaline",
        0x03 => "NiMH / Rechargeable",
        _ => "Wireless",
    };
    if btype == 0x01 {
        return (t.into(), "Wired (100%)".into(), Some(100));
    }
    if btype == 0x00 {
        return (t.into(), "Disconnected".into(), None);
    }
    let (lvl, pct) = match blevel {
        0 => ("Empty", Some(5)),
        1 => ("Low", Some(25)),
        2 => ("Medium", Some(65)),
        3 => ("Full", Some(100)),
        _ => ("Unknown", None),
    };
    (t.into(), lvl.into(), pct)
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RawXInputGamepad {
    pub buttons: u16,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub thumb_lx: i16,
    pub thumb_ly: i16,
    pub thumb_rx: i16,
    pub thumb_ry: i16,
}

pub fn read_raw_xinput_slot(slot: u32) -> Option<RawXInputGamepad> {
    if slot >= 4 {
        return None;
    }
    let api = xinput_api()?;
    let mut st = XInputState::default();
    let rc = unsafe { (api.get_state)(slot, &mut st) };
    (rc == 0).then_some(RawXInputGamepad {
        buttons: st.gamepad.buttons,
        left_trigger: st.gamepad.left_trigger,
        right_trigger: st.gamepad.right_trigger,
        thumb_lx: st.gamepad.thumb_lx,
        thumb_ly: st.gamepad.thumb_ly,
        thumb_rx: st.gamepad.thumb_rx,
        thumb_ry: st.gamepad.thumb_ry,
    })
}

pub fn poll_xinput_slots() -> (Option<String>, Vec<XInputSlotState>) {
    let Some(api) = xinput_api() else {
        return (None, Vec::new());
    };
    let mut slots = Vec::with_capacity(4);
    for slot in 0..4u32 {
        let mut st = XInputState::default();
        let rc = unsafe { (api.get_state)(slot, &mut st) };
        if rc == 0 {
            let (battery_type, battery_level, battery_percent) = if let Some(gb) = api.get_battery {
                let mut bi = XInputBatteryInfo::default();
                if unsafe { gb(slot, 0, &mut bi) } == 0 {
                    decode_battery(bi.battery_type, bi.battery_level)
                } else {
                    ("Wired / Unknown".into(), "Unknown".into(), None)
                }
            } else {
                ("XInput".into(), "Unknown".into(), None)
            };
            slots.push(XInputSlotState {
                slot,
                connected: true,
                packet_number: st.packet_number,
                buttons: st.gamepad.buttons,
                left_trigger: (f64::from(st.gamepad.left_trigger) / 255.0 * 1000.0).round()
                    / 1000.0,
                right_trigger: (f64::from(st.gamepad.right_trigger) / 255.0 * 1000.0).round()
                    / 1000.0,
                lx: (norm_axis(st.gamepad.thumb_lx) * 1000.0).round() / 1000.0,
                ly: (norm_axis(st.gamepad.thumb_ly) * 1000.0).round() / 1000.0,
                rx: (norm_axis(st.gamepad.thumb_rx) * 1000.0).round() / 1000.0,
                ry: (norm_axis(st.gamepad.thumb_ry) * 1000.0).round() / 1000.0,
                battery_type,
                battery_level,
                battery_percent,
            });
        }
    }
    (Some(api.dll_name.to_owned()), slots)
}

pub fn set_rumble(
    slot: u32,
    left_pct: u8,
    right_pct: u8,
    duration_ms: u64,
) -> Result<String, String> {
    if slot >= 4 {
        return Err("XInput slot must be 0..3.".into());
    }
    let api = xinput_api().ok_or("XInput DLL is not available on this Windows system.")?;
    let mut vib = XInputVibration {
        left_motor_speed: ((u32::from(left_pct.min(100)) * 65535) / 100) as u16,
        right_motor_speed: ((u32::from(right_pct.min(100)) * 65535) / 100) as u16,
    };
    let rc = unsafe { (api.set_state)(slot, &mut vib) };
    if rc != 0 {
        return Err(format!(
            "Controller slot {} is not connected (XInput code {rc}).",
            slot + 1
        ));
    }
    let active = left_pct > 0 || right_pct > 0;
    let dur = safe_rumble_duration_ms(duration_ms, active);
    if dur > 0 {
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(dur));
            if let Some(a) = xinput_api() {
                let mut zero = XInputVibration::default();
                unsafe {
                    let _ = (a.set_state)(slot, &mut zero);
                }
            }
        });
    }
    Ok(format!(
        "Slot {} rumble set (Left {}%, Right {}%{}).",
        slot + 1,
        left_pct.min(100),
        right_pct.min(100),
        if dur > 0 {
            format!(", auto-stop in {dur}ms safety limit")
        } else {
            String::new()
        }
    ))
}

/// Never allows non-zero rumble motors to run indefinitely without an auto-stop timer.
fn safe_rumble_duration_ms(duration_ms: u64, active: bool) -> u64 {
    if !active {
        0
    } else if duration_ms == 0 {
        3000
    } else {
        duration_ms.clamp(50, 3000)
    }
}

pub fn stop_all_rumble() -> String {
    if let Some(api) = xinput_api() {
        for slot in 0..4u32 {
            let mut zero = XInputVibration::default();
            unsafe {
                let _ = (api.set_state)(slot, &mut zero);
            }
        }
    }
    "Stopped vibration on all XInput controller slots.".into()
}

// =========================================================================
// 4. HID GAMEPAD / JOYSTICK ENUMERATION (DualSense, DS4, Switch, HOTAS, etc.)
// =========================================================================

pub fn vendor_name_from_vid(vid: u16) -> &'static str {
    match vid {
        0x045E => "Microsoft (Xbox)",
        0x054C => "Sony (PlayStation)",
        0x057E => "Nintendo",
        0x2DC8 => "8BitDo",
        0x046D => "Logitech",
        0x044F => "Thrustmaster",
        0x231D => "VKB Sim",
        0x1532 => "Razer",
        0x1038 => "SteelSeries",
        0x1B1C => "Corsair",
        0x28DE => "Valve",
        0x0E6F => "PDP",
        0x20D6 => "PowerA",
        0x0F0D => "HORI",
        0x3537 => "GameSir",
        _ => "HID Controller",
    }
}

pub fn identify_controller(
    vid: u16,
    pid: u16,
    product_name: &str,
) -> (String, &'static str, &'static str, bool) {
    let low = product_name.to_ascii_lowercase();
    match vid {
        0x054C => match pid {
            0x0CE6 => ("PlayStation 5 DualSense".into(), "playstation", "ps5", true),
            0x0DF2 => (
                "PlayStation 5 DualSense Edge".into(),
                "playstation",
                "ps5",
                true,
            ),
            0x05C4 => (
                "PlayStation 4 DualShock 4 (Gen 1)".into(),
                "playstation",
                "ps4",
                true,
            ),
            0x09CC => (
                "PlayStation 4 DualShock 4 (Gen 2)".into(),
                "playstation",
                "ps4",
                true,
            ),
            0x0BA0 => (
                "PlayStation 4 DualShock 4 (Wireless Adaptor)".into(),
                "playstation",
                "ps4",
                true,
            ),
            0x0268 => (
                "PlayStation 3 DualShock 3 / SIXAXIS".into(),
                "playstation",
                "ps3",
                false,
            ),
            0x0CDA => (
                "PlayStation 1 Classic Controller".into(),
                "playstation",
                "ps1",
                false,
            ),
            _ => {
                if low.contains("dualsense") || low.contains("ps5") {
                    ("PlayStation 5 DualSense".into(), "playstation", "ps5", true)
                } else if low.contains("dualshock 3")
                    || low.contains("ps3")
                    || low.contains("sixaxis")
                {
                    (
                        "PlayStation 3 DualShock 3".into(),
                        "playstation",
                        "ps3",
                        false,
                    )
                } else if low.contains("dualshock 2") || low.contains("ps2") {
                    (
                        "PlayStation 2 DualShock 2".into(),
                        "playstation",
                        "ps2",
                        false,
                    )
                } else if low.contains("ps1") || low.contains("psone") || low.contains("classic") {
                    (
                        "PlayStation 1 Controller".into(),
                        "playstation",
                        "ps1",
                        false,
                    )
                } else {
                    (
                        "PlayStation 4 DualShock 4".into(),
                        "playstation",
                        "ps4",
                        true,
                    )
                }
            }
        },
        0x0810 if matches!(pid, 0x0001 | 0x0003) => (
            "PlayStation 2 DualShock 2 (USB Adapter)".into(),
            "playstation",
            "ps2",
            false,
        ),
        0x0E8F if pid == 0x0003 => (
            "PlayStation 2 DualShock 2 (USB Adapter)".into(),
            "playstation",
            "ps2",
            false,
        ),
        0x045E => {
            let model = match pid {
                0x028E | 0x028F => "Xbox 360 Controller",
                0x0B12 | 0x0B13 => "Xbox Series X|S Controller",
                0x0B00 | 0x0B05 | 0x0E3E => "Xbox Elite Wireless Controller Series 2",
                _ => "Xbox Wireless Controller",
            };
            (model.into(), "xbox", "xbox", false)
        }
        0x057E => {
            let model = match pid {
                0x2009 => "Nintendo Switch Pro Controller",
                0x2006 => "Nintendo Switch Joy-Con (L)",
                0x2007 => "Nintendo Switch Joy-Con (R)",
                _ => "Nintendo Switch Controller",
            };
            (model.into(), "nintendo", "switch", false)
        }
        _ => {
            if low.contains("dualsense") {
                ("PlayStation 5 DualSense".into(), "playstation", "ps5", true)
            } else if low.contains("dualshock 4") || low.contains("ps4") {
                (
                    "PlayStation 4 DualShock 4".into(),
                    "playstation",
                    "ps4",
                    true,
                )
            } else if low.contains("dualshock 3") || low.contains("ps3") {
                (
                    "PlayStation 3 DualShock 3".into(),
                    "playstation",
                    "ps3",
                    false,
                )
            } else if low.contains("dualshock 2") || low.contains("ps2") {
                (
                    "PlayStation 2 DualShock 2".into(),
                    "playstation",
                    "ps2",
                    false,
                )
            } else if low.contains("switch") || low.contains("joy-con") {
                (
                    "Nintendo Switch Controller".into(),
                    "nintendo",
                    "switch",
                    false,
                )
            } else if low.contains("xbox") {
                ("Xbox Controller".into(), "xbox", "xbox", false)
            } else {
                let fallback = if product_name.trim().is_empty() {
                    format!("{} ({:04X}:{:04X})", vendor_name_from_vid(vid), vid, pid)
                } else {
                    product_name.trim().to_owned()
                };
                (fallback, "generic", "xbox", false)
            }
        }
    }
}

pub fn is_known_controller_hid_path(path_low: &str) -> bool {
    const VIDS: [&str; 12] = [
        "045e", "054c", "057e", "2dc8", "044f", "231d", "28de", "0e6f", "20d6", "0f0d", "3537",
        "0810",
    ];
    if path_low.contains("ig_")
        || path_low.contains("00001124")
        || path_low.contains("00001812")
        || path_low.contains("bthenum")
        || path_low.contains("bthle")
    {
        return true;
    }
    VIDS.iter().any(|v| {
        path_low.contains(&format!("vid_{v}"))
            || path_low.contains(&format!("vid&0002{v}"))
            || path_low.contains(&format!("vid&0001{v}"))
    })
}

pub fn hid_transport_from_path(path_low: &str, vid: u16, pid: u16) -> String {
    if path_low.contains("00001124") || path_low.contains("bthenum") {
        "Bluetooth (Classic)".into()
    } else if path_low.contains("00001812") || path_low.contains("bthle") {
        "Bluetooth LE".into()
    } else if path_low.contains("bth") {
        "Bluetooth".into()
    } else if (vid == 0x054C && pid == 0x0BA0) || (vid == 0x045E && pid == 0x02FE) {
        "Wireless USB Dongle".into()
    } else {
        "USB (Wired)".into()
    }
}

fn scan_hid_controllers() -> Vec<HidControllerInfo> {
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
    use windows_sys::Win32::Devices::HumanInterfaceDevice::*;

    let mut found = Vec::new();
    let mut seen = std::collections::HashSet::new();
    unsafe {
        let mut guid = std::mem::zeroed();
        HidD_GetHidGuid(&mut guid);
        let dev_info = SetupDiGetClassDevsW(
            &guid,
            ptr::null(),
            ptr::null_mut(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        );
        if dev_info == -1 || dev_info == 0 {
            return found;
        }
        let mut idx = 0u32;
        loop {
            let mut iface: SP_DEVICE_INTERFACE_DATA = std::mem::zeroed();
            iface.cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
            if SetupDiEnumDeviceInterfaces(dev_info, ptr::null(), &guid, idx, &mut iface) == 0 {
                break;
            }
            idx += 1;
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
                continue;
            }
            let mut buf = vec![0u8; req_len as usize];
            let detail = buf.as_mut_ptr().cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
            (*detail).cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            if SetupDiGetDeviceInterfaceDetailW(
                dev_info,
                &iface,
                detail,
                req_len,
                ptr::null_mut(),
                ptr::null_mut(),
            ) == 0
            {
                continue;
            }
            let path_ptr = &raw const (*detail).DevicePath as *const u16;
            let mut len = 0usize;
            while len < 512 && *path_ptr.add(len) != 0 {
                len += 1;
            }
            let slice_w = std::slice::from_raw_parts(path_ptr, len);
            let path_str = String::from_utf16_lossy(slice_w);
            let path_low = path_str.to_ascii_lowercase();
            // Quick filter: match USB (vid_xxxx), Bluetooth Classic/LE (vid&0002xxxx, 00001124, 00001812), or XInput (ig_)
            if !is_known_controller_hid_path(&path_low) {
                continue;
            }
            let mut path_wide = slice_w.to_vec();
            path_wide.push(0);
            let handle: HANDLE = CreateFileW(
                path_wide.as_ptr(),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                ptr::null(),
                OPEN_EXISTING,
                0,
                ptr::null_mut(),
            );
            if handle == INVALID_HANDLE_VALUE || handle.is_null() {
                continue;
            }
            let mut attrs: HIDD_ATTRIBUTES = std::mem::zeroed();
            attrs.Size = std::mem::size_of::<HIDD_ATTRIBUTES>() as u32;
            let mut is_gamepad = false;
            let mut preparsed: isize = 0;
            if HidD_GetPreparsedData(handle, &mut preparsed) && preparsed != 0 {
                let mut caps: HIDP_CAPS = std::mem::zeroed();
                if HidP_GetCaps(preparsed, &mut caps) == HIDP_STATUS_SUCCESS
                    && caps.UsagePage == 0x01
                    && matches!(caps.Usage, 0x04 | 0x05 | 0x08)
                {
                    is_gamepad = true;
                }
                HidD_FreePreparsedData(preparsed);
            }
            if is_gamepad && HidD_GetAttributes(handle, &mut attrs) {
                let transport = hid_transport_from_path(&path_low, attrs.VendorID, attrs.ProductID);
                if attrs.VendorID == 0x054C
                    && matches!(attrs.ProductID, 0x05C4 | 0x09CC | 0x0BA0)
                    && transport.contains("Bluetooth")
                {
                    let mut feat = [0u8; 37];
                    feat[0] = 0x02;
                    let _ = HidD_GetFeature(
                        handle,
                        feat.as_mut_ptr().cast::<c_void>(),
                        feat.len() as u32,
                    );
                }
                let key = (attrs.VendorID, attrs.ProductID, transport.clone());
                if seen.insert(key) {
                    let mut pbuf = [0u16; 128];
                    let prod = if HidD_GetProductString(
                        handle,
                        pbuf.as_mut_ptr().cast::<c_void>(),
                        (pbuf.len() * 2) as u32,
                    ) {
                        let end = pbuf.iter().position(|&c| c == 0).unwrap_or(pbuf.len());
                        String::from_utf16_lossy(&pbuf[..end]).trim().to_owned()
                    } else {
                        String::new()
                    };
                    let vendor = vendor_name_from_vid(attrs.VendorID);
                    let (model, family, shell_style, has_touchpad) =
                        identify_controller(attrs.VendorID, attrs.ProductID, &prod);
                    let name =
                        if prod.is_empty() || prod.eq_ignore_ascii_case("wireless controller") {
                            model.clone()
                        } else {
                            prod
                        };
                    let hid_bat =
                        crate::input_lab::latest_hid_battery(attrs.VendorID, attrs.ProductID)
                            .map(|(p, _)| p)
                            .or_else(|| {
                                if transport == "Bluetooth"
                                    || transport.starts_with("Bluetooth")
                                    || transport == "Wireless"
                                {
                                    let norm = battery::normalize_bt_name(&name);
                                    let norm_model = battery::normalize_bt_name(&model);
                                    battery::bluetooth_peripherals_cached()
                                        .into_iter()
                                        .find(|p| {
                                            let pn = battery::normalize_bt_name(&p.name);
                                            (!norm.is_empty()
                                                && (pn == norm
                                                    || pn.contains(&norm)
                                                    || norm.contains(&pn)))
                                                || (!norm_model.is_empty()
                                                    && (pn == norm_model
                                                        || pn.contains(&norm_model)))
                                        })
                                        .map(|p| p.battery_percent)
                                } else {
                                    None
                                }
                            });
                    found.push(HidControllerInfo {
                        name,
                        vendor: vendor.into(),
                        vid: format!("0x{:04X}", attrs.VendorID),
                        pid: format!("0x{:04X}", attrs.ProductID),
                        transport,
                        model,
                        family: family.into(),
                        shell_style: shell_style.into(),
                        has_touchpad,
                        battery_percent: hid_bat,
                    });
                }
            }
            CloseHandle(handle);
        }
        SetupDiDestroyDeviceInfoList(dev_info);
    }
    found
}

pub fn gamepad_snapshot(include_hid: bool) -> GamepadSnapshot {
    let (xinput_dll, slots) = poll_xinput_slots();
    let hid_controllers = if include_hid {
        scan_hid_controllers()
    } else {
        Vec::new()
    };
    GamepadSnapshot {
        xinput_dll,
        slots,
        hid_controllers,
    }
}

// =========================================================================
// 5. GAMING & WIRELESS DEVICE MANAGER (Controllers, Earbuds, Phones, Peripherals)
// =========================================================================

pub fn classify_device_category(
    name: &str,
    pnp_class: &str,
    device_id: &str,
) -> Option<&'static str> {
    let n = name.to_ascii_lowercase();
    let c = pnp_class.to_ascii_lowercase();
    let id = device_id.to_ascii_lowercase();

    // Skip noisy generic/system virtual entries
    if n.starts_with("microsoft ") && (n.contains("enumerator") || n.contains("protocol")) {
        return None;
    }
    if n.contains("avrcp transport") || n.contains("device information service") {
        return None;
    }

    // 1. Gamepads / Controllers / Joysticks / Wheels
    if n.contains("xbox")
        || n.contains("controller")
            && !n.contains("host controller")
            && !n.contains("bus controller")
            && !n.contains("memory controller")
            && !n.contains("storage controller")
            && !n.contains("raid controller")
            && !n.contains("ethernet")
            && !n.contains("family controller")
            && !n.contains("usb")
            && !n.contains("sata")
            && !n.contains("nvme")
            && !n.contains("audio controller")
            && !n.contains("smbus")
            && !n.contains("lpc")
            && !n.contains("graphics")
        || n.contains("dualsense")
        || n.contains("dualshock")
        || n.contains("wireless controller")
        || n.contains("gamepad")
        || n.contains("joystick")
        || n.contains("hotas")
        || n.contains("flight stick")
        || n.contains("steering wheel")
        || n.contains("8bitdo")
        || n.contains("switch pro")
        || n.contains("xinput")
        || c == "xboxcomposite"
    {
        return Some("controller");
    }

    // 2. Wireless Earbuds, Headphones & Gaming Headsets
    if n.contains("airpods")
        || n.contains("galaxy buds")
        || n.contains("pixel buds")
        || n.contains("earbud")
        || n.contains("buds")
        || n.contains("headset")
        || n.contains("headphone")
        || n.contains("arctis")
        || n.contains("blackshark")
        || n.contains("cloud ii")
        || n.contains("cloud iii")
        || n.contains("cloud alpha")
        || n.contains("bose")
        || n.contains("beats")
        || n.contains("jabra")
        || n.contains("wh-1000")
        || n.contains("wf-1000")
        || n.contains("sennheiser")
        || n.contains("astro a")
        || (c == "audioendpoint"
            && (n.contains("bluetooth") || n.contains("hands-free") || n.contains("stereo")))
    {
        return Some("audio");
    }

    // 3. Paired Phones & Mobile Devices
    if n.contains("iphone")
        || n.contains("galaxy s")
        || n.contains("galaxy z")
        || n.contains("galaxy note")
        || n.contains("pixel ")
        || n.contains("oneplus")
        || n.contains("android")
        || n.contains("smartphone")
        || c == "wpd"
    {
        return Some("phone");
    }

    // 4. Gaming Peripherals (Mice, Keyboards, Capture, Stream Deck)
    if (c == "mouse" || c == "keyboard" || c == "hidclass")
        && (n.contains("razer")
            || n.contains("logitech")
            || n.contains("corsair")
            || n.contains("steelseries")
            || n.contains("hyperx")
            || n.contains("wooting")
            || n.contains("keychron")
            || n.contains("glorious")
            || n.contains("rog ")
            || n.contains("elgato")
            || n.contains("stream deck")
            || n.contains("gaming"))
    {
        return Some("peripheral");
    }

    // 5. General Paired Bluetooth Devices
    if c == "bluetooth" && (id.starts_with("bthenum\\dev_") || id.starts_with("bthle\\dev_")) {
        return Some("bluetooth");
    }

    None
}

/// Extracts a 12-hex-digit Bluetooth MAC address from Windows PnP IDs such as
/// `BTHENUM\DEV_AABBCCDDEEFF\...` or `BTHLE\DEV_AABBCCDDEEFF\...`.
pub fn extract_bt_address(device_id: &str) -> Option<String> {
    let up = device_id.to_ascii_uppercase();
    for marker in ["DEV_", "BTHENUM\\{", "_"] {
        if let Some(pos) = up.find(marker) {
            let tail = &up[pos + marker.len()..];
            let hex: String = tail.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
            if hex.len() == 12 {
                return Some(hex);
            }
        }
    }
    None
}

fn valid_pnp_instance_id(id: &str) -> bool {
    let t = id.trim();
    if t.is_empty() || t.len() > 220 {
        return false;
    }
    let up = t.to_ascii_uppercase();
    let allowed_prefix = up.starts_with("USB\\")
        || up.starts_with("PCI\\")
        || up.starts_with("ACPI\\")
        || up.starts_with("BTH")
        || up.starts_with("HID\\");
    allowed_prefix
        && t.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '\\' | '&' | '_' | '-' | '.' | '{' | '}')
        })
}

fn is_bluetooth_adapter_pnp(name: &str, pnp_class: &str, device_id: &str) -> bool {
    if !pnp_class.eq_ignore_ascii_case("bluetooth") {
        return false;
    }
    let up_id = device_id.to_ascii_uppercase();
    let low_name = name.to_ascii_lowercase();
    if up_id.starts_with("BTHENUM\\") || up_id.starts_with("BTHLE\\") || up_id.starts_with("BTH\\")
    {
        return false;
    }
    if low_name.contains("enumerator") || low_name.contains("rfcomm") || low_name.contains("avrcp")
    {
        return false;
    }
    up_id.starts_with("USB\\") || up_id.starts_with("PCI\\") || up_id.starts_with("ACPI\\")
}

#[derive(Debug, Clone)]
struct BtDeviceLiveState {
    address_hex: String,
    name: String,
    connected: bool,
}

fn clean_bt_mac(address_hex: &str) -> Result<(String, u64), String> {
    let clean: String = address_hex
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .collect::<String>()
        .to_ascii_uppercase();
    if clean.len() != 12 {
        return Err("Bluetooth MAC address must be 12 hex characters.".into());
    }
    let addr_u64 = u64::from_str_radix(&clean, 16)
        .map_err(|_| "Invalid Bluetooth MAC address format.".to_owned())?;
    Ok((clean, addr_u64))
}

fn enumerate_bluetooth_radios() -> Vec<windows_sys::Win32::Foundation::HANDLE> {
    use windows_sys::Win32::Devices::Bluetooth::{
        BLUETOOTH_FIND_RADIO_PARAMS, BluetoothFindFirstRadio, BluetoothFindNextRadio,
        BluetoothFindRadioClose,
    };
    let params = BLUETOOTH_FIND_RADIO_PARAMS {
        dwSize: std::mem::size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as u32,
    };
    let mut radios = Vec::new();
    let mut radio: windows_sys::Win32::Foundation::HANDLE = ptr::null_mut();
    unsafe {
        let find = BluetoothFindFirstRadio(&params, &mut radio);
        if find.is_null() {
            return radios;
        }
        if !radio.is_null() {
            radios.push(radio);
        }
        loop {
            let mut next_radio: windows_sys::Win32::Foundation::HANDLE = ptr::null_mut();
            if BluetoothFindNextRadio(find, &mut next_radio) == 0 {
                break;
            }
            if !next_radio.is_null() {
                radios.push(next_radio);
            }
        }
        let _ = BluetoothFindRadioClose(find);
    }
    radios
}

fn winrt_prop_bool(
    props: &windows_collections::IMapView<windows::core::HSTRING, windows::core::IInspectable>,
    key: &str,
) -> Option<bool> {
    use windows::Foundation::IPropertyValue;
    use windows::core::{HSTRING, Interface};
    let val = props.Lookup(&HSTRING::from(key)).ok()?;
    let pv: IPropertyValue = val.cast().ok()?;
    pv.GetBoolean().ok()
}

fn winrt_prop_string(
    props: &windows_collections::IMapView<windows::core::HSTRING, windows::core::IInspectable>,
    key: &str,
) -> Option<String> {
    use windows::Foundation::IPropertyValue;
    use windows::core::{HSTRING, Interface};
    let val = props.Lookup(&HSTRING::from(key)).ok()?;
    let pv: IPropertyValue = val.cast().ok()?;
    pv.GetString().ok().map(|s| s.to_string())
}

fn query_bluetooth_winrt_paired() -> HashMap<String, BtDeviceLiveState> {
    use windows::Devices::Enumeration::DeviceInformation;
    use windows::core::HSTRING;
    use windows_collections::IIterable;

    let mut map = HashMap::new();
    let _com = devices::ComApartment::enter();
    let extra: IIterable<HSTRING> = vec![
        HSTRING::from("System.Devices.Aep.DeviceAddress"),
        HSTRING::from("System.Devices.Aep.IsConnected"),
    ]
    .into();

    let filters = [
        // Classic Bluetooth paired
        "System.Devices.Aep.ProtocolId:=\"{e0cbf06c-cd8b-4647-bb8a-263b43f0f974}\" AND System.Devices.Aep.IsPaired:=System.StructuredQueryType.Boolean#True",
        // Bluetooth LE paired
        "System.Devices.Aep.ProtocolId:=\"{bb7bb05e-5972-42b5-94fc-76eaa7084d49}\" AND System.Devices.Aep.IsPaired:=System.StructuredQueryType.Boolean#True",
    ];

    for aqs in filters {
        let Ok(op) = DeviceInformation::FindAllAsyncAqsFilterAndAdditionalProperties(
            &HSTRING::from(aqs),
            &extra,
        ) else {
            continue;
        };
        let Ok(list) = op.join() else {
            continue;
        };
        let count = list.Size().unwrap_or(0);
        for i in 0..count {
            let Ok(dev) = list.GetAt(i) else {
                continue;
            };
            let name = dev.Name().map(|n| n.to_string()).unwrap_or_default();
            let Ok(props) = dev.Properties() else {
                continue;
            };
            let addr_raw = winrt_prop_string(&props, "System.Devices.Aep.DeviceAddress")
                .or_else(|| {
                    extract_bt_address(&dev.Id().map(|s| s.to_string()).unwrap_or_default())
                })
                .unwrap_or_default();
            let clean: String = addr_raw
                .chars()
                .filter(|c| c.is_ascii_hexdigit())
                .collect::<String>()
                .to_ascii_uppercase();
            if clean.len() != 12 {
                continue;
            }
            let connected =
                winrt_prop_bool(&props, "System.Devices.Aep.IsConnected").unwrap_or(false);
            map.entry(clean.clone())
                .and_modify(|e: &mut BtDeviceLiveState| {
                    e.connected |= connected;
                    if e.name.is_empty() && !name.is_empty() {
                        e.name = name.clone();
                    }
                })
                .or_insert(BtDeviceLiveState {
                    address_hex: clean,
                    name,
                    connected,
                });
        }
    }
    map
}

/// Instant (< 2ms, zero radio inquiry) native Win32 query of paired/connected Bluetooth devices.
fn query_bluetooth_devices_native() -> HashMap<String, BtDeviceLiveState> {
    use windows_sys::Win32::Devices::Bluetooth::{
        BLUETOOTH_DEVICE_INFO, BLUETOOTH_DEVICE_SEARCH_PARAMS, BluetoothFindDeviceClose,
        BluetoothFindFirstDevice, BluetoothFindNextDevice,
    };
    let mut map = HashMap::new();
    let params = BLUETOOTH_DEVICE_SEARCH_PARAMS {
        dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
        fReturnAuthenticated: 1,
        fReturnRemembered: 1,
        fReturnUnknown: 0,
        fReturnConnected: 1,
        fIssueInquiry: 0,
        cTimeoutMultiplier: 0,
        hRadio: ptr::null_mut(),
    };
    let mut info = BLUETOOTH_DEVICE_INFO {
        dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_INFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let find = BluetoothFindFirstDevice(&params, &mut info);
        if !find.is_null() {
            loop {
                let addr_u64 = info.Address.Anonymous.ullLong;
                if addr_u64 != 0 {
                    let hex = format!("{addr_u64:012X}");
                    let end = info
                        .szName
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(info.szName.len());
                    let name = String::from_utf16_lossy(&info.szName[..end])
                        .trim()
                        .to_owned();
                    map.insert(
                        hex.clone(),
                        BtDeviceLiveState {
                            address_hex: hex,
                            name,
                            connected: info.fConnected != 0,
                        },
                    );
                }
                info = BLUETOOTH_DEVICE_INFO {
                    dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_INFO>() as u32,
                    ..Default::default()
                };
                if BluetoothFindNextDevice(find, &mut info) == 0 {
                    break;
                }
            }
            let _ = BluetoothFindDeviceClose(find);
        }
    }
    for (mac, st) in query_bluetooth_winrt_paired() {
        map.entry(mac)
            .and_modify(|e| {
                e.connected |= st.connected;
                if e.name.is_empty() && !st.name.is_empty() {
                    e.name = st.name.clone();
                }
            })
            .or_insert(st);
    }
    map
}

fn toggle_bluetooth_services_native(addr_u64: u64) -> usize {
    use windows_sys::Win32::{
        Devices::Bluetooth::{
            BLUETOOTH_DEVICE_INFO, BLUETOOTH_SERVICE_DISABLE, BLUETOOTH_SERVICE_ENABLE,
            BluetoothEnumerateInstalledServices, BluetoothGetDeviceInfo, BluetoothSetServiceState,
        },
        Foundation::CloseHandle,
    };
    use windows_sys::core::GUID;

    // Standard Classic Bluetooth Audio/HID profile UUIDs fallback
    const FALLBACK_SERVICES: [GUID; 4] = [
        GUID::from_u128(0x0000110b_0000_1000_8000_00805f9b34fb), // Audio Sink (A2DP)
        GUID::from_u128(0x0000111e_0000_1000_8000_00805f9b34fb), // Handsfree (HFP)
        GUID::from_u128(0x00001108_0000_1000_8000_00805f9b34fb), // Headset (HSP)
        GUID::from_u128(0x00001124_0000_1000_8000_00805f9b34fb), // Human Interface Device (HID)
    ];

    let radios = enumerate_bluetooth_radios();
    if radios.is_empty() {
        return 0;
    }

    let mut enabled_count = 0usize;
    for radio in radios {
        let mut info = BLUETOOTH_DEVICE_INFO {
            dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_INFO>() as u32,
            ..Default::default()
        };
        info.Address.Anonymous.ullLong = addr_u64;

        unsafe {
            let _ = BluetoothGetDeviceInfo(radio, &mut info);
            let mut guids = [GUID::from_u128(0); 16];
            let mut count = guids.len() as u32;
            let rc =
                BluetoothEnumerateInstalledServices(radio, &info, &mut count, guids.as_mut_ptr());
            let list: &[GUID] = if rc == 0 && count > 0 {
                &guids[..(count as usize).min(guids.len())]
            } else {
                &FALLBACK_SERVICES
            };
            for guid in list {
                let en_rc = BluetoothSetServiceState(radio, &info, guid, BLUETOOTH_SERVICE_ENABLE);
                if en_rc == 0 {
                    enabled_count += 1;
                } else {
                    // If already enabled (e.g. ERROR_INVALID_PARAMETER 87), disable -> re-enable to force bthport page
                    let dis_rc =
                        BluetoothSetServiceState(radio, &info, guid, BLUETOOTH_SERVICE_DISABLE);
                    if dis_rc == 0 {
                        thread::sleep(Duration::from_millis(200));
                        if BluetoothSetServiceState(radio, &info, guid, BLUETOOTH_SERVICE_ENABLE)
                            == 0
                        {
                            enabled_count += 1;
                        }
                    }
                }
            }
            CloseHandle(radio);
        }
    }
    enabled_count
}

fn check_bt_connected_now(addr_u64: u64) -> Option<bool> {
    use windows_sys::Win32::{
        Devices::Bluetooth::{BLUETOOTH_DEVICE_INFO, BluetoothGetDeviceInfo},
        Foundation::CloseHandle,
    };
    let radios = enumerate_bluetooth_radios();
    let mut found = false;
    let mut any_connected = false;
    for radio in radios {
        let mut info = BLUETOOTH_DEVICE_INFO {
            dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_INFO>() as u32,
            ..Default::default()
        };
        info.Address.Anonymous.ullLong = addr_u64;
        unsafe {
            if BluetoothGetDeviceInfo(radio, &mut info) == 0 {
                found = true;
                if info.fConnected != 0 {
                    any_connected = true;
                }
            }
            CloseHandle(radio);
        }
    }
    if found {
        return Some(any_connected);
    }
    winrt_is_bt_connected(addr_u64)
}

fn winrt_is_bt_connected(addr_u64: u64) -> Option<bool> {
    use windows::Devices::Bluetooth::{
        BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice,
    };
    let _com = devices::ComApartment::enter();
    if let Ok(op) = BluetoothDevice::FromBluetoothAddressAsync(addr_u64)
        && let Ok(dev) = op.join()
        && let Ok(st) = dev.ConnectionStatus()
        && st == BluetoothConnectionStatus::Connected
    {
        return Some(true);
    }
    if let Ok(op) = BluetoothLEDevice::FromBluetoothAddressAsync(addr_u64)
        && let Ok(dev) = op.join()
        && let Ok(st) = dev.ConnectionStatus()
    {
        return Some(st == BluetoothConnectionStatus::Connected);
    }
    None
}

fn winrt_page_bt_device(addr_u64: u64) -> bool {
    use windows::Devices::Bluetooth::{BluetoothCacheMode, BluetoothDevice, BluetoothLEDevice};
    let _com = devices::ComApartment::enter();
    let mut paged = false;
    if let Ok(op) = BluetoothDevice::FromBluetoothAddressAsync(addr_u64)
        && let Ok(dev) = op.join()
        && let Ok(rf_op) = dev.GetRfcommServicesWithCacheModeAsync(BluetoothCacheMode::Uncached)
        && rf_op.join().is_ok()
    {
        paged = true;
    }
    if let Ok(op) = BluetoothLEDevice::FromBluetoothAddressAsync(addr_u64)
        && let Ok(dev) = op.join()
        && let Ok(gatt_op) = dev.GetGattServicesWithCacheModeAsync(BluetoothCacheMode::Uncached)
        && gatt_op.join().is_ok()
    {
        paged = true;
    }
    paged
}

fn connect_bluetooth_device_native(
    address_hex: &str,
    name: Option<&str>,
) -> Result<String, String> {
    let (clean, addr_u64) = clean_bt_mac(address_hex)?;
    let label = name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&clean);

    if check_bt_connected_now(addr_u64) == Some(true)
        || winrt_is_bt_connected(addr_u64) == Some(true)
    {
        return Ok(format!("{label} ({clean}) is already connected."));
    }

    // Layer 1: Native Windows Bluetooth Audio oneshot reconnect (A2DP/HFP)
    let audio_hits = devices::bluetooth_audio_control(&clean, name, true).unwrap_or(0);

    // Layer 2: WinRT Classic RFCOMM + BLE GATT uncached page (actively pages Classic & BLE devices)
    let winrt_paged = if check_bt_connected_now(addr_u64) != Some(true) {
        winrt_page_bt_device(addr_u64)
    } else {
        false
    };

    // Layer 3: Classic BT service toggle fallback (for HID gamepads or stubborn A2DP endpoints)
    let svc_hits = if audio_hits == 0
        && check_bt_connected_now(addr_u64) != Some(true)
        && winrt_is_bt_connected(addr_u64) != Some(true)
    {
        toggle_bluetooth_services_native(addr_u64)
    } else {
        0
    };
    let audio_retry = if audio_hits == 0 && svc_hits > 0 {
        devices::bluetooth_audio_control(&clean, name, true).unwrap_or(0)
    } else {
        0
    };

    if audio_hits == 0 && audio_retry == 0 && !winrt_paged && svc_hits == 0 {
        return Err(format!(
            "Could not initiate Bluetooth connection for {label} ({clean}). Verify Bluetooth is ON and the device is powered on and in range."
        ));
    }

    // Wait up to ~2.8s so fast Bluetooth handshakes confirm immediately
    for _ in 0..7 {
        if check_bt_connected_now(addr_u64) == Some(true)
            || winrt_is_bt_connected(addr_u64) == Some(true)
        {
            return Ok(format!("Connected to {label} ({clean})."));
        }
        thread::sleep(Duration::from_millis(400));
    }
    Ok(format!(
        "Sent Bluetooth connect request to {label} ({clean}). Make sure the device is powered on, awake (e.g. press the PS/Xbox button), and in range."
    ))
}

fn disconnect_bluetooth_device_native(
    address_hex: &str,
    name: Option<&str>,
) -> Result<String, String> {
    use windows_sys::Win32::{Foundation::CloseHandle, System::IO::DeviceIoControl};
    // CTL_CODE(FILE_DEVICE_BLUETOOTH=0x41, 3, METHOD_BUFFERED, FILE_ANY_ACCESS) = 0x0041000C
    const IOCTL_BTH_DISCONNECT_DEVICE: u32 = 0x0041_000C;

    let (clean, addr_u64) = clean_bt_mac(address_hex)?;
    let label = name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&clean);

    // 1. Native Windows Bluetooth Audio oneshot disconnect (drops A2DP/HFP cleanly without auto-reconnect)
    let audio_hits = devices::bluetooth_audio_control(&clean, name, false).unwrap_or(0);
    // 2. Native Win32 baseband ACL link disconnect via all local Bluetooth radios
    let mut ioctl_ok = false;
    for radio in enumerate_bluetooth_radios() {
        let mut bytes_returned = 0u32;
        unsafe {
            if DeviceIoControl(
                radio,
                IOCTL_BTH_DISCONNECT_DEVICE,
                (&raw const addr_u64).cast(),
                std::mem::size_of::<u64>() as u32,
                ptr::null_mut(),
                0,
                &mut bytes_returned,
                ptr::null_mut(),
            ) != 0
            {
                ioctl_ok = true;
            }
            CloseHandle(radio);
        }
    }

    if audio_hits > 0 || ioctl_ok {
        for _ in 0..5 {
            if check_bt_connected_now(addr_u64) == Some(false) {
                break;
            }
            thread::sleep(Duration::from_millis(200));
        }
        Ok(format!("Disconnected {label} ({clean})."))
    } else if check_bt_connected_now(addr_u64) == Some(false) {
        Ok(format!("{label} ({clean}) is already disconnected."))
    } else {
        Err(format!(
            "Windows did not disconnect {label} ({clean}). Try again or toggle Bluetooth in Settings."
        ))
    }
}

pub fn scan_nearby_bluetooth_devices() -> Vec<NearbyBluetoothDevice> {
    use windows::Devices::Enumeration::DeviceInformation;
    use windows::core::HSTRING;
    use windows_collections::IIterable;
    use windows_sys::Win32::Devices::Bluetooth::{
        BLUETOOTH_DEVICE_INFO, BLUETOOTH_DEVICE_SEARCH_PARAMS, BluetoothFindDeviceClose,
        BluetoothFindFirstDevice, BluetoothFindNextDevice,
    };

    let mut results: Vec<NearbyBluetoothDevice> = Vec::new();
    let mut seen_keys = std::collections::HashSet::new();

    // 1. WinRT unpaired Classic + BLE discoverable/present devices
    {
        let _com = devices::ComApartment::enter();
        let extra: IIterable<HSTRING> = vec![
            HSTRING::from("System.Devices.Aep.DeviceAddress"),
            HSTRING::from("System.Devices.Aep.CanPair"),
            HSTRING::from("System.Devices.Aep.IsPaired"),
        ]
        .into();
        let filters = [
            (
                "Classic",
                "System.Devices.Aep.ProtocolId:=\"{e0cbf06c-cd8b-4647-bb8a-263b43f0f974}\" AND System.Devices.Aep.IsPaired:=System.StructuredQueryType.Boolean#False",
            ),
            (
                "BLE",
                "System.Devices.Aep.ProtocolId:=\"{bb7bb05e-5972-42b5-94fc-76eaa7084d49}\" AND System.Devices.Aep.IsPaired:=System.StructuredQueryType.Boolean#False",
            ),
        ];
        for (proto, aqs) in filters {
            let Ok(op) = DeviceInformation::FindAllAsyncAqsFilterAndAdditionalProperties(
                &HSTRING::from(aqs),
                &extra,
            ) else {
                continue;
            };
            let Ok(list) = op.join() else {
                continue;
            };
            let count = list.Size().unwrap_or(0);
            for i in 0..count {
                let Ok(dev) = list.GetAt(i) else {
                    continue;
                };
                let name = dev.Name().map(|n| n.to_string()).unwrap_or_default();
                if name.trim().is_empty() {
                    continue;
                }
                let id = dev.Id().map(|s| s.to_string()).unwrap_or_default();
                let props = dev.Properties().ok();
                let addr_hex = props
                    .as_ref()
                    .and_then(|p| winrt_prop_string(p, "System.Devices.Aep.DeviceAddress"))
                    .or_else(|| extract_bt_address(&id))
                    .map(|raw| {
                        raw.chars()
                            .filter(|c| c.is_ascii_hexdigit())
                            .collect::<String>()
                            .to_ascii_uppercase()
                    })
                    .filter(|h| h.len() == 12);
                let can_pair = props
                    .as_ref()
                    .and_then(|p| winrt_prop_bool(p, "System.Devices.Aep.CanPair"))
                    .unwrap_or(true);
                let is_paired = props
                    .as_ref()
                    .and_then(|p| winrt_prop_bool(p, "System.Devices.Aep.IsPaired"))
                    .unwrap_or(false);
                if is_paired {
                    continue;
                }
                let key = addr_hex
                    .clone()
                    .unwrap_or_else(|| name.trim().to_ascii_lowercase());
                if seen_keys.insert(key) {
                    results.push(NearbyBluetoothDevice {
                        id,
                        name,
                        address_hex: addr_hex,
                        protocol: proto.into(),
                        can_pair,
                        is_paired,
                    });
                }
            }
        }
    }

    // 2. Win32 Classic Bluetooth Inquiry (catches devices in pairing mode like DualShock 4)
    let params = BLUETOOTH_DEVICE_SEARCH_PARAMS {
        dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
        fReturnAuthenticated: 0,
        fReturnRemembered: 0,
        fReturnUnknown: 1,
        fReturnConnected: 0,
        fIssueInquiry: 1,
        cTimeoutMultiplier: 3,
        hRadio: ptr::null_mut(),
    };
    let mut info = BLUETOOTH_DEVICE_INFO {
        dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_INFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let find = BluetoothFindFirstDevice(&params, &mut info);
        if !find.is_null() {
            loop {
                let addr_u64 = info.Address.Anonymous.ullLong;
                if addr_u64 != 0 && info.fAuthenticated == 0 {
                    let hex = format!("{addr_u64:012X}");
                    let end = info
                        .szName
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(info.szName.len());
                    let name = String::from_utf16_lossy(&info.szName[..end])
                        .trim()
                        .to_owned();
                    let label = if name.is_empty() {
                        format!("Bluetooth Device ({hex})")
                    } else {
                        name
                    };
                    if seen_keys.insert(hex.clone()) {
                        results.push(NearbyBluetoothDevice {
                            id: format!("BTH_MAC_{hex}"),
                            name: label,
                            address_hex: Some(hex),
                            protocol: "Classic".into(),
                            can_pair: true,
                            is_paired: false,
                        });
                    }
                }
                info = BLUETOOTH_DEVICE_INFO {
                    dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_INFO>() as u32,
                    ..Default::default()
                };
                if BluetoothFindNextDevice(find, &mut info) == 0 {
                    break;
                }
            }
            let _ = BluetoothFindDeviceClose(find);
        }
    }

    results.sort_by_key(|a| a.name.to_ascii_lowercase());
    results
}

fn pair_bluetooth_device_native(
    device_id: Option<&str>,
    address_hex: Option<&str>,
    name: Option<&str>,
) -> Result<String, String> {
    use windows::Devices::Enumeration::{DeviceInformation, DevicePairingResultStatus};
    use windows::core::HSTRING;

    let label = name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or(address_hex)
        .unwrap_or("Bluetooth device");

    if let Some(id) = device_id
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with("BTH_MAC_"))
    {
        let _com = devices::ComApartment::enter();
        if let Ok(op) = DeviceInformation::CreateFromIdAsync(&HSTRING::from(id))
            && let Ok(dev) = op.join()
            && let Ok(pairing) = dev.Pairing()
            && let Ok(pair_op) = pairing.PairAsync()
            && let Ok(res) = pair_op.join()
        {
            let status = res.Status().unwrap_or(DevicePairingResultStatus::Failed);
            if status == DevicePairingResultStatus::Paired
                || status == DevicePairingResultStatus::AlreadyPaired
            {
                return Ok(format!("Paired {label}."));
            }
            return Err(format!(
                "Pairing {label} did not complete ({status:?}). If a PIN/passkey prompt is needed, use Windows Pair Settings."
            ));
        }
    }

    if let Some(addr) = address_hex {
        let (clean, addr_u64) = clean_bt_mac(addr)?;
        type FnBluetoothAuthenticateDeviceEx =
            unsafe extern "system" fn(isize, isize, *mut c_void, *const c_void, u32) -> u32;
        let wide = crate::native::wide("bthprops.cpl");
        let module =
            unsafe { LoadLibraryExW(wide.as_ptr(), ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if !module.is_null()
            && let Some(proc) =
                unsafe { GetProcAddress(module, c"BluetoothAuthenticateDeviceEx".as_ptr().cast()) }
        {
            use windows_sys::Win32::Devices::Bluetooth::BLUETOOTH_DEVICE_INFO;
            type RawProc = unsafe extern "system" fn() -> isize;
            let auth_fn: FnBluetoothAuthenticateDeviceEx =
                unsafe { std::mem::transmute::<RawProc, FnBluetoothAuthenticateDeviceEx>(proc) };
            let mut info = BLUETOOTH_DEVICE_INFO {
                dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_INFO>() as u32,
                ..Default::default()
            };
            info.Address.Anonymous.ullLong = addr_u64;
            let radios = enumerate_bluetooth_radios();
            let hradio = radios.first().copied().unwrap_or(ptr::null_mut()) as isize;
            let rc = unsafe { auth_fn(0, hradio, (&raw mut info).cast(), ptr::null(), 0) };
            for r in radios {
                unsafe { CloseHandle(r) };
            }
            if rc == 0 {
                let _ = toggle_bluetooth_services_native(addr_u64);
                return Ok(format!("Paired {label} ({clean})."));
            }
        }
    }

    dashboard_actions::shell_open("ms-settings:bluetooth", None, false)?;
    Ok(format!(
        "Opened Windows Bluetooth Settings to finish pairing {label}."
    ))
}

/// Calls Windows native `BluetoothRemoveDevice` from `bthprops.cpl` to cleanly unpair a device.
fn remove_bluetooth_device_native(address_hex: &str) -> Result<String, String> {
    let (clean, addr_u64) = clean_bt_mac(address_hex)?;

    type FnBluetoothRemoveDevice = unsafe extern "system" fn(*const u64) -> u32;
    let wide = crate::native::wide("bthprops.cpl");
    let module =
        unsafe { LoadLibraryExW(wide.as_ptr(), ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if module.is_null() {
        return Err("Windows Bluetooth API (bthprops.cpl) is unavailable.".into());
    }
    let proc = unsafe { GetProcAddress(module, c"BluetoothRemoveDevice".as_ptr().cast()) }
        .ok_or("BluetoothRemoveDevice export not found in bthprops.cpl.")?;
    type RawProc = unsafe extern "system" fn() -> isize;
    let remove_fn: FnBluetoothRemoveDevice =
        unsafe { std::mem::transmute::<RawProc, FnBluetoothRemoveDevice>(proc) };
    let rc = unsafe { remove_fn(&addr_u64) };
    if rc == 0 {
        Ok(format!("Unpaired Bluetooth device ({clean})."))
    } else if rc == 1168 {
        Err("Bluetooth device is already unpaired or not found.".into())
    } else {
        Err(format!(
            "Windows rejected removing Bluetooth device (Win32 code {rc})."
        ))
    }
}

fn is_verified_bluetooth_device_id(instance_id: &str, bt_device_ids: &[String]) -> bool {
    let target = instance_id.trim();
    !target.is_empty()
        && bt_device_ids
            .iter()
            .any(|id| id.trim().eq_ignore_ascii_case(target))
}

fn verify_pnp_bluetooth_adapter(instance_id: &str) -> Result<(), String> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct BtPnpRow {
        device_id: Option<String>,
    }
    let conn = wmi::WMIConnection::new()
        .map_err(|_| "Could not verify Bluetooth PnP device class via WMI.".to_string())?;
    let rows: Vec<BtPnpRow> = conn
        .raw_query("SELECT DeviceID FROM Win32_PnPEntity WHERE PNPClass = 'Bluetooth'")
        .map_err(|_| "Could not query Bluetooth adapters via WMI.".to_string())?;
    let ids: Vec<String> = rows.into_iter().filter_map(|r| r.device_id).collect();
    if is_verified_bluetooth_device_id(instance_id, &ids) {
        Ok(())
    } else {
        Err("Refusing pnputil action: target instance ID is not a verified Bluetooth-class PnP adapter.".into())
    }
}

fn manage_bluetooth_adapter(instance_id: &str, op: &str) -> Result<String, String> {
    system_controls::require_admin()?;
    if !valid_pnp_instance_id(instance_id) {
        return Err("Invalid PnP Bluetooth adapter instance ID.".into());
    }
    verify_pnp_bluetooth_adapter(instance_id)?;
    let (flag, verb) = match op {
        "enable" => ("/enable-device", "Enabled"),
        "disable" => ("/disable-device", "Disabled"),
        "restart" => ("/restart-device", "Restarted"),
        "remove" => ("/remove-device", "Removed"),
        _ => return Err("Unknown Bluetooth adapter operation.".into()),
    };
    let pnputil = crate::network::system_directory()
        .map(|d| d.join("pnputil.exe"))
        .unwrap_or_else(|_| std::path::PathBuf::from("pnputil.exe"));
    let out = Command::new(pnputil)
        .args([flag, instance_id.trim()])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Failed launching pnputil.exe: {e}"))?;
    if out.status.success() {
        Ok(format!("{verb} Bluetooth adapter cleanly."))
    } else {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let detail = if !stderr.trim().is_empty() {
            stderr.trim()
        } else {
            stdout.trim()
        };
        Err(format!(
            "pnputil {flag} failed: {}",
            if detail.is_empty() {
                "Device busy or reboot required."
            } else {
                detail
            }
        ))
    }
}

fn scan_hardware_changes() -> Result<String, String> {
    system_controls::require_admin()?;
    let pnputil = crate::network::system_directory()
        .map(|d| d.join("pnputil.exe"))
        .unwrap_or_else(|_| std::path::PathBuf::from("pnputil.exe"));
    let out = Command::new(pnputil)
        .arg("/scan-devices")
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Failed launching pnputil.exe: {e}"))?;
    if out.status.success() {
        Ok("Scanned for new/reset Bluetooth & USB hardware devices.".into())
    } else {
        Err("Hardware scan failed — check Device Manager.".into())
    }
}

/// Encodes a 12-byte little-endian DirectInput axis calibration block (`min, center, max`).
pub fn encode_di_axis_calibration(min: u32, center: u32, max: u32) -> [u8; 12] {
    let mut out = [0u8; 12];
    out[0..4].copy_from_slice(&min.to_le_bytes());
    out[4..8].copy_from_slice(&center.to_le_bytes());
    out[8..12].copy_from_slice(&max.to_le_bytes());
    out
}

fn valid_vid_pid(s: &str) -> bool {
    let up = s.trim().to_ascii_uppercase();
    up.len() == 17
        && up.starts_with("VID_")
        && up[8..].starts_with("&PID_")
        && up[4..8].chars().all(|c| c.is_ascii_hexdigit())
        && up[13..17].chars().all(|c| c.is_ascii_hexdigit())
}

const DI_CAL_ROOT: &str =
    r"System\CurrentControlSet\Control\MediaProperties\PrivateProperties\DirectInput";

fn reset_windows_calibration(vid_pid: Option<&str>) -> Result<String, String> {
    use winreg::{RegKey, enums::HKEY_CURRENT_USER};
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let Ok(root) = hkcu.open_subkey_with_flags(DI_CAL_ROOT, winreg::enums::KEY_ALL_ACCESS) else {
        return Ok(
            "No custom Windows DirectInput calibrations exist (already factory default).".into(),
        );
    };
    if let Some(vp) = vid_pid {
        if !valid_vid_pid(vp) {
            return Err("Invalid controller VID_xxxx&PID_xxxx identifier.".into());
        }
        let target = format!("{}\\Calibration", vp.trim().to_ascii_uppercase());
        let _ = root.delete_subkey_all(&target);
        return Ok(format!(
            "Reset Windows DirectInput calibration for {} to factory raw values.",
            vp.trim().to_ascii_uppercase()
        ));
    }
    let mut cleared = 0usize;
    let names: Vec<String> = root.enum_keys().flatten().collect();
    for key_name in names {
        if key_name.to_ascii_uppercase().starts_with("VID_") {
            let cal_path = format!("{key_name}\\Calibration");
            if root.delete_subkey_all(&cal_path).is_ok() {
                cleared += 1;
            }
        }
    }
    Ok(format!(
        "Reset Windows DirectInput calibration on {cleared} controller profile(s) to factory defaults."
    ))
}

fn write_windows_calibration(
    vid_pid: &str,
    lt_max_pct: u8,
    rt_max_pct: u8,
    lx_center: f32,
    ly_center: f32,
    rx_center: f32,
    ry_center: f32,
) -> Result<String, String> {
    use winreg::{
        RegKey, RegValue,
        enums::{HKEY_CURRENT_USER, REG_BINARY},
    };
    if !valid_vid_pid(vid_pid) {
        return Err(
            "Select or enter a valid controller VID_xxxx&PID_xxxx (e.g. VID_045E&PID_0B12).".into(),
        );
    }
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let base = format!(
        "{}\\{}\\Calibration\\0\\Type\\Axes",
        DI_CAL_ROOT,
        vid_pid.trim().to_ascii_uppercase()
    );
    let center_u32 = |bias: f32| -> u32 {
        let clamped = (0.5 + bias.clamp(-0.35, 0.35)) * 65535.0;
        clamped.round().clamp(1024.0, 64511.0) as u32
    };
    let trig_max_u32 = |pct: u8| -> u32 {
        let p = f32::from(pct.clamp(20, 100)) / 100.0;
        (p * 65535.0).round() as u32
    };
    let axes: [(u32, [u8; 12]); 6] = [
        (
            0,
            encode_di_axis_calibration(0, center_u32(lx_center), 65535),
        ),
        (
            1,
            encode_di_axis_calibration(0, center_u32(ly_center), 65535),
        ),
        (
            2,
            encode_di_axis_calibration(0, trig_max_u32(lt_max_pct) / 2, trig_max_u32(lt_max_pct)),
        ),
        (
            3,
            encode_di_axis_calibration(0, center_u32(rx_center), 65535),
        ),
        (
            4,
            encode_di_axis_calibration(0, center_u32(ry_center), 65535),
        ),
        (
            5,
            encode_di_axis_calibration(0, trig_max_u32(rt_max_pct) / 2, trig_max_u32(rt_max_pct)),
        ),
    ];
    for (idx, bytes) in axes {
        let (sub, _) = hkcu
            .create_subkey(format!("{base}\\{idx}"))
            .map_err(|e| format!("Could not write calibration key: {e}"))?;
        let val = RegValue {
            vtype: REG_BINARY,
            bytes: std::borrow::Cow::Borrowed(&bytes),
        };
        sub.set_raw_value("Calibration", &val)
            .map_err(|e| format!("Could not write axis {idx} calibration: {e}"))?;
    }
    let upper_vp = vid_pid.trim().to_ascii_uppercase();
    let mut msg = format!(
        "Wrote custom DirectInput calibration for {upper_vp} (LT max {}%, RT max {}%). Reconnect controller or restart game to apply.",
        lt_max_pct.clamp(20, 100),
        rt_max_pct.clamp(20, 100)
    );
    if upper_vp.starts_with("VID_045E") {
        msg.push_str(" Note: Xbox/XInput games ignore Windows DirectInput registry calibration — keep the 250 Hz ViGEmBus Virtual Bridge running for XInput games.");
    }
    Ok(msg)
}

fn disable_gamepad_power_saving() -> Result<String, String> {
    system_controls::require_admin()?;
    let powercfg = crate::network::system_directory()
        .map(|d| d.join("powercfg.exe"))
        .unwrap_or_else(|_| std::path::PathBuf::from("powercfg.exe"));
    // Disable USB selective suspend on current power plan (AC & DC) to prevent wireless dongle/controller dropouts
    let _ = Command::new(&powercfg)
        .args([
            "/SETACVALUEINDEX",
            "SCHEME_CURRENT",
            "2a737441-1930-4402-8d77-b2bebba308a3",
            "48e6b7a6-50f5-4782-a5d4-53bb8f07e226",
            "0",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    let _ = Command::new(&powercfg)
        .args([
            "/SETDCVALUEINDEX",
            "SCHEME_CURRENT",
            "2a737441-1930-4402-8d77-b2bebba308a3",
            "48e6b7a6-50f5-4782-a5d4-53bb8f07e226",
            "0",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    let _ = Command::new(&powercfg)
        .args(["/SETACTIVE", "SCHEME_CURRENT"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    Ok("Disabled USB Selective Suspend on active power plan (prevents controller & Bluetooth dongle dropouts).".into())
}

pub fn gaming_devices_snapshot() -> GamingDevicesSnapshot {
    // Run Bluetooth battery probe, native Win32 Bluetooth query, audio endpoint enumeration,
    // and Bluetooth PnP scan concurrently so Bluetooth Devices loads rapidly.
    let (bt_peripherals, bt_live_map, audio_res, pnp_rows) = thread::scope(|s| {
        let h_bt = s.spawn(battery::bluetooth_peripherals_fresh);
        let h_bt_live = s.spawn(query_bluetooth_devices_native);
        let h_audio = s.spawn(devices::audio_devices);
        let h_pnp = s.spawn(|| {
            crate::pnp_bus::pnp_entities_by_classes(&["Bluetooth", "HIDClass"], false)
                .into_iter()
                .map(|e| {
                    (
                        e.name,
                        e.pnp_class,
                        e.device_id,
                        e.manufacturer,
                        e.error_code,
                    )
                })
                .collect::<Vec<_>>()
        });
        let bt = h_bt.join().unwrap_or_default();
        let bt_live = h_bt_live.join().unwrap_or_default();
        let aud = h_audio
            .join()
            .unwrap_or_else(|_| Err("Audio scan failed".into()));
        let pnp = h_pnp.join().unwrap_or_default();
        (bt, bt_live, aud, pnp)
    });

    let mut devices_list: Vec<GamingWirelessDevice> = Vec::new();
    let mut seen_names = std::collections::HashSet::new();
    let mut seen_macs = std::collections::HashSet::new();

    let mut bt_bat_by_mac: HashMap<String, u8> = HashMap::new();
    let mut bt_bat_by_name: HashMap<String, u8> = HashMap::new();
    for p in &bt_peripherals {
        if let Some(mac) = battery::extract_bt_mac_from_instance(&p.instance_id) {
            bt_bat_by_mac.insert(mac, p.battery_percent);
        }
        let norm = battery::normalize_bt_name(&p.name);
        if !norm.is_empty() {
            bt_bat_by_name.insert(norm, p.battery_percent);
        }
    }
    let lookup_bt_battery = |mac: Option<&str>, name: &str| -> Option<u8> {
        if let Some(m) = mac
            && let Some(v) = bt_bat_by_mac.get(&m.to_ascii_uppercase())
        {
            return Some(*v);
        }
        let norm = battery::normalize_bt_name(name);
        if norm.is_empty() {
            return None;
        }
        bt_bat_by_name.get(&norm).copied().or_else(|| {
            bt_bat_by_name
                .iter()
                .find(|(k, _)| norm.contains(k.as_str()) || k.contains(norm.as_str()))
                .map(|(_, v)| *v)
        })
    };

    // 1. Bluetooth Audio Endpoints (Earbuds, Headsets, Speakers — with 1-click Set Default Output!)
    let mut audio_map: HashMap<String, (String, bool)> = HashMap::new();
    if let Ok(audio_list) = audio_res {
        for a in audio_list.outputs {
            let low = a.name.to_ascii_lowercase();
            let norm = battery::normalize_bt_name(&a.name);
            let bt_match = bt_live_map.values().find(|b| {
                let bn = battery::normalize_bt_name(&b.name);
                !bn.is_empty() && (norm == bn || norm.contains(&bn) || bn.contains(&norm))
            });
            let bat = lookup_bt_battery(bt_match.map(|b| b.address_hex.as_str()), &a.name);
            let is_bt_audio = low.contains("bluetooth") || bat.is_some() || bt_match.is_some();
            if !is_bt_audio {
                continue;
            }
            audio_map.insert(low.clone(), (a.id.clone(), a.default));
            if let Some(cat) = classify_device_category(&a.name, "AudioEndpoint", "")
                && seen_names.insert(norm.clone())
            {
                let bt_addr = bt_match.map(|b| {
                    seen_macs.insert(b.address_hex.clone());
                    b.address_hex.clone()
                });
                let bt_conn = bt_match.map(|b| b.connected);
                devices_list.push(GamingWirelessDevice {
                    id: format!("audio-{}", a.id),
                    name: a.name,
                    category: cat.into(),
                    connection: "Bluetooth Audio".into(),
                    status: if a.default {
                        "Active Default Output".into()
                    } else {
                        "Connected · Ready".into()
                    },
                    manufacturer: "Windows Audio".into(),
                    battery_percent: bat,
                    xinput_slot: None,
                    audio_endpoint_id: Some(a.id),
                    is_default_audio: a.default,
                    bluetooth_address: bt_addr,
                    bluetooth_connected: bt_conn,
                    has_issue: false,
                    issue_detail: None,
                });
            }
        }
    }

    // 3. PnP Hardware (Bluetooth Adapters + Controllers, Gaming Peripherals, Earbuds, Phones)
    let mut bluetooth_adapters: Vec<BluetoothAdapterInfo> = Vec::new();
    let mut seen_adapters = std::collections::HashSet::new();
    for (name, pnp_class, device_id, manufacturer, cm_err) in &pnp_rows {
        let cm_err = *cm_err;
        if is_bluetooth_adapter_pnp(name, pnp_class, device_id)
            && seen_adapters.insert(device_id.to_ascii_uppercase())
        {
            let enabled = cm_err != 22;
            let has_issue = cm_err != 0;
            let status = if cm_err == 0 {
                "Active / OK".to_owned()
            } else if cm_err == 22 {
                "Disabled (Code 22)".to_owned()
            } else {
                format!("Driver Fault (Code {cm_err})")
            };
            bluetooth_adapters.push(BluetoothAdapterInfo {
                instance_id: device_id.clone(),
                name: name.clone(),
                manufacturer: manufacturer.clone(),
                status,
                enabled,
                has_issue,
                error_code: cm_err,
            });
            continue;
        }
        // Strictly Bluetooth devices only (exclude USB/HID/WPD/System non-Bluetooth items)
        let dev_upper = device_id.to_ascii_uppercase();
        if !pnp_class.eq_ignore_ascii_case("Bluetooth") && !dev_upper.starts_with("BTH") {
            continue;
        }
        let Some(cat) = classify_device_category(name, pnp_class, device_id) else {
            continue;
        };
        let low = name.to_ascii_lowercase();
        let norm = battery::normalize_bt_name(name);
        if !seen_names.insert(norm.clone()) {
            continue;
        }
        let has_issue = cm_err != 0;
        let status = if cm_err == 0 {
            "Connected / OK".to_owned()
        } else if cm_err == 22 {
            "Disabled (Code 22)".to_owned()
        } else {
            format!("Driver Fault (Code {cm_err})")
        };
        let connection: String = "Bluetooth".into();
        let audio_hit = audio_map
            .iter()
            .find(|(k, _)| k.contains(low.as_str()) || low.contains(k.as_str()))
            .map(|(_, v)| v.clone());
        let bt_addr = extract_bt_address(device_id);
        let bt_live = bt_addr
            .as_deref()
            .and_then(|mac| bt_live_map.get(mac))
            .or_else(|| {
                (connection == "Bluetooth").then(|| {
                    bt_live_map.values().find(|b| {
                        let bn = battery::normalize_bt_name(&b.name);
                        !bn.is_empty() && (norm == bn || norm.contains(&bn) || bn.contains(&norm))
                    })
                })?
            });
        let bt_addr = bt_addr.or_else(|| bt_live.map(|b| b.address_hex.clone()));
        let mut bat = lookup_bt_battery(bt_addr.as_deref(), name);
        if bat.is_none() && cat == "controller" {
            bat = crate::input_lab::any_live_sony_battery().map(|(p, _)| p);
        }
        if let Some(ref mac) = bt_addr
            && !seen_macs.insert(mac.clone())
            && cm_err == 0
        {
            continue;
        }
        let bt_connected = bt_live.map(|b| b.connected);
        let status = if cm_err != 0 {
            status
        } else if let Some(conn) = bt_connected {
            if conn {
                "Connected".to_owned()
            } else {
                "Paired (Disconnected)".to_owned()
            }
        } else {
            status
        };

        devices_list.push(GamingWirelessDevice {
            id: device_id.clone(),
            name: name.clone(),
            category: cat.into(),
            connection,
            status,
            manufacturer: manufacturer.clone(),
            battery_percent: bat,
            xinput_slot: None,
            audio_endpoint_id: audio_hit.as_ref().map(|(id, _)| id.clone()),
            is_default_audio: audio_hit.as_ref().is_some_and(|(_, def)| *def),
            bluetooth_address: bt_addr,
            bluetooth_connected: bt_connected,
            has_issue,
            issue_detail: has_issue.then(|| format!("PnP ConfigManager Error Code {cm_err}")),
        });
    }

    // 4. Add any remaining Bluetooth battery peripherals that didn't match a PnP row
    for p in bt_peripherals {
        let norm = battery::normalize_bt_name(&p.name);
        let bt_addr = extract_bt_address(&p.instance_id)
            .or_else(|| battery::extract_bt_mac_from_instance(&p.instance_id));
        if bt_addr.as_ref().is_some_and(|m| seen_macs.contains(m)) {
            continue;
        }
        if seen_names.insert(norm) {
            let cat = classify_device_category(&p.name, "Bluetooth", "BTHENUM\\DEV_")
                .unwrap_or("bluetooth");
            let bt_connected = bt_addr
                .as_deref()
                .and_then(|mac| bt_live_map.get(mac))
                .map(|b| b.connected);
            if let Some(ref mac) = bt_addr {
                seen_macs.insert(mac.clone());
            }
            devices_list.push(GamingWirelessDevice {
                id: p.instance_id,
                name: p.name,
                category: cat.into(),
                connection: "Bluetooth".into(),
                status: format!("Battery {}%", p.battery_percent),
                manufacturer: "Bluetooth".into(),
                battery_percent: Some(p.battery_percent),
                xinput_slot: None,
                audio_endpoint_id: None,
                is_default_audio: false,
                bluetooth_address: bt_addr,
                bluetooth_connected: bt_connected,
                has_issue: p.battery_percent <= 15,
                issue_detail: (p.battery_percent <= 15)
                    .then(|| format!("Low battery ({}%).", p.battery_percent)),
            });
        }
    }

    // 5. Include any paired Bluetooth devices reported by Win32 bthprops not already listed
    for bt in bt_live_map.values() {
        if bt.name.is_empty() || seen_macs.contains(&bt.address_hex) {
            continue;
        }
        let norm = battery::normalize_bt_name(&bt.name);
        if !seen_names.insert(norm) {
            continue;
        }
        let bat = lookup_bt_battery(Some(&bt.address_hex), &bt.name);
        let cat =
            classify_device_category(&bt.name, "Bluetooth", "BTHENUM\\DEV_").unwrap_or("bluetooth");
        devices_list.push(GamingWirelessDevice {
            id: format!("BTHENUM\\DEV_{}", bt.address_hex),
            name: bt.name.clone(),
            category: cat.into(),
            connection: "Bluetooth".into(),
            status: if bt.connected {
                "Connected".into()
            } else {
                "Paired (Disconnected)".into()
            },
            manufacturer: "Bluetooth".into(),
            battery_percent: bat,
            xinput_slot: None,
            audio_endpoint_id: None,
            is_default_audio: false,
            bluetooth_address: Some(bt.address_hex.clone()),
            bluetooth_connected: Some(bt.connected),
            has_issue: false,
            issue_detail: None,
        });
    }

    // Sort: controllers first, then audio, phones, peripherals, bluetooth
    let order = |c: &str| match c {
        "controller" => 0,
        "audio" => 1,
        "phone" => 2,
        "peripheral" => 3,
        _ => 4,
    };
    devices_list.sort_by(|a, b| {
        order(&a.category)
            .cmp(&order(&b.category))
            .then(a.name.cmp(&b.name))
    });
    bluetooth_adapters.sort_by(|a, b| a.name.cmp(&b.name));

    let total = devices_list.len();
    let controllers_count = devices_list
        .iter()
        .filter(|d| d.category == "controller")
        .count();
    let audio_count = devices_list
        .iter()
        .filter(|d| d.category == "audio")
        .count();
    let phones_count = devices_list
        .iter()
        .filter(|d| d.category == "phone")
        .count();
    let issues_count = devices_list.iter().filter(|d| d.has_issue).count()
        + bluetooth_adapters.iter().filter(|a| a.has_issue).count();

    GamingDevicesSnapshot {
        devices: devices_list,
        bluetooth_adapters,
        total,
        controllers_count,
        audio_count,
        phones_count,
        issues_count,
    }
}

pub fn execute(action: GamepadAction) -> Result<String, String> {
    match action {
        GamepadAction::Rumble {
            slot,
            left_pct,
            right_pct,
            duration_ms,
        } => set_rumble(slot, left_pct, right_pct, duration_ms),
        GamepadAction::StopAllRumble => Ok(stop_all_rumble()),
        GamepadAction::OpenJoyCpl => {
            let exe = crate::network::system_directory()
                .map(|d| d.join("control.exe"))
                .unwrap_or_else(|_| std::path::PathBuf::from("control.exe"));
            Command::new(exe)
                .arg("joy.cpl")
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .map_err(|e| format!("Failed opening joy.cpl: {e}"))?;
            Ok("Opened Windows Game Controller Calibration (joy.cpl).".into())
        }
        GamepadAction::OpenBluetoothSettings => {
            dashboard_actions::shell_open("ms-settings:bluetooth", None, false)?;
            Ok("Opened Windows Bluetooth & Devices Settings.".into())
        }
        GamepadAction::OpenSoundSettings => {
            dashboard_actions::shell_open("ms-settings:sound", None, false)?;
            Ok("Opened Windows Sound Settings.".into())
        }
        GamepadAction::OpenPhoneLink => {
            dashboard_actions::shell_open("ms-phone:", None, false)?;
            Ok("Opened Windows Phone Link.".into())
        }
        GamepadAction::OpenDeviceManager => {
            let exe = crate::network::system_directory()
                .map(|d| d.join("mmc.exe"))
                .unwrap_or_else(|_| std::path::PathBuf::from("mmc.exe"));
            Command::new(exe)
                .arg("devmgmt.msc")
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .map_err(|e| format!("Failed opening Device Manager: {e}"))?;
            Ok("Opened Windows Device Manager.".into())
        }
        GamepadAction::RestartBluetoothService => {
            system_controls::require_admin()?;
            let net = crate::network::system_directory()
                .map(|d| d.join("net.exe"))
                .unwrap_or_else(|_| std::path::PathBuf::from("net.exe"));
            let _ = Command::new(&net)
                .args(["stop", "bthserv"])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
            let out = Command::new(&net)
                .args(["start", "bthserv"])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map_err(|e| format!("Failed starting bthserv: {e}"))?;
            crate::pnp_bus::invalidate();
            if out.status.success() {
                Ok("Restarted Windows Bluetooth Support Service (bthserv).".into())
            } else {
                Err("Could not restart bthserv — check Windows Services.".into())
            }
        }
        GamepadAction::SetDefaultAudio { endpoint_id } => {
            devices::set_default_audio_output(&endpoint_id)?;
            Ok("Switched default Windows audio output device.".into())
        }
        GamepadAction::AddBluetoothDevice => {
            dashboard_actions::shell_open("ms-settings:bluetooth", None, false)?;
            Ok("Opened Windows Bluetooth pairing settings.".into())
        }
        GamepadAction::PairBluetoothDevice {
            device_id,
            address_hex,
            name,
        } => {
            let res = pair_bluetooth_device_native(
                device_id.as_deref(),
                address_hex.as_deref(),
                name.as_deref(),
            );
            crate::pnp_bus::invalidate();
            res
        }
        GamepadAction::ConnectBluetoothDevice { address_hex, name } => {
            let res = connect_bluetooth_device_native(&address_hex, name.as_deref());
            crate::pnp_bus::invalidate();
            res
        }
        GamepadAction::DisconnectBluetoothDevice { address_hex, name } => {
            let res = disconnect_bluetooth_device_native(&address_hex, name.as_deref());
            crate::pnp_bus::invalidate();
            res
        }
        GamepadAction::RemoveBluetoothDevice { address_hex } => {
            let res = remove_bluetooth_device_native(&address_hex);
            crate::pnp_bus::invalidate();
            res
        }
        GamepadAction::SetBluetoothAdapter { instance_id, op } => {
            let res = manage_bluetooth_adapter(&instance_id, &op);
            crate::pnp_bus::invalidate();
            res
        }
        GamepadAction::ScanHardwareChanges => {
            let res = scan_hardware_changes();
            crate::pnp_bus::invalidate();
            res
        }
        GamepadAction::ResetWindowsCalibration { vid_pid } => {
            reset_windows_calibration(vid_pid.as_deref())
        }
        GamepadAction::WriteWindowsCalibration {
            vid_pid,
            lt_max_pct,
            rt_max_pct,
            lx_center,
            ly_center,
            rx_center,
            ry_center,
        } => write_windows_calibration(
            &vid_pid, lt_max_pct, rt_max_pct, lx_center, ly_center, rx_center, ry_center,
        ),
        GamepadAction::DisableGamepadPowerSaving => disable_gamepad_power_saving(),
        GamepadAction::OpenSteamController => {
            dashboard_actions::shell_open("steam://open/settings/controller", None, false)?;
            Ok("Opened Steam Controller Settings.".into())
        }
        GamepadAction::OpenXboxAccessories => {
            dashboard_actions::shell_open("xboxaccessories://", None, false)?;
            Ok("Opened Microsoft Xbox Accessories app.".into())
        }
        GamepadAction::OpenVigemInstall => {
            dashboard_actions::shell_open(
                "https://github.com/nefarius/ViGEmBus/releases/latest",
                None,
                false,
            )?;
            Ok("Opened official ViGEmBus driver release page.".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_controllers_earbuds_phones_and_peripherals() {
        assert_eq!(
            classify_device_category("Xbox Wireless Controller", "HIDClass", "BTHENUM\\DEV_1"),
            Some("controller")
        );
        assert_eq!(
            classify_device_category("DualSense Wireless Controller", "HIDClass", "USB\\VID_054C"),
            Some("controller")
        );
        assert_eq!(
            classify_device_category("Apple AirPods Pro", "AudioEndpoint", "BTHENUM\\DEV_2"),
            Some("audio")
        );
        assert_eq!(
            classify_device_category("Samsung Galaxy S24 Ultra", "WPD", "USB\\VID_04E8"),
            Some("phone")
        );
        assert_eq!(
            classify_device_category("Razer Viper V3 Pro", "Mouse", "HID\\VID_1532"),
            Some("peripheral")
        );
        assert_eq!(
            classify_device_category(
                "Realtek Gaming 2.5GbE Family Controller",
                "Net",
                "PCI\\VEN_10EC"
            ),
            None
        );
    }

    #[test]
    fn normalizes_xinput_axes_and_battery() {
        assert_eq!(norm_axis(0), 0.0);
        assert_eq!(norm_axis(32767), 1.0);
        assert_eq!(norm_axis(-32768), -1.0);
        assert_eq!(decode_battery(1, 0).2, Some(100));
        assert_eq!(decode_battery(2, 1).2, Some(25));
    }

    #[test]
    fn gamepad_snapshot_and_audio_endpoints_stay_fast() {
        // Warm one-time LoadLibraryW("xinput1_4.dll") before measuring steady-state polling.
        let _ = poll_xinput_slots();
        let t0 = std::time::Instant::now();
        let _xi = poll_xinput_slots();
        let xi_ms = t0.elapsed().as_millis();

        let t1 = std::time::Instant::now();
        let _hid = gamepad_snapshot(true);
        let hid_ms = t1.elapsed().as_millis();

        let t2 = std::time::Instant::now();
        let _aud = devices::audio_devices();
        let aud_ms = t2.elapsed().as_millis();

        let t3 = std::time::Instant::now();
        let gd_cold = gaming_devices_snapshot();
        let gd_cold_ms = t3.elapsed().as_millis();

        let t4 = std::time::Instant::now();
        let gd_warm = gaming_devices_snapshot();
        let gd_warm_ms = t4.elapsed().as_millis();

        eprintln!(
            "PERF AUDIT: xinput={xi_ms}ms | hid={hid_ms}ms | audio={aud_ms}ms | gaming_devices(cold, {} devs)={gd_cold_ms}ms | gaming_devices(warm, {} devs)={gd_warm_ms}ms",
            gd_cold.total, gd_warm.total
        );
        let xi_limit = if std::env::var_os("CI").is_some() {
            500
        } else {
            250
        };
        assert!(xi_ms < xi_limit, "XInput poll took too long: {xi_ms}ms");
        assert!(hid_ms < 1000, "HID gamepad scan took too long: {hid_ms}ms");
        assert!(
            aud_ms < 500,
            "Audio endpoint enumeration took too long: {aud_ms}ms"
        );
    }

    #[test]
    fn parses_bt_mac_validates_pnp_and_encodes_calibration() {
        assert_eq!(
            extract_bt_address(r"BTHENUM\DEV_AABBCCDDEEFF\8&123456&0&BLUETOOTHDEVICE_AABBCCDDEEFF"),
            Some("AABBCCDDEEFF".into())
        );
        assert!(valid_pnp_instance_id(r"USB\VID_8087&PID_0032\5&12345&0&14"));
        assert!(!valid_pnp_instance_id("USB\\BAD;whoami"));
        assert!(valid_vid_pid("VID_045E&PID_0B12"));
        assert!(!valid_vid_pid("VID_BAD"));
        let cal = encode_di_axis_calibration(0, 32767, 38010);
        assert_eq!(u32::from_le_bytes(cal[0..4].try_into().unwrap()), 0);
        assert_eq!(u32::from_le_bytes(cal[4..8].try_into().unwrap()), 32767);
        assert_eq!(u32::from_le_bytes(cal[8..12].try_into().unwrap()), 38010);
    }

    #[test]
    fn enforces_mandatory_rumble_auto_stop_ceiling() {
        assert_eq!(safe_rumble_duration_ms(0, true), 3000);
        assert_eq!(safe_rumble_duration_ms(10_000, true), 3000);
        assert_eq!(safe_rumble_duration_ms(10, true), 50);
        assert_eq!(safe_rumble_duration_ms(800, true), 800);
        assert_eq!(safe_rumble_duration_ms(0, false), 0);

        let bt_ids = vec![r"USB\VID_8087&PID_0032\5&12345&0&14".to_string()];
        assert!(is_verified_bluetooth_device_id(
            r"usb\vid_8087&pid_0032\5&12345&0&14",
            &bt_ids
        ));
        assert!(!is_verified_bluetooth_device_id(
            r"PCI\VEN_10DE&DEV_2782\4&123&0&0008",
            &bt_ids
        ));
    }

    #[test]
    fn identifies_playstation_generations_and_bluetooth_hid_paths() {
        assert_eq!(
            identify_controller(0x054C, 0x0CE6, "Wireless Controller").2,
            "ps5"
        );
        assert!(identify_controller(0x054C, 0x0CE6, "Wireless Controller").3);
        assert_eq!(
            identify_controller(0x054C, 0x09CC, "Wireless Controller").2,
            "ps4"
        );
        assert!(identify_controller(0x054C, 0x05C4, "Wireless Controller").3);
        assert_eq!(
            identify_controller(0x054C, 0x0268, "PLAYSTATION(R)3 Controller").2,
            "ps3"
        );
        assert!(!identify_controller(0x054C, 0x0268, "").3);
        assert_eq!(identify_controller(0x0810, 0x0001, "").2, "ps2");
        assert_eq!(identify_controller(0x054C, 0x0CDA, "").2, "ps1");
        assert_eq!(identify_controller(0x045E, 0x0B12, "").2, "xbox");
        assert_eq!(identify_controller(0x057E, 0x2009, "").2, "switch");

        let bt_ps4_path =
            r"\\?\hid#{00001124-0000-1000-8000-00805f9b34fb}_vid&0002054c_pid&09cc#8&1234";
        assert!(is_known_controller_hid_path(bt_ps4_path));
        assert_eq!(
            hid_transport_from_path(bt_ps4_path, 0x054C, 0x09CC),
            "Bluetooth (Classic)"
        );
        let usb_ps4_path = r"\\?\hid#vid_054c&pid_09cc#7&abcd";
        assert!(is_known_controller_hid_path(usb_ps4_path));
        assert_eq!(
            hid_transport_from_path(usb_ps4_path, 0x054C, 0x09CC),
            "USB (Wired)"
        );
    }
}
