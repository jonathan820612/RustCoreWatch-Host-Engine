//! Native Win32 DirectShow COM UVC Camera Controller (`IAMVideoProcAmp` + `IAMCameraControl`).
//! Zero external binaries, zero virtual camera drivers, zero anti-cheat risk.
//! Adjusts camera hardware properties directly — works even while OBS/Discord is streaming.

use crate::{devices::ComApartment, native, secrets};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    ffi::c_void,
    fs,
    path::{Path, PathBuf},
    ptr,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};
use windows::{
    Win32::System::Com::{
        CLSCTX_INPROC_SERVER, CoCreateInstance, IEnumMoniker, IMoniker,
        StructuredStorage::IPropertyBag,
    },
    core::{GUID, HRESULT, Interface, PCWSTR},
};

const CAM_PRESETS_FILE: &str = "camera-presets.json";

const CLSID_SYSTEM_DEVICE_ENUM: GUID = GUID::from_u128(0x62be5d10_60eb_11d0_bd3b_00a0c911ce86);
const IID_ICREATE_DEV_ENUM: GUID = GUID::from_u128(0x29840822_5b84_11d0_bd3b_00a0c911ce86);
const CLSID_VIDEO_INPUT_DEVICE_CATEGORY: GUID =
    GUID::from_u128(0x860bb310_5d01_11d0_bd3b_00a0c911ce86);
const IID_IBASE_FILTER: GUID = GUID::from_u128(0x56a86895_0ad4_11ce_b03a_0020af0ba770);
const IID_IAM_VIDEO_PROC_AMP: GUID = GUID::from_u128(0xc6e13360_30ac_11d0_a18c_00a0c9118956);
const IID_IAM_CAMERA_CONTROL: GUID = GUID::from_u128(0xc6e13370_30ac_11d0_a18c_00a0c9118956);

const FLAG_AUTO: i32 = 1;
const FLAG_MANUAL: i32 = 2;

#[repr(C)]
struct IUnknownVtbl {
    query_interface:
        unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

#[repr(C)]
struct ICreateDevEnumVtbl {
    base: IUnknownVtbl,
    create_class_enumerator:
        unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void, u32) -> HRESULT,
}

/// Shared ABI layout for both `IAMVideoProcAmp` and `IAMCameraControl`:
/// `[0..3]` `IUnknown`, `[3]` `GetRange`, `[4]` `Set`, `[5]` `Get`.
#[repr(C)]
struct IPropRangeVtbl {
    base: IUnknownVtbl,
    get_range: unsafe extern "system" fn(
        *mut c_void,
        i32,
        *mut i32,
        *mut i32,
        *mut i32,
        *mut i32,
        *mut i32,
    ) -> HRESULT,
    set: unsafe extern "system" fn(*mut c_void, i32, i32, i32) -> HRESULT,
    get: unsafe extern "system" fn(*mut c_void, i32, *mut i32, *mut i32) -> HRESULT,
}

struct RawComPtr(*mut c_void);

impl Drop for RawComPtr {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let vtbl = *(self.0 as *mut *const IUnknownVtbl);
                ((*vtbl).release)(self.0);
            }
        }
    }
}

impl RawComPtr {
    fn query(&self, iid: &GUID) -> Option<RawComPtr> {
        if self.0.is_null() {
            return None;
        }
        let mut out: *mut c_void = ptr::null_mut();
        let hr = unsafe {
            let vtbl = *(self.0 as *mut *const IUnknownVtbl);
            ((*vtbl).query_interface)(self.0, iid, &mut out)
        };
        (hr.0 == 0 && !out.is_null()).then_some(RawComPtr(out))
    }

    fn prop_get_range(&self, prop: i32) -> Option<(i32, i32, i32, i32, i32)> {
        let (mut min, mut max, mut step, mut def, mut caps) = (0, 0, 0, 0, 0);
        let hr = unsafe {
            let vtbl = *(self.0 as *mut *const IPropRangeVtbl);
            ((*vtbl).get_range)(self.0, prop, &mut min, &mut max, &mut step, &mut def, &mut caps)
        };
        (hr.0 == 0).then_some((min, max, step.max(1), def, caps))
    }

    fn prop_get(&self, prop: i32) -> Option<(i32, i32)> {
        let (mut val, mut flags) = (0, 0);
        let hr = unsafe {
            let vtbl = *(self.0 as *mut *const IPropRangeVtbl);
            ((*vtbl).get)(self.0, prop, &mut val, &mut flags)
        };
        (hr.0 == 0).then_some((val, flags))
    }

    fn prop_set(&self, prop: i32, value: i32, flags: i32) -> Result<(), HRESULT> {
        let hr = unsafe {
            let vtbl = *(self.0 as *mut *const IPropRangeVtbl);
            ((*vtbl).set)(self.0, prop, value, flags)
        };
        if hr.0 == 0 {
            Ok(())
        } else {
            Err(hr)
        }
    }
}

#[derive(Clone, Copy)]
struct PropSpec {
    key: &'static str,
    label: &'static str,
    group: &'static str, // "picture" | "lens"
    unit: &'static str,
    id: i32,
}

const PICTURE_PROPS: &[PropSpec] = &[
    PropSpec { key: "brightness", label: "Brightness", group: "picture", unit: "", id: 0 },
    PropSpec { key: "contrast", label: "Contrast", group: "picture", unit: "", id: 1 },
    PropSpec { key: "hue", label: "Hue", group: "picture", unit: "°", id: 2 },
    PropSpec { key: "saturation", label: "Saturation", group: "picture", unit: "", id: 3 },
    PropSpec { key: "sharpness", label: "Sharpness", group: "picture", unit: "", id: 4 },
    PropSpec { key: "gamma", label: "Gamma", group: "picture", unit: "", id: 5 },
    PropSpec { key: "color_enable", label: "Color Enable", group: "picture", unit: "", id: 6 },
    PropSpec { key: "white_balance", label: "White Balance", group: "picture", unit: "K", id: 7 },
    PropSpec { key: "backlight_comp", label: "Backlight Comp", group: "picture", unit: "", id: 8 },
    PropSpec { key: "gain", label: "Gain", group: "picture", unit: "", id: 9 },
];

const LENS_PROPS: &[PropSpec] = &[
    PropSpec { key: "exposure", label: "Exposure", group: "lens", unit: "EV", id: 4 },
    PropSpec { key: "focus", label: "Focus", group: "lens", unit: "", id: 6 },
    PropSpec { key: "zoom", label: "Zoom", group: "lens", unit: "", id: 3 },
    PropSpec { key: "pan", label: "Pan", group: "lens", unit: "°", id: 0 },
    PropSpec { key: "tilt", label: "Tilt", group: "lens", unit: "°", id: 1 },
    PropSpec { key: "roll", label: "Roll", group: "lens", unit: "°", id: 2 },
    PropSpec { key: "iris", label: "Iris", group: "lens", unit: "", id: 5 },
];

fn find_prop_spec(key: &str) -> Option<PropSpec> {
    PICTURE_PROPS
        .iter()
        .chain(LENS_PROPS.iter())
        .copied()
        .find(|s| s.key == key)
}

pub fn snap_to_range(value: i32, min: i32, max: i32, step: i32) -> i32 {
    let lo = min.min(max);
    let hi = min.max(max);
    let clamped = value.clamp(lo, hi);
    let s = step.max(1);
    let offset = clamped - lo;
    let snapped = lo + ((offset + s / 2) / s) * s;
    snapped.clamp(lo, hi)
}

pub fn classify_prop_writability(min: i32, max: i32, caps: i32) -> (bool, bool, bool, Option<String>) {
    let supports_auto = (caps & FLAG_AUTO) != 0;
    let supports_manual = (caps & FLAG_MANUAL) != 0 && min < max;
    let writable = supports_auto || supports_manual;
    let lock_reason = if writable {
        None
    } else if min >= max {
        Some("Fixed value (read-only on this camera)".into())
    } else {
        Some("Read-only on this camera driver".into())
    };
    (supports_auto, supports_manual, writable, lock_reason)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraControlProp {
    pub key: String,
    pub label: String,
    pub group: String,
    pub unit: String,
    pub min: i32,
    pub max: i32,
    pub step: i32,
    pub default_val: i32,
    pub value: i32,
    pub auto: bool,
    pub supports_auto: bool,
    pub supports_manual: bool,
    #[serde(default = "default_true")]
    pub writable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lock_reason: Option<String>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraDevice {
    pub id: String,
    pub name: String,
    pub device_path: String,
    pub controls: Vec<CameraControlProp>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraPresetValue {
    pub value: i32,
    pub auto: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraPreset {
    pub id: String,
    pub name: String,
    pub camera_id: String,
    pub camera_name: String,
    pub values: BTreeMap<String, CameraPresetValue>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraStateSnapshot {
    pub cameras: Vec<CameraDevice>,
    pub presets: Vec<CameraPreset>,
    pub on_air_preset_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CameraAction {
    Scan,
    SetProperty {
        camera_id: String,
        prop_key: String,
        value: i32,
        auto: bool,
    },
    ResetDefaults {
        camera_id: String,
    },
    SavePreset {
        name: String,
        camera_id: String,
    },
    ApplyPreset {
        preset_id: String,
        camera_id: Option<String>,
    },
    DeletePreset {
        preset_id: String,
    },
    SetOnAirPreset {
        preset_id: Option<String>,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraResponse {
    pub ok: bool,
    pub message: String,
    pub data: CameraStateSnapshot,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rejected_prop: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lock_reason: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CameraPresetStore {
    presets: Vec<CameraPreset>,
    on_air_preset_id: Option<String>,
}

fn read_bag_string(bag: &IPropertyBag, name: &str) -> Option<String> {
    let wname = native::wide(name);
    let mut var = windows::Win32::System::Variant::VARIANT::default();
    let res = unsafe { bag.Read(PCWSTR(wname.as_ptr()), &mut var, None) };
    if res.is_err() {
        return None;
    }
    let out = var.to_string();
    let clean = out.trim().to_owned();
    (!clean.is_empty()).then_some(clean)
}

fn read_props(iface: &RawComPtr, specs: &[PropSpec]) -> Vec<CameraControlProp> {
    let mut out = Vec::new();
    for spec in specs {
        let Some((min, max, step, default_val, caps)) = iface.prop_get_range(spec.id) else {
            continue;
        };
        let (value, flags) = iface.prop_get(spec.id).unwrap_or((default_val, FLAG_MANUAL));
        let (supports_auto, supports_manual, writable, lock_reason) =
            classify_prop_writability(min, max, caps);
        out.push(CameraControlProp {
            key: spec.key.to_owned(),
            label: spec.label.to_owned(),
            group: spec.group.to_owned(),
            unit: spec.unit.to_owned(),
            min,
            max,
            step,
            default_val,
            value: snap_to_range(value, min, max, step),
            auto: (flags & FLAG_AUTO) != 0,
            supports_auto,
            supports_manual,
            writable,
            lock_reason,
        });
    }
    out
}

fn enum_video_monikers() -> Vec<(String, String, RawComPtr)> {
    let mut found = Vec::new();
    let Ok(unk): Result<windows::core::IUnknown, _> =
        (unsafe { CoCreateInstance(&CLSID_SYSTEM_DEVICE_ENUM, None, CLSCTX_INPROC_SERVER) })
    else {
        return found;
    };
    let dev_enum_raw = RawComPtr(unk.into_raw());
    let Some(dev_enum) = dev_enum_raw.query(&IID_ICREATE_DEV_ENUM) else {
        return found;
    };
    let mut enum_ptr: *mut c_void = ptr::null_mut();
    let hr = unsafe {
        let vtbl = *(dev_enum.0 as *mut *const ICreateDevEnumVtbl);
        ((*vtbl).create_class_enumerator)(
            dev_enum.0,
            &CLSID_VIDEO_INPUT_DEVICE_CATEGORY,
            &mut enum_ptr,
            0,
        )
    };
    if hr.0 != 0 || enum_ptr.is_null() {
        return found;
    }
    let enum_moniker = unsafe { IEnumMoniker::from_raw(enum_ptr) };

    loop {
        let mut slot: [Option<IMoniker>; 1] = [None];
        let mut fetched = 0u32;
        let hr = unsafe { enum_moniker.Next(&mut slot, Some(&mut fetched)) };
        if hr.0 != 0 || fetched == 0 {
            break;
        }
        let Some(moniker) = slot[0].take() else {
            break;
        };
        let (mut name, mut path) = (String::new(), String::new());
        if let Ok(bag_unk) = unsafe {
            moniker.BindToStorage::<_, _, IPropertyBag>(None, None)
        } {
            name = read_bag_string(&bag_unk, "FriendlyName").unwrap_or_default();
            path = read_bag_string(&bag_unk, "DevicePath").unwrap_or_default();
        }
        if name.is_empty() {
            name = "USB Video Camera".into();
        }
        let id = if !path.is_empty() {
            path.clone()
        } else {
            name.clone()
        };
        if let Ok(filter_obj) = unsafe {
            moniker.BindToObject::<_, _, windows::core::IUnknown>(None, None)
        } {
            let filter_raw = RawComPtr(filter_obj.into_raw());
            if let Some(base) = filter_raw.query(&IID_IBASE_FILTER) {
                found.push((id, name, base));
            }
        }
    }
    found
}

fn scan_cameras_native() -> Vec<CameraDevice> {
    let _com = ComApartment::enter();
    let monikers = enum_video_monikers();
    let mut devices = Vec::new();
    for (id, name, filter) in monikers {
        let mut controls = Vec::new();
        if let Some(vpa) = filter.query(&IID_IAM_VIDEO_PROC_AMP) {
            controls.extend(read_props(&vpa, PICTURE_PROPS));
        }
        if let Some(cc) = filter.query(&IID_IAM_CAMERA_CONTROL) {
            controls.extend(read_props(&cc, LENS_PROPS));
        }
        devices.push(CameraDevice {
            device_path: id.clone(),
            id,
            name,
            controls,
        });
    }
    devices
}

enum PropSetError {
    Rejected(String),
    Fatal(String),
}

fn format_rejection_reason(spec: PropSpec, hr: HRESULT) -> String {
    let code = hr.0 as u32;
    if matches!(spec.key, "pan" | "tilt") && matches!(code, 0x8007_0057 | 0x8007_001F) {
        return format!(
            "'{}' is locked by the camera driver (try zooming in first on digital-PTZ cams).",
            spec.label
        );
    }
    match code {
        0x8007_0057 => format!("'{}' is not adjustable or locked by this camera driver.", spec.label),
        0x8007_001F | 0x8007_0490 => {
            format!("'{}' is unavailable on this camera right now.", spec.label)
        }
        0x8007_0005 => format!("'{}' access was denied (another app may hold exclusive lock).", spec.label),
        _ => format!("'{}' rejected by camera driver (HRESULT 0x{code:08X}).", spec.label),
    }
}

fn apply_single_prop(
    camera_id: &str,
    spec: PropSpec,
    value: i32,
    auto: bool,
) -> Result<i32, PropSetError> {
    let _com = ComApartment::enter();
    let monikers = enum_video_monikers();
    let (_, _, filter) = monikers
        .into_iter()
        .find(|(id, name, _)| id == camera_id || name == camera_id)
        .ok_or_else(|| PropSetError::Fatal("Selected camera is disconnected or unavailable.".to_owned()))?;

    let iid = if spec.group == "picture" {
        &IID_IAM_VIDEO_PROC_AMP
    } else {
        &IID_IAM_CAMERA_CONTROL
    };
    let iface = filter
        .query(iid)
        .ok_or_else(|| PropSetError::Rejected(format!("Camera does not expose '{}'.", spec.label)))?;
    let (min, max, step, def, caps) = iface
        .prop_get_range(spec.id)
        .ok_or_else(|| PropSetError::Rejected(format!("Camera does not support '{}'.", spec.label)))?;
    let (supports_auto, supports_manual, _writable, lock_reason) =
        classify_prop_writability(min, max, caps);
    let use_auto = auto && supports_auto;
    if !use_auto && !supports_manual {
        return Err(PropSetError::Rejected(
            lock_reason.unwrap_or_else(|| format!("'{}' is read-only on this camera.", spec.label)),
        ));
    }
    let target = if use_auto {
        def
    } else {
        snap_to_range(value, min, max, step)
    };
    let flags = if use_auto { FLAG_AUTO } else { FLAG_MANUAL };
    iface
        .prop_set(spec.id, target, flags)
        .map_err(|hr| PropSetError::Rejected(format_rejection_reason(spec, hr)))?;
    Ok(target)
}

fn reset_camera_defaults(camera_id: &str) -> Result<usize, String> {
    let _com = ComApartment::enter();
    let monikers = enum_video_monikers();
    let (_, _, filter) = monikers
        .into_iter()
        .find(|(id, name, _)| id == camera_id || name == camera_id)
        .ok_or_else(|| "Selected camera is disconnected or unavailable.".to_owned())?;

    let mut count = 0usize;
    if let Some(vpa) = filter.query(&IID_IAM_VIDEO_PROC_AMP) {
        for spec in PICTURE_PROPS {
            if let Some((_min, _max, _step, def, caps)) = vpa.prop_get_range(spec.id) {
                let flags = if (caps & FLAG_AUTO) != 0 {
                    FLAG_AUTO
                } else {
                    FLAG_MANUAL
                };
                if vpa.prop_set(spec.id, def, flags).is_ok() {
                    count += 1;
                }
            }
        }
    }
    if let Some(cc) = filter.query(&IID_IAM_CAMERA_CONTROL) {
        for spec in LENS_PROPS {
            if let Some((_min, _max, _step, def, caps)) = cc.prop_get_range(spec.id) {
                let flags = if (caps & FLAG_AUTO) != 0 {
                    FLAG_AUTO
                } else {
                    FLAG_MANUAL
                };
                if cc.prop_set(spec.id, def, flags).is_ok() {
                    count += 1;
                }
            }
        }
    }
    Ok(count)
}

pub struct CameraManager {
    store_path: Option<PathBuf>,
    store: Mutex<CameraPresetStore>,
}

impl CameraManager {
    pub fn open(data_dir: Option<&Path>) -> Self {
        let store_path = data_dir.map(|d| d.join(CAM_PRESETS_FILE));
        let store = store_path
            .as_ref()
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str::<CameraPresetStore>(&s).ok())
            .unwrap_or_default();
        Self {
            store_path,
            store: Mutex::new(store),
        }
    }

    fn save_store(&self, store: &CameraPresetStore) {
        if let Some(path) = &self.store_path {
            if let Some(parent) = path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            secrets::write_json_atomic(path, store);
        }
    }

    fn build_snapshot(&self, store: &CameraPresetStore) -> CameraStateSnapshot {
        CameraStateSnapshot {
            cameras: scan_cameras_native(),
            presets: store.presets.clone(),
            on_air_preset_id: store.on_air_preset_id.clone(),
        }
    }

    pub fn apply_on_air_preset(&self) -> Result<Option<String>, String> {
        let preset = {
            let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            let Some(pid) = store.on_air_preset_id.as_deref() else {
                return Ok(None);
            };
            store.presets.iter().find(|p| p.id == pid).cloned()
        };
        let Some(preset) = preset else {
            return Ok(None);
        };
        let mut applied = 0usize;
        for (key, val) in &preset.values {
            if let Some(spec) = find_prop_spec(key)
                && apply_single_prop(&preset.camera_id, spec, val.value, val.auto).is_ok()
            {
                applied += 1;
            }
        }
        if applied > 0 {
            Ok(Some(format!("Camera → {}", preset.name)))
        } else {
            Ok(None)
        }
    }

    pub fn execute(&self, action: CameraAction) -> Result<CameraResponse, String> {
        let message = match action {
            CameraAction::Scan => {
                let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let data = self.build_snapshot(&store);
                let msg = format!("Found {} camera(s).", data.cameras.len());
                return Ok(CameraResponse {
                    ok: true,
                    message: msg,
                    data,
                    rejected_prop: None,
                    lock_reason: None,
                });
            }
            CameraAction::SetProperty {
                camera_id,
                prop_key,
                value,
                auto,
            } => {
                let spec = find_prop_spec(&prop_key)
                    .ok_or_else(|| format!("Unknown camera property '{prop_key}'."))?;
                match apply_single_prop(&camera_id, spec, value, auto) {
                    Ok(applied) => {
                        if auto {
                            format!("{} → Auto", spec.label)
                        } else {
                            format!("{} → {applied}{}", spec.label, spec.unit)
                        }
                    }
                    Err(PropSetError::Rejected(reason)) => {
                        let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                        let data = self.build_snapshot(&store);
                        return Ok(CameraResponse {
                            ok: false,
                            message: reason.clone(),
                            data,
                            rejected_prop: Some(prop_key),
                            lock_reason: Some(reason),
                        });
                    }
                    Err(PropSetError::Fatal(err)) => return Err(err),
                }
            }
            CameraAction::ResetDefaults { camera_id } => {
                let n = reset_camera_defaults(&camera_id)?;
                format!("Reset {n} camera control(s) to hardware defaults.")
            }
            CameraAction::SavePreset { name, camera_id } => {
                let trimmed = name.trim();
                if trimmed.is_empty() {
                    return Err("Enter a preset name first.".into());
                }
                let cams = scan_cameras_native();
                let cam = cams
                    .iter()
                    .find(|c| c.id == camera_id || c.name == camera_id)
                    .ok_or_else(|| "Selected camera is not connected.".to_owned())?;
                let mut values = BTreeMap::new();
                for prop in &cam.controls {
                    values.insert(
                        prop.key.clone(),
                        CameraPresetValue {
                            value: prop.value,
                            auto: prop.auto,
                        },
                    );
                }
                let id = format!(
                    "cam-{}",
                    SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_millis()
                );
                let preset = CameraPreset {
                    id,
                    name: trimmed.to_owned(),
                    camera_id: cam.id.clone(),
                    camera_name: cam.name.clone(),
                    values,
                };
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                store.presets.push(preset);
                self.save_store(&store);
                format!("Saved camera preset '{trimmed}' ({} controls).", cam.controls.len())
            }
            CameraAction::ApplyPreset {
                preset_id,
                camera_id,
            } => {
                let preset = {
                    let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                    store
                        .presets
                        .iter()
                        .find(|p| p.id == preset_id)
                        .cloned()
                        .ok_or_else(|| "Camera preset not found.".to_owned())?
                };
                let target_cam = camera_id.as_deref().unwrap_or(&preset.camera_id);
                let mut applied = 0usize;
                for (key, val) in &preset.values {
                    if let Some(spec) = find_prop_spec(key)
                        && apply_single_prop(target_cam, spec, val.value, val.auto).is_ok()
                    {
                        applied += 1;
                    }
                }
                format!("Applied preset '{}' ({applied} control(s)).", preset.name)
            }
            CameraAction::DeletePreset { preset_id } => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let before = store.presets.len();
                store.presets.retain(|p| p.id != preset_id);
                if store.on_air_preset_id.as_deref() == Some(preset_id.as_str()) {
                    store.on_air_preset_id = None;
                }
                self.save_store(&store);
                if store.presets.len() < before {
                    "Deleted camera preset.".into()
                } else {
                    "Preset was already removed.".into()
                }
            }
            CameraAction::SetOnAirPreset { preset_id } => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                store.on_air_preset_id = preset_id.clone();
                self.save_store(&store);
                if preset_id.is_some() {
                    "Assigned On-Air camera preset.".into()
                } else {
                    "Cleared On-Air camera preset.".into()
                }
            }
        };

        let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        let data = self.build_snapshot(&store);
        Ok(CameraResponse {
            ok: true,
            message,
            data,
            rejected_prop: None,
            lock_reason: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_and_snaps_values_to_driver_step() {
        assert_eq!(snap_to_range(150, 0, 100, 10), 100);
        assert_eq!(snap_to_range(-20, 0, 100, 10), 0);
        assert_eq!(snap_to_range(24, 0, 100, 10), 20);
        assert_eq!(snap_to_range(26, 0, 100, 10), 30);
        assert_eq!(snap_to_range(4600, 2800, 6500, 100), 4600);
        assert_eq!(snap_to_range(4660, 2800, 6500, 100), 4700);
    }

    #[test]
    fn validates_known_property_keys_and_rejects_unknown() {
        assert_eq!(find_prop_spec("brightness").map(|s| s.group), Some("picture"));
        assert_eq!(find_prop_spec("exposure").map(|s| s.group), Some("lens"));
        assert!(find_prop_spec("not_a_uvc_prop").is_none());
    }

    #[test]
    fn preset_store_roundtrips_and_tracks_on_air_preset() {
        let dir = tempfile::tempdir().unwrap();
        let mgr = CameraManager::open(Some(dir.path()));
        let mut store = CameraPresetStore::default();
        let mut values = BTreeMap::new();
        values.insert(
            "brightness".into(),
            CameraPresetValue {
                value: 128,
                auto: false,
            },
        );
        store.presets.push(CameraPreset {
            id: "cam-test".into(),
            name: "Daylight Desk".into(),
            camera_id: "cam0".into(),
            camera_name: "Test Cam".into(),
            values,
        });
        store.on_air_preset_id = Some("cam-test".into());
        mgr.save_store(&store);

        let reloaded = CameraManager::open(Some(dir.path()));
        let loaded = reloaded.store.lock().unwrap();
        assert_eq!(loaded.presets.len(), 1);
        assert_eq!(loaded.presets[0].name, "Daylight Desk");
        assert_eq!(loaded.on_air_preset_id.as_deref(), Some("cam-test"));
    }

    #[test]
    fn classifies_readonly_and_fixed_range_props_as_static() {
        let (a, m, w, r) = classify_prop_writability(0, 100, 0);
        assert!(!a && !m && !w && r.is_some());

        let (a2, m2, w2, r2) = classify_prop_writability(50, 50, FLAG_MANUAL);
        assert!(!a2 && !m2 && !w2 && r2.is_some());

        let (a3, m3, w3, r3) = classify_prop_writability(0, 100, FLAG_AUTO | FLAG_MANUAL);
        assert!(a3 && m3 && w3 && r3.is_none());

        let (a4, m4, w4, r4) = classify_prop_writability(10, 10, FLAG_AUTO);
        assert!(a4 && !m4 && w4 && r4.is_none());
    }
}
