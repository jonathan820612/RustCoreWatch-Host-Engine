use crate::{dashboard_actions, devices, secrets};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    ffi::OsStr,
    fs,
    os::windows::{ffi::OsStrExt, process::CommandExt},
    path::{Path, PathBuf},
    process::Command,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};
use sysinfo::{ProcessesToUpdate, System};
use windows::Win32::{
    Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
    Media::Audio::{
        DEVICE_STATE_ACTIVE, EDataFlow,
        Endpoints::{IAudioEndpointVolume, IAudioMeterInformation},
        IAudioClient, IAudioSessionControl2, IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator,
        ISimpleAudioVolume, MMDeviceEnumerator, eCapture, eMultimedia, eRender,
    },
    System::Com::{
        CLSCTX_ALL, CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, STGM_READ,
        StructuredStorage::{PropVariantClear, PropVariantToStringAlloc},
    },
};
use windows::core::Interface;
use windows_sys::Win32::{
    Devices::DeviceAndDriverInstallation::{
        CM_Get_Device_IDW, CM_Get_Parent, CR_SUCCESS, DIGCF_ALLCLASSES, DIGCF_PRESENT,
        SP_DEVINFO_DATA, SPDRP_CLASS, SPDRP_DEVICEDESC, SPDRP_FRIENDLYNAME,
        SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo, SetupDiGetClassDevsW,
        SetupDiGetDeviceInstanceIdW, SetupDiGetDeviceRegistryPropertyW,
    },
    Foundation::ERROR_SUCCESS,
    Storage::FileSystem::GetDiskFreeSpaceExW,
    System::Power::{
        PowerGetActiveScheme, PowerReadACValueIndex, PowerSetActiveScheme, PowerWriteACValueIndex,
    },
};

const CREATOR_FILE: &str = "creator-studio.json";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

// GUID_USB_SUBGROUP {2a737441-1930-4402-8d77-b2bebba308a3}
const GUID_USB_SUBGROUP: windows_sys::core::GUID = windows_sys::core::GUID {
    data1: 0x2a73_7441,
    data2: 0x1930,
    data3: 0x4402,
    data4: [0x8d, 0x77, 0xb2, 0xbe, 0xbb, 0xa3, 0x08, 0xa3],
};
// GUID_USB_SELECTIVE_SUSPEND {48e6b7a6-50f5-4782-a5d4-53bb8f07e226}
const GUID_USB_SELECTIVE_SUSPEND: windows_sys::core::GUID = windows_sys::core::GUID {
    data1: 0x48e6_b7a6,
    data2: 0x50f5,
    data3: 0x4782,
    data4: [0xa5, 0xd4, 0x53, 0xbb, 0x8f, 0x07, 0xe2, 0x26],
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StudioLight {
    pub id: String,
    pub name: String,
    pub kind: String, // elgato | wled
    pub host: String,
    pub port: u16,
    #[serde(default)]
    pub on: bool,
    #[serde(default = "default_bri")]
    pub brightness: u8, // 0..=100
    #[serde(default = "default_kelvin")]
    pub kelvin: u32, // 2900..=7000 (Elgato)
    #[serde(default)]
    pub color_hex: String, // #RRGGBB (WLED)
}

fn default_bri() -> u8 {
    60
}
fn default_kelvin() -> u32 {
    4500
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeckButton {
    pub id: String,
    pub label: String,
    pub icon: String,
    pub color: String,
    pub action_kind: String, // obs_scene | obs_stream | obs_record | obs_replay | mic_mute | lights_on | lights_off | streamer_mode | profile | chapter_marker | ha_rule
    #[serde(default)]
    pub target: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatorConfig {
    #[serde(default)]
    pub recording_dir: String,
    #[serde(default = "default_bitrate")]
    pub target_bitrate_mbps: f64,
    #[serde(default)]
    pub preferred_mic_id: String,
    #[serde(default)]
    pub preferred_output_id: String,
    #[serde(default)]
    pub resolve_cache_dir: String,
    #[serde(default)]
    pub lights: Vec<StudioLight>,
    #[serde(default = "default_deck_buttons")]
    pub deck_buttons: Vec<DeckButton>,
}

fn default_bitrate() -> f64 {
    40.0
}

fn default_deck_buttons() -> Vec<DeckButton> {
    vec![
        DeckButton {
            id: "deck-rec".into(),
            label: "Toggle Record".into(),
            icon: "⏺️".into(),
            color: "#ef4444".into(),
            action_kind: "obs_record".into(),
            target: "toggle".into(),
        },
        DeckButton {
            id: "deck-stream".into(),
            label: "Toggle Stream".into(),
            icon: "📡".into(),
            color: "#8b5cf6".into(),
            action_kind: "obs_stream".into(),
            target: "toggle".into(),
        },
        DeckButton {
            id: "deck-replay".into(),
            label: "Save Replay".into(),
            icon: "🎞️".into(),
            color: "#0ea5e9".into(),
            action_kind: "obs_replay".into(),
            target: String::new(),
        },
        DeckButton {
            id: "deck-chapter".into(),
            label: "Mark Highlight".into(),
            icon: "🔖".into(),
            color: "#f59e0b".into(),
            action_kind: "chapter_marker".into(),
            target: "Highlight".into(),
        },
        DeckButton {
            id: "deck-mic".into(),
            label: "Mute / Unmute Mic".into(),
            icon: "🎙️".into(),
            color: "#ec4899".into(),
            action_kind: "mic_mute".into(),
            target: String::new(),
        },
        DeckButton {
            id: "deck-lights-on".into(),
            label: "Studio Lights ON".into(),
            icon: "💡".into(),
            color: "#22c55e".into(),
            action_kind: "lights_on".into(),
            target: String::new(),
        },
        DeckButton {
            id: "deck-lights-off".into(),
            label: "Studio Lights OFF".into(),
            icon: "🌙".into(),
            color: "#64748b".into(),
            action_kind: "lights_off".into(),
            target: String::new(),
        },
        DeckButton {
            id: "deck-privacy".into(),
            label: "Streamer Privacy".into(),
            icon: "🎥".into(),
            color: "#6366f1".into(),
            action_kind: "streamer_mode".into(),
            target: String::new(),
        },
    ]
}

impl Default for CreatorConfig {
    fn default() -> Self {
        let default_rec = std::env::var("USERPROFILE")
            .map(|p| {
                PathBuf::from(p)
                    .join("Videos")
                    .to_string_lossy()
                    .into_owned()
            })
            .unwrap_or_default();
        Self {
            recording_dir: default_rec,
            target_bitrate_mbps: default_bitrate(),
            preferred_mic_id: String::new(),
            preferred_output_id: String::new(),
            resolve_cache_dir: String::new(),
            lights: Vec::new(),
            deck_buttons: default_deck_buttons(),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CreatorAction {
    GetState,
    SaveSettings {
        recording_dir: String,
        target_bitrate_mbps: f64,
        resolve_cache_dir: Option<String>,
    },
    RunReadinessCheck,
    AudioSnapshot,
    SetEndpointMute {
        endpoint_id: String,
        muted: bool,
    },
    SetEndpointVolume {
        endpoint_id: String,
        volume_pct: u8,
    },
    SetDefaultEndpoint {
        endpoint_id: String,
    },
    SetPreferredDevices {
        mic_id: Option<String>,
        output_id: Option<String>,
    },
    RestorePreferredDevices,
    SetAppVolume {
        pid: u32,
        volume_pct: Option<u8>,
        muted: Option<bool>,
    },
    ToggleDefaultMicMute,
    UsbTopology,
    SetUsbSelectiveSuspend {
        enabled: bool,
    },
    SaveLight {
        light: StudioLight,
    },
    DeleteLight {
        id: String,
    },
    RefreshLights,
    ControlLight {
        id: String,
        on: bool,
        brightness: Option<u8>,
        kelvin: Option<u32>,
        color_hex: Option<String>,
    },
    AllLightsPower {
        on: bool,
    },
    SaveDeckButtons {
        buttons: Vec<DeckButton>,
    },
    ExportChapters {
        title: String,
        chapters: Vec<ChapterItem>,
    },
    ScanNleCaches,
    CleanNleCache {
        target_id: String,
    },
    ScaffoldProject {
        base_dir: String,
        project_name: String,
    },
    CheckFfmpeg,
    RunFfmpegJob {
        preset: String, // remux_mp4 | fix_vfr | proxy_720p | normalize_youtube
        input_path: String,
        fps: Option<u32>,
    },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChapterItem {
    pub timecode: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatorResponse {
    pub ok: bool,
    pub message: String,
    pub data: serde_json::Value,
}

pub struct CreatorManager {
    file: Option<PathBuf>,
    cfg: Mutex<CreatorConfig>,
}

impl CreatorManager {
    pub fn open(dir: Option<&Path>) -> Self {
        let file = dir.map(|d| d.join(CREATOR_FILE));
        let cfg = file
            .as_ref()
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|raw| serde_json::from_str::<CreatorConfig>(&raw).ok())
            .unwrap_or_default();
        Self {
            file,
            cfg: Mutex::new(cfg),
        }
    }

    pub fn config(&self) -> CreatorConfig {
        self.cfg.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn persist(&self, cfg: &CreatorConfig) {
        if let Some(p) = &self.file {
            secrets::write_json_atomic(p, cfg);
        }
    }

    pub fn set_all_lights_power(&self, on: bool) -> Result<String, String> {
        let mut cfg = self.config();
        if cfg.lights.is_empty() {
            return Ok("No studio lights configured.".into());
        }
        let mut ok_cnt = 0usize;
        for l in &mut cfg.lights {
            if control_studio_light(l, on, None, None, None).is_ok() {
                l.on = on;
                ok_cnt += 1;
            }
        }
        *self.cfg.lock().unwrap_or_else(|e| e.into_inner()) = cfg.clone();
        self.persist(&cfg);
        Ok(format!(
            "Turned {} {ok_cnt}/{} studio light(s).",
            if on { "ON" } else { "OFF" },
            cfg.lights.len()
        ))
    }

    pub fn execute(&self, action: CreatorAction) -> Result<CreatorResponse, String> {
        match action {
            CreatorAction::GetState => {
                let cfg = self.config();
                Ok(CreatorResponse {
                    ok: true,
                    message: "Loaded Creator Studio configuration.".into(),
                    data: serde_json::to_value(cfg).unwrap_or_default(),
                })
            }
            CreatorAction::SaveSettings {
                recording_dir,
                target_bitrate_mbps,
                resolve_cache_dir,
            } => {
                let mut guard = self.cfg.lock().unwrap_or_else(|e| e.into_inner());
                guard.recording_dir = recording_dir.trim().to_owned();
                guard.target_bitrate_mbps = target_bitrate_mbps.clamp(1.0, 1000.0);
                if let Some(rc) = resolve_cache_dir {
                    guard.resolve_cache_dir = rc.trim().to_owned();
                }
                let snap = guard.clone();
                self.persist(&snap);
                Ok(CreatorResponse {
                    ok: true,
                    message: "Saved Creator Studio recording & cache settings.".into(),
                    data: serde_json::to_value(snap).unwrap_or_default(),
                })
            }
            CreatorAction::RunReadinessCheck => {
                let cfg = self.config();
                let report = run_readiness_check(&cfg);
                Ok(CreatorResponse {
                    ok: true,
                    message: report["summary"]
                        .as_str()
                        .unwrap_or("Readiness check complete.")
                        .to_owned(),
                    data: report,
                })
            }
            CreatorAction::AudioSnapshot => {
                let cfg = self.config();
                let snap = collect_audio_snapshot(&cfg)?;
                Ok(CreatorResponse {
                    ok: true,
                    message: "Refreshed Windows WASAPI audio devices & app sessions.".into(),
                    data: snap,
                })
            }
            CreatorAction::SetEndpointMute { endpoint_id, muted } => {
                set_wasapi_endpoint_mute(&endpoint_id, muted)?;
                Ok(CreatorResponse {
                    ok: true,
                    message: format!("{} audio device.", if muted { "Muted" } else { "Unmuted" }),
                    data: serde_json::Value::Null,
                })
            }
            CreatorAction::SetEndpointVolume {
                endpoint_id,
                volume_pct,
            } => {
                set_wasapi_endpoint_volume(&endpoint_id, volume_pct)?;
                Ok(CreatorResponse {
                    ok: true,
                    message: format!("Set audio device volume to {}%.", volume_pct.min(100)),
                    data: serde_json::Value::Null,
                })
            }
            CreatorAction::SetDefaultEndpoint { endpoint_id } => {
                devices::set_default_audio_output(&endpoint_id)?;
                Ok(CreatorResponse {
                    ok: true,
                    message: "Switched Windows default audio device.".into(),
                    data: serde_json::Value::Null,
                })
            }
            CreatorAction::SetPreferredDevices { mic_id, output_id } => {
                let mut guard = self.cfg.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(m) = mic_id {
                    guard.preferred_mic_id = m;
                }
                if let Some(o) = output_id {
                    guard.preferred_output_id = o;
                }
                let snap = guard.clone();
                self.persist(&snap);
                Ok(CreatorResponse {
                    ok: true,
                    message: "Locked preferred Microphone / Headset audio devices.".into(),
                    data: serde_json::to_value(snap).unwrap_or_default(),
                })
            }
            CreatorAction::RestorePreferredDevices => {
                let cfg = self.config();
                let mut restored = Vec::new();
                if !cfg.preferred_mic_id.is_empty() {
                    devices::set_default_audio_output(&cfg.preferred_mic_id)?;
                    restored.push("Microphone");
                }
                if !cfg.preferred_output_id.is_empty() {
                    devices::set_default_audio_output(&cfg.preferred_output_id)?;
                    restored.push("Playback Output");
                }
                if restored.is_empty() {
                    return Err("Lock a preferred Mic or Output device first.".into());
                }
                Ok(CreatorResponse {
                    ok: true,
                    message: format!("Restored locked default {}.", restored.join(" & ")),
                    data: serde_json::Value::Null,
                })
            }
            CreatorAction::SetAppVolume {
                pid,
                volume_pct,
                muted,
            } => {
                set_wasapi_app_session(pid, volume_pct, muted)?;
                Ok(CreatorResponse {
                    ok: true,
                    message: format!("Updated audio session for PID {pid}."),
                    data: serde_json::Value::Null,
                })
            }
            CreatorAction::ToggleDefaultMicMute => {
                let muted = toggle_default_mic_mute()?;
                Ok(CreatorResponse {
                    ok: true,
                    message: if muted {
                        "Microphone MUTED.".into()
                    } else {
                        "Microphone LIVE (unmuted).".into()
                    },
                    data: serde_json::json!({ "muted": muted }),
                })
            }
            CreatorAction::UsbTopology => {
                let map = collect_usb_controller_map();
                Ok(CreatorResponse {
                    ok: true,
                    message: map["summary"]
                        .as_str()
                        .unwrap_or("Mapped USB Host Controllers.")
                        .to_owned(),
                    data: map,
                })
            }
            CreatorAction::SetUsbSelectiveSuspend { enabled } => {
                set_usb_selective_suspend(enabled)?;
                Ok(CreatorResponse {
                    ok: true,
                    message: if enabled {
                        "Enabled USB Selective Suspend on active power plan.".into()
                    } else {
                        "Disabled USB Selective Suspend on active power plan (recommended for capture cards & USB audio).".into()
                    },
                    data: serde_json::json!({ "usbSelectiveSuspend": enabled }),
                })
            }
            CreatorAction::SaveLight { mut light } => {
                let host = validate_lan_host(&light.host)?;
                light.host = host.to_owned();
                light.name = light.name.trim().to_owned();
                if light.name.is_empty() {
                    return Err("Studio light name is required.".into());
                }
                light.kind = match light.kind.trim().to_ascii_lowercase().as_str() {
                    "wled" => "wled".into(),
                    _ => "elgato".into(),
                };
                if light.port == 0 {
                    light.port = if light.kind == "wled" { 80 } else { 9123 };
                }
                if light.id.trim().is_empty() {
                    light.id = format!("light-{}", now_ms());
                }
                let mut guard = self.cfg.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(ex) = guard.lights.iter_mut().find(|l| l.id == light.id) {
                    *ex = light;
                } else {
                    guard.lights.push(light);
                }
                let snap = guard.clone();
                self.persist(&snap);
                Ok(CreatorResponse {
                    ok: true,
                    message: "Saved studio light.".into(),
                    data: serde_json::json!({ "lights": snap.lights }),
                })
            }
            CreatorAction::DeleteLight { id } => {
                let mut guard = self.cfg.lock().unwrap_or_else(|e| e.into_inner());
                guard.lights.retain(|l| l.id != id);
                let snap = guard.clone();
                self.persist(&snap);
                Ok(CreatorResponse {
                    ok: true,
                    message: "Removed studio light.".into(),
                    data: serde_json::json!({ "lights": snap.lights }),
                })
            }
            CreatorAction::RefreshLights => {
                let mut cfg = self.config();
                for l in &mut cfg.lights {
                    let _ = poll_studio_light(l);
                }
                *self.cfg.lock().unwrap_or_else(|e| e.into_inner()) = cfg.clone();
                self.persist(&cfg);
                Ok(CreatorResponse {
                    ok: true,
                    message: format!("Polled {} studio light(s).", cfg.lights.len()),
                    data: serde_json::json!({ "lights": cfg.lights }),
                })
            }
            CreatorAction::ControlLight {
                id,
                on,
                brightness,
                kelvin,
                color_hex,
            } => {
                let mut cfg = self.config();
                let light = cfg
                    .lights
                    .iter_mut()
                    .find(|l| l.id == id)
                    .ok_or("Studio light not found.")?;
                control_studio_light(light, on, brightness, kelvin, color_hex.as_deref())?;
                light.on = on;
                if let Some(b) = brightness {
                    light.brightness = b.min(100);
                }
                if let Some(k) = kelvin {
                    light.kelvin = k.clamp(2900, 7000);
                }
                if let Some(hex) = color_hex {
                    light.color_hex = hex;
                }
                let name = light.name.clone();
                *self.cfg.lock().unwrap_or_else(|e| e.into_inner()) = cfg.clone();
                self.persist(&cfg);
                Ok(CreatorResponse {
                    ok: true,
                    message: format!("Updated studio light '{name}'."),
                    data: serde_json::json!({ "lights": cfg.lights }),
                })
            }
            CreatorAction::AllLightsPower { on } => {
                let msg = self.set_all_lights_power(on)?;
                let cfg = self.config();
                Ok(CreatorResponse {
                    ok: true,
                    message: msg,
                    data: serde_json::json!({ "lights": cfg.lights }),
                })
            }
            CreatorAction::SaveDeckButtons { buttons } => {
                let mut guard = self.cfg.lock().unwrap_or_else(|e| e.into_inner());
                guard.deck_buttons = buttons;
                let snap = guard.clone();
                self.persist(&snap);
                Ok(CreatorResponse {
                    ok: true,
                    message: "Saved Virtual Control Deck layout.".into(),
                    data: serde_json::json!({ "deckButtons": snap.deck_buttons }),
                })
            }
            CreatorAction::ExportChapters { title, chapters } => {
                if chapters.is_empty() {
                    return Err("Add at least one chapter marker before exporting.".into());
                }
                let cfg = self.config();
                let dir = if cfg.recording_dir.trim().is_empty() {
                    std::env::var("USERPROFILE")
                        .map(|p| PathBuf::from(p).join("Videos"))
                        .unwrap_or_else(|_| PathBuf::from("."))
                } else {
                    PathBuf::from(&cfg.recording_dir)
                };
                let _ = fs::create_dir_all(&dir);
                let safe_title = sanitize_filename(if title.trim().is_empty() {
                    "recording"
                } else {
                    title.trim()
                });
                let yt_path = dir.join(format!("{safe_title}.chapters.txt"));
                let csv_path = dir.join(format!("{safe_title}.resolve-markers.csv"));

                let mut yt = String::new();
                let mut csv = String::from("Marker Name,Timecode,Color,Notes\n");
                for ch in &chapters {
                    yt.push_str(&format!("{} {}\n", ch.timecode.trim(), ch.label.trim()));
                    let esc_lbl = ch.label.trim().replace('"', "'");
                    csv.push_str(&format!(
                        "\"{}\",\"{}\",Blue,\"RustCoreWatch Chapter Marker\"\n",
                        esc_lbl,
                        ch.timecode.trim()
                    ));
                }
                fs::write(&yt_path, yt)
                    .map_err(|e| format!("Failed writing chapters file: {e}"))?;
                fs::write(&csv_path, csv)
                    .map_err(|e| format!("Failed writing Resolve CSV markers: {e}"))?;
                Ok(CreatorResponse {
                    ok: true,
                    message: format!(
                        "Exported {} marker(s) to {} & Resolve CSV.",
                        chapters.len(),
                        yt_path.display()
                    ),
                    data: serde_json::json!({
                        "youtubeFile": yt_path.to_string_lossy(),
                        "resolveCsv": csv_path.to_string_lossy(),
                    }),
                })
            }
            CreatorAction::ScanNleCaches => {
                let cfg = self.config();
                let targets = scan_nle_caches(&cfg);
                let total_bytes: u64 = targets.iter().filter_map(|t| t["bytes"].as_u64()).sum();
                Ok(CreatorResponse {
                    ok: true,
                    message: format!(
                        "Scanned {} NLE/Creator cache locations: {:.2} GiB reclaimable.",
                        targets.len(),
                        total_bytes as f64 / 1_073_741_824.0
                    ),
                    data: serde_json::json!({
                        "totalBytes": total_bytes,
                        "targets": targets,
                    }),
                })
            }
            CreatorAction::CleanNleCache { target_id } => {
                let cfg = self.config();
                let (removed_files, freed_bytes, label) = clean_nle_cache(&cfg, &target_id)?;
                let targets = scan_nle_caches(&cfg);
                let total_bytes: u64 = targets.iter().filter_map(|t| t["bytes"].as_u64()).sum();
                Ok(CreatorResponse {
                    ok: true,
                    message: format!(
                        "Cleaned '{label}': removed {removed_files} file(s), freed {:.1} MiB.",
                        freed_bytes as f64 / 1_048_576.0
                    ),
                    data: serde_json::json!({
                        "removedFiles": removed_files,
                        "freedBytes": freed_bytes,
                        "totalBytes": total_bytes,
                        "targets": targets,
                    }),
                })
            }
            CreatorAction::ScaffoldProject {
                base_dir,
                project_name,
            } => {
                let base = PathBuf::from(base_dir.trim());
                if base_dir.trim().is_empty() || !base.exists() {
                    return Err(
                        "Select an existing parent folder for the new YouTube project.".into(),
                    );
                }
                let safe = sanitize_filename(project_name.trim());
                if safe.is_empty() {
                    return Err("Enter a project name.".into());
                }
                let root = base.join(&safe);
                for sub in [
                    "01_Raw",
                    "02_Audio",
                    "03_B-Roll",
                    "04_Proxies",
                    "05_Thumbnails",
                    "06_Exports",
                ] {
                    fs::create_dir_all(root.join(sub))
                        .map_err(|e| format!("Failed creating project folder '{sub}': {e}"))?;
                }
                let ch_file = root.join("chapters.txt");
                if !ch_file.exists() {
                    let _ = fs::write(&ch_file, "00:00 Intro\n");
                }
                let _ = dashboard_actions::shell_open(&root.to_string_lossy(), None, false);
                Ok(CreatorResponse {
                    ok: true,
                    message: format!("Created YouTube project scaffold at '{}'.", root.display()),
                    data: serde_json::json!({ "projectPath": root.to_string_lossy() }),
                })
            }
            CreatorAction::CheckFfmpeg => {
                let info = detect_ffmpeg();
                let msg = if info["available"].as_bool().unwrap_or(false) {
                    format!(
                        "FFmpeg ready: {} (HW encoders: {})",
                        info["version"].as_str().unwrap_or(""),
                        info["hwEncoders"]
                            .as_array()
                            .map(|a| a
                                .iter()
                                .filter_map(|v| v.as_str())
                                .collect::<Vec<_>>()
                                .join(", "))
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| "CPU x264".into())
                    )
                } else {
                    "FFmpeg not found on PATH — install Gyan.FFmpeg via App Center → Installer to enable batch remux/proxy/loudness jobs.".into()
                };
                Ok(CreatorResponse {
                    ok: true,
                    message: msg,
                    data: info,
                })
            }
            CreatorAction::RunFfmpegJob {
                preset,
                input_path,
                fps,
            } => {
                let res = run_ffmpeg_job(&preset, &input_path, fps)?;
                Ok(CreatorResponse {
                    ok: true,
                    message: res["message"]
                        .as_str()
                        .unwrap_or("FFmpeg job completed.")
                        .to_owned(),
                    data: res,
                })
            }
        }
    }
}

// =============================================================================
// Phase 1: Win32 WASAPI Audio Guard, Per-App Session Mixer & Mic Peak Meter
// =============================================================================

fn collect_audio_snapshot(cfg: &CreatorConfig) -> Result<serde_json::Value, String> {
    let _com = devices::ComApartment::enter();
    let enumerator: IMMDeviceEnumerator = unsafe {
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| format!("WASAPI enumerator unavailable: {e}"))?
    };

    let outputs = enum_flow_endpoints(&enumerator, eRender);
    let inputs = enum_flow_endpoints(&enumerator, eCapture);
    let sessions = enum_audio_sessions(&enumerator);

    let def_out = outputs
        .iter()
        .find(|e| e["default"].as_bool().unwrap_or(false));
    let def_in = inputs
        .iter()
        .find(|e| e["default"].as_bool().unwrap_or(false));

    let out_hz = def_out
        .and_then(|e| e["sampleRateHz"].as_u64())
        .unwrap_or(0);
    let in_hz = def_in.and_then(|e| e["sampleRateHz"].as_u64()).unwrap_or(0);
    let sample_rate_mismatch = out_hz > 0 && in_hz > 0 && out_hz != in_hz;

    let mic_drift = !cfg.preferred_mic_id.is_empty()
        && def_in.and_then(|e| e["id"].as_str()) != Some(cfg.preferred_mic_id.as_str());
    let output_drift = !cfg.preferred_output_id.is_empty()
        && def_out.and_then(|e| e["id"].as_str()) != Some(cfg.preferred_output_id.as_str());

    Ok(serde_json::json!({
        "outputs": outputs,
        "inputs": inputs,
        "sessions": sessions,
        "preferredMicId": cfg.preferred_mic_id,
        "preferredOutputId": cfg.preferred_output_id,
        "micDrift": mic_drift,
        "outputDrift": output_drift,
        "defaultOutputHz": out_hz,
        "defaultInputHz": in_hz,
        "sampleRateMismatch": sample_rate_mismatch,
    }))
}

fn enum_flow_endpoints(
    enumerator: &IMMDeviceEnumerator,
    flow: EDataFlow,
) -> Vec<serde_json::Value> {
    let default_id = unsafe { enumerator.GetDefaultAudioEndpoint(flow, eMultimedia).ok() }
        .and_then(|d| endpoint_id(&d));
    let Ok(col) = (unsafe { enumerator.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) }) else {
        return Vec::new();
    };
    let count = unsafe { col.GetCount().unwrap_or(0) };
    let mut list = Vec::new();
    for i in 0..count {
        let Ok(dev) = (unsafe { col.Item(i) }) else {
            continue;
        };
        let Some(id) = endpoint_id(&dev) else {
            continue;
        };
        let name = endpoint_name(&dev).unwrap_or_else(|| "Audio Device".into());
        let is_default = default_id.as_deref() == Some(id.as_str());

        let (volume_pct, muted) = unsafe {
            dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)
                .map(|ep| {
                    let v = ep.GetMasterVolumeLevelScalar().unwrap_or(1.0);
                    let m = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                    (((v * 100.0).round() as u32).min(100), m)
                })
                .unwrap_or((100, false))
        };

        let peak = unsafe {
            dev.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None)
                .and_then(|m| m.GetPeakValue())
                .unwrap_or(0.0)
                .clamp(0.0, 1.0)
        };

        let (sample_rate, channels) = unsafe {
            dev.Activate::<IAudioClient>(CLSCTX_ALL, None)
                .and_then(|ac| ac.GetMixFormat())
                .map(|fmt_ptr| {
                    let sr = (*fmt_ptr).nSamplesPerSec;
                    let ch = (*fmt_ptr).nChannels;
                    CoTaskMemFree(Some(fmt_ptr.cast()));
                    (sr, ch)
                })
                .unwrap_or((0, 0))
        };

        list.push(serde_json::json!({
            "id": id,
            "name": name,
            "default": is_default,
            "volumePct": volume_pct,
            "muted": muted,
            "peak": (peak * 1000.0).round() / 1000.0,
            "sampleRateHz": sample_rate,
            "channels": channels,
        }));
    }
    list.sort_by_key(|e| !e["default"].as_bool().unwrap_or(false));
    list
}

fn enum_audio_sessions(enumerator: &IMMDeviceEnumerator) -> Vec<serde_json::Value> {
    let Ok(def_dev) = (unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia) }) else {
        return Vec::new();
    };
    let Ok(mgr) = (unsafe { def_dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) }) else {
        return Vec::new();
    };
    let Ok(ses_enum) = (unsafe { mgr.GetSessionEnumerator() }) else {
        return Vec::new();
    };
    let count = unsafe { ses_enum.GetCount().unwrap_or(0) };

    let mut sys = System::new();
    sys.refresh_processes(ProcessesToUpdate::All, true);
    let mut pid_names: HashMap<u32, String> = HashMap::new();
    for (pid, proc_info) in sys.processes() {
        pid_names.insert(
            pid.as_u32(),
            proc_info.name().to_string_lossy().into_owned(),
        );
    }

    let mut seen = HashMap::<u32, serde_json::Value>::new();
    for i in 0..count {
        let Ok(ctrl) = (unsafe { ses_enum.GetSession(i) }) else {
            continue;
        };
        let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
            continue;
        };
        let pid = unsafe { ctrl2.GetProcessId().unwrap_or(0) };
        if pid == 0 {
            continue;
        }
        let Ok(vol) = ctrl.cast::<ISimpleAudioVolume>() else {
            continue;
        };
        let level = unsafe { vol.GetMasterVolume().unwrap_or(1.0) };
        let muted = unsafe { vol.GetMute().map(|b| b.as_bool()).unwrap_or(false) };
        let disp = unsafe {
            ctrl2
                .GetDisplayName()
                .ok()
                .and_then(|pw| {
                    let s = pw.to_string().ok();
                    CoTaskMemFree(Some(pw.as_ptr().cast()));
                    s
                })
                .unwrap_or_default()
        };
        let proc_name = pid_names
            .get(&pid)
            .cloned()
            .unwrap_or_else(|| format!("PID {pid}"));
        let label = if !disp.is_empty() && !disp.starts_with('@') {
            disp
        } else {
            proc_name.trim_end_matches(".exe").to_owned()
        };
        seen.entry(pid).or_insert_with(|| {
            serde_json::json!({
                "pid": pid,
                "process": proc_name,
                "label": label,
                "volumePct": ((level * 100.0).round() as u32).min(100),
                "muted": muted,
            })
        });
    }
    let mut out: Vec<serde_json::Value> = seen.into_values().collect();
    out.sort_by(|a, b| {
        a["label"]
            .as_str()
            .unwrap_or("")
            .to_ascii_lowercase()
            .cmp(&b["label"].as_str().unwrap_or("").to_ascii_lowercase())
    });
    out
}

fn find_endpoint(enumerator: &IMMDeviceEnumerator, id: &str) -> Result<IMMDevice, String> {
    let wide: Vec<u16> = OsStr::new(id).encode_wide().chain(Some(0)).collect();
    unsafe {
        enumerator
            .GetDevice(windows::core::PCWSTR(wide.as_ptr()))
            .map_err(|e| format!("Audio endpoint not found: {e}"))
    }
}

fn set_wasapi_endpoint_mute(id: &str, muted: bool) -> Result<(), String> {
    let _com = devices::ComApartment::enter();
    let enumerator: IMMDeviceEnumerator = unsafe {
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| format!("WASAPI error: {e}"))?
    };
    let dev = find_endpoint(&enumerator, id)?;
    unsafe {
        let ep = dev
            .Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)
            .map_err(|e| format!("Cannot control audio mute: {e}"))?;
        ep.SetMute(muted, std::ptr::null())
            .map_err(|e| format!("SetMute failed: {e}"))
    }
}

fn set_wasapi_endpoint_volume(id: &str, volume_pct: u8) -> Result<(), String> {
    let _com = devices::ComApartment::enter();
    let enumerator: IMMDeviceEnumerator = unsafe {
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| format!("WASAPI error: {e}"))?
    };
    let dev = find_endpoint(&enumerator, id)?;
    let scalar = (volume_pct.min(100) as f32) / 100.0;
    unsafe {
        let ep = dev
            .Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)
            .map_err(|e| format!("Cannot control audio volume: {e}"))?;
        ep.SetMasterVolumeLevelScalar(scalar, std::ptr::null())
            .map_err(|e| format!("SetMasterVolume failed: {e}"))
    }
}

fn toggle_default_mic_mute() -> Result<bool, String> {
    let _com = devices::ComApartment::enter();
    let enumerator: IMMDeviceEnumerator = unsafe {
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| format!("WASAPI error: {e}"))?
    };
    let mic = unsafe {
        enumerator
            .GetDefaultAudioEndpoint(eCapture, eMultimedia)
            .map_err(|e| format!("No active default microphone found: {e}"))?
    };
    unsafe {
        let ep = mic
            .Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)
            .map_err(|e| format!("Cannot access mic mute control: {e}"))?;
        let cur = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
        let next = !cur;
        ep.SetMute(next, std::ptr::null())
            .map_err(|e| format!("Failed toggling mic mute: {e}"))?;
        Ok(next)
    }
}

fn set_wasapi_app_session(
    target_pid: u32,
    volume_pct: Option<u8>,
    muted: Option<bool>,
) -> Result<(), String> {
    let _com = devices::ComApartment::enter();
    let enumerator: IMMDeviceEnumerator = unsafe {
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| format!("WASAPI error: {e}"))?
    };
    let def_dev = unsafe {
        enumerator
            .GetDefaultAudioEndpoint(eRender, eMultimedia)
            .map_err(|e| format!("No default playback endpoint: {e}"))?
    };
    let mgr = unsafe {
        def_dev
            .Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)
            .map_err(|e| format!("Session manager error: {e}"))?
    };
    let ses_enum = unsafe {
        mgr.GetSessionEnumerator()
            .map_err(|e| format!("Session enumerator error: {e}"))?
    };
    let count = unsafe { ses_enum.GetCount().unwrap_or(0) };
    let mut updated = 0usize;
    for i in 0..count {
        let Ok(ctrl) = (unsafe { ses_enum.GetSession(i) }) else {
            continue;
        };
        let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
            continue;
        };
        if unsafe { ctrl2.GetProcessId().unwrap_or(0) } != target_pid {
            continue;
        }
        if let Ok(vol) = ctrl.cast::<ISimpleAudioVolume>() {
            if let Some(pct) = volume_pct {
                let _ =
                    unsafe { vol.SetMasterVolume((pct.min(100) as f32) / 100.0, std::ptr::null()) };
            }
            if let Some(m) = muted {
                let _ = unsafe { vol.SetMute(m, std::ptr::null()) };
            }
            updated += 1;
        }
    }
    if updated == 0 {
        return Err(format!(
            "No active audio session found for PID {target_pid}."
        ));
    }
    Ok(())
}

fn endpoint_id(dev: &IMMDevice) -> Option<String> {
    unsafe {
        let raw = dev.GetId().ok()?;
        let id = raw.to_string().ok();
        CoTaskMemFree(Some(raw.as_ptr().cast()));
        id
    }
}

fn endpoint_name(dev: &IMMDevice) -> Option<String> {
    unsafe {
        let store = dev.OpenPropertyStore(STGM_READ).ok()?;
        let mut val = store.GetValue(&PKEY_Device_FriendlyName).ok()?;
        let res = PropVariantToStringAlloc(&val);
        let _ = PropVariantClear(&mut val);
        let txt = res.ok()?;
        let name = txt.to_string().ok();
        CoTaskMemFree(Some(txt.as_ptr().cast()));
        name
    }
}

// =============================================================================
// Phase 1: USB xHCI Controller Topology & USB Selective Suspend
// =============================================================================

fn read_usb_selective_suspend() -> Option<bool> {
    unsafe {
        let mut scheme_ptr: *mut windows_sys::core::GUID = std::ptr::null_mut();
        if PowerGetActiveScheme(std::ptr::null_mut(), &mut scheme_ptr) != ERROR_SUCCESS
            || scheme_ptr.is_null()
        {
            return None;
        }
        let mut val: u32 = 0;
        let rc = PowerReadACValueIndex(
            std::ptr::null_mut(),
            scheme_ptr,
            &GUID_USB_SUBGROUP,
            &GUID_USB_SELECTIVE_SUSPEND,
            &mut val,
        );
        windows_sys::Win32::Foundation::LocalFree(scheme_ptr.cast());
        if rc == ERROR_SUCCESS {
            Some(val != 0)
        } else {
            None
        }
    }
}

fn set_usb_selective_suspend(enabled: bool) -> Result<(), String> {
    unsafe {
        let mut scheme_ptr: *mut windows_sys::core::GUID = std::ptr::null_mut();
        if PowerGetActiveScheme(std::ptr::null_mut(), &mut scheme_ptr) != ERROR_SUCCESS
            || scheme_ptr.is_null()
        {
            return Err("Could not read active Windows power scheme.".into());
        }
        let val: u32 = if enabled { 1 } else { 0 };
        let rc = PowerWriteACValueIndex(
            std::ptr::null_mut(),
            scheme_ptr,
            &GUID_USB_SUBGROUP,
            &GUID_USB_SELECTIVE_SUSPEND,
            val,
        );
        if rc == ERROR_SUCCESS {
            let _ = PowerSetActiveScheme(std::ptr::null_mut(), scheme_ptr);
        }
        windows_sys::Win32::Foundation::LocalFree(scheme_ptr.cast());
        if rc == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(format!("PowerWriteACValueIndex failed (code {rc})."))
        }
    }
}

fn collect_usb_controller_map() -> serde_json::Value {
    let mut controllers: BTreeMap<String, (String, Vec<serde_json::Value>)> = BTreeMap::new();
    let mut pci_names: HashMap<String, String> = HashMap::new();

    unsafe {
        let hdev = SetupDiGetClassDevsW(
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null_mut(),
            DIGCF_PRESENT | DIGCF_ALLCLASSES,
        );
        if hdev != -1 && hdev != 0 {
            let mut idx = 0u32;
            let mut dev_list: Vec<(u32, String, String, String)> = Vec::new();
            loop {
                let mut info: SP_DEVINFO_DATA = std::mem::zeroed();
                info.cbSize = std::mem::size_of::<SP_DEVINFO_DATA>() as u32;
                if SetupDiEnumDeviceInfo(hdev, idx, &mut info) == 0 {
                    break;
                }
                idx += 1;
                let inst_id = get_device_instance_id(hdev, &mut info);
                let name = get_dev_reg_str(hdev, &mut info, SPDRP_FRIENDLYNAME)
                    .filter(|s| !s.is_empty())
                    .or_else(|| get_dev_reg_str(hdev, &mut info, SPDRP_DEVICEDESC))
                    .unwrap_or_default();
                let class = get_dev_reg_str(hdev, &mut info, SPDRP_CLASS).unwrap_or_default();
                if inst_id.starts_with("PCI\\") && class.eq_ignore_ascii_case("USB") {
                    pci_names.insert(inst_id.clone(), name.clone());
                    controllers
                        .entry(inst_id)
                        .or_insert_with(|| (name, Vec::new()));
                } else if inst_id.starts_with("USB\\") {
                    dev_list.push((info.DevInst, inst_id, name, class));
                }
            }
            SetupDiDestroyDeviceInfoList(hdev);

            for (dev_inst, inst_id, name, class) in dev_list {
                let nl = name.to_ascii_lowercase();
                if nl.contains("root hub")
                    || nl.contains("composite device")
                    || nl.contains("generic usb hub")
                {
                    continue;
                }
                // Walk parents to find root PCI USB Host Controller
                let mut cur = dev_inst;
                let mut parent_pci = String::new();
                for _ in 0..10 {
                    let mut p: u32 = 0;
                    if CM_Get_Parent(&mut p, cur, 0) != CR_SUCCESS {
                        break;
                    }
                    let mut buf = [0u16; 260];
                    if CM_Get_Device_IDW(p, buf.as_mut_ptr(), buf.len() as u32, 0) == CR_SUCCESS {
                        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                        let pid_str = String::from_utf16_lossy(&buf[..len]);
                        if pid_str.starts_with("PCI\\") {
                            parent_pci = pid_str;
                            break;
                        }
                    }
                    cur = p;
                }
                if parent_pci.is_empty() {
                    parent_pci = "USB-ROOT".into();
                }
                let (category, heavy) = classify_creator_usb(&name, &class);
                let ctrl_name = pci_names
                    .get(&parent_pci)
                    .cloned()
                    .unwrap_or_else(|| parent_pci.clone());
                controllers
                    .entry(parent_pci)
                    .or_insert_with(|| (ctrl_name, Vec::new()))
                    .1
                    .push(serde_json::json!({
                        "name": name,
                        "class": class,
                        "category": category,
                        "heavy": heavy,
                        "instanceId": inst_id,
                    }));
            }
        }
    }

    let mut out_ctrls = Vec::new();
    let mut crowded = 0usize;
    for (id, (name, devs)) in controllers {
        let heavy_cnt = devs
            .iter()
            .filter(|d| d["heavy"].as_bool().unwrap_or(false))
            .count();
        let warning = heavy_cnt >= 2;
        if warning {
            crowded += 1;
        }
        out_ctrls.push(serde_json::json!({
            "id": id,
            "name": name,
            "deviceCount": devs.len(),
            "heavyCount": heavy_cnt,
            "crowded": warning,
            "devices": devs,
        }));
    }
    let selective_suspend = read_usb_selective_suspend();
    let summary = if crowded > 0 {
        format!(
            "Mapped {} USB Host Controller(s): {crowded} controller(s) have 2+ high-bandwidth capture/camera/audio devices sharing the same bus.",
            out_ctrls.len()
        )
    } else {
        format!(
            "Mapped {} USB Host Controller(s): bandwidth distribution looks clean.",
            out_ctrls.len()
        )
    };
    serde_json::json!({
        "summary": summary,
        "usbSelectiveSuspend": selective_suspend,
        "crowdedControllers": crowded,
        "controllers": out_ctrls,
    })
}

fn classify_creator_usb(name: &str, class: &str) -> (&'static str, bool) {
    let n = name.to_ascii_lowercase();
    let c = class.to_ascii_lowercase();
    if n.contains("stream deck") || n.contains("loupedeck") {
        return ("Control Deck", false);
    }
    if n.contains("cam link")
        || n.contains("capture")
        || n.contains("avermedia")
        || n.contains("hd60")
        || n.contains("4k x")
        || n.contains("4k60")
    {
        return ("Capture Card", true);
    }
    if c == "camera"
        || c == "image"
        || n.contains("webcam")
        || n.contains("brio")
        || n.contains("facecam")
        || n.contains("camera")
    {
        return ("Camera / Webcam", true);
    }
    if c == "media"
        || c == "audioendpoint"
        || n.contains("microphone")
        || n.contains("wave")
        || n.contains("scarlett")
        || n.contains("goxlr")
        || n.contains("rode")
        || n.contains("shure")
        || n.contains("yeti")
        || n.contains("audio")
        || n.contains("dac")
    {
        return ("Audio / Mic", true);
    }
    if n.contains("elgato") {
        return ("Capture Card", true);
    }
    ("Peripheral", false)
}

unsafe fn get_device_instance_id(hdev: isize, info: &mut SP_DEVINFO_DATA) -> String {
    let mut buf = [0u16; 260];
    if unsafe {
        SetupDiGetDeviceInstanceIdW(
            hdev,
            info,
            buf.as_mut_ptr(),
            buf.len() as u32,
            std::ptr::null_mut(),
        )
    } != 0
    {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..len])
    } else {
        String::new()
    }
}

unsafe fn get_dev_reg_str(hdev: isize, info: &mut SP_DEVINFO_DATA, prop: u32) -> Option<String> {
    let mut buf = [0u16; 260];
    let mut reg_type = 0u32;
    let ok = unsafe {
        SetupDiGetDeviceRegistryPropertyW(
            hdev,
            info,
            prop,
            &mut reg_type,
            buf.as_mut_ptr().cast(),
            (buf.len() * 2) as u32,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..len]))
}

// =============================================================================
// Phase 1: Go-Live / Pre-Record Readiness Check
// =============================================================================

fn run_readiness_check(cfg: &CreatorConfig) -> serde_json::Value {
    let mut checks: Vec<serde_json::Value> = Vec::new();

    // 1. Audio & Mic Check + Sample Rate Parity
    match collect_audio_snapshot(cfg) {
        Ok(audio) => {
            let def_in = audio["inputs"]
                .as_array()
                .and_then(|a| a.iter().find(|e| e["default"].as_bool().unwrap_or(false)));
            if let Some(mic) = def_in {
                let muted = mic["muted"].as_bool().unwrap_or(false);
                let name = mic["name"].as_str().unwrap_or("Microphone");
                let vol = mic["volumePct"].as_u64().unwrap_or(0);
                let (status, detail) = if muted {
                    (
                        "crit",
                        format!("Default mic '{name}' is MUTED! Unmute before going live."),
                    )
                } else if vol < 25 {
                    (
                        "warn",
                        format!("Default mic '{name}' is at low gain ({vol}%)."),
                    )
                } else {
                    ("ok", format!("Active mic: {name} ({vol}% · unmuted)."))
                };
                checks.push(serde_json::json!({ "id": "mic", "title": "Microphone Ready", "status": status, "detail": detail }));
            } else {
                checks.push(serde_json::json!({ "id": "mic", "title": "Microphone Ready", "status": "crit", "detail": "No active Windows default recording microphone detected." }));
            }

            let out_hz = audio["defaultOutputHz"].as_u64().unwrap_or(0);
            let in_hz = audio["defaultInputHz"].as_u64().unwrap_or(0);
            if audio["sampleRateMismatch"].as_bool().unwrap_or(false) {
                checks.push(serde_json::json!({
                    "id": "samplerate",
                    "title": "Audio Sample-Rate Parity",
                    "status": "warn",
                    "detail": format!("Mismatch detected: Output is {out_hz} Hz while Mic is {in_hz} Hz. Lock both to 48000 Hz in Windows Sound Settings + OBS to prevent lip-sync drift.")
                }));
            } else {
                checks.push(serde_json::json!({
                    "id": "samplerate",
                    "title": "Audio Sample-Rate Parity",
                    "status": "ok",
                    "detail": format!("Playback ({out_hz} Hz) & Mic ({in_hz} Hz) sample rates match cleanly.")
                }));
            }

            if audio["micDrift"].as_bool().unwrap_or(false)
                || audio["outputDrift"].as_bool().unwrap_or(false)
            {
                checks.push(serde_json::json!({
                    "id": "devlock",
                    "title": "Preferred Audio Lock",
                    "status": "warn",
                    "detail": "Windows switched your default Mic or Headset away from your locked device. Click 'Restore Locked Audio' in the Audio Guard tab."
                }));
            }
        }
        Err(e) => {
            checks.push(serde_json::json!({ "id": "mic", "title": "Audio Subsystem", "status": "warn", "detail": e }));
        }
    }

    // 2. Recording Drive Runway & Cloud-Sync Guard
    let rec_dir = cfg.recording_dir.trim();
    if let Some((free_bytes, total_bytes)) = disk_free_space(rec_dir) {
        let free_gib = free_bytes as f64 / 1_073_741_824.0;
        let gb_per_hr = (cfg.target_bitrate_mbps * 3600.0) / 8000.0;
        let hours_left = if gb_per_hr > 0.0 {
            free_gib / gb_per_hr
        } else {
            0.0
        };
        let in_cloud = rec_dir.to_ascii_lowercase().contains("onedrive")
            || rec_dir.to_ascii_lowercase().contains("dropbox")
            || rec_dir.to_ascii_lowercase().contains("google drive");
        let (status, detail) = if in_cloud {
            (
                "warn",
                format!(
                    "Recording folder '{rec_dir}' appears to be inside a cloud-sync folder (OneDrive/Dropbox) — cloud locks can interrupt OBS recordings! ({free_gib:.1} GiB free ≈ {hours_left:.1}h at {:.0} Mbps)",
                    cfg.target_bitrate_mbps
                ),
            )
        } else if hours_left < 1.0 {
            (
                "crit",
                format!(
                    "Low recording runway: {free_gib:.1} GiB free of {:.0} GiB ≈ {:.0} min left at {:.0} Mbps!",
                    total_bytes as f64 / 1_073_741_824.0,
                    hours_left * 60.0,
                    cfg.target_bitrate_mbps
                ),
            )
        } else if hours_left < 3.0 {
            (
                "warn",
                format!(
                    "{free_gib:.1} GiB free ≈ {hours_left:.1} hrs remaining at {:.0} Mbps ({gb_per_hr:.1} GB/hr).",
                    cfg.target_bitrate_mbps
                ),
            )
        } else {
            (
                "ok",
                format!(
                    "{free_gib:.1} GiB free ≈ {hours_left:.1} hrs runway at {:.0} Mbps ({gb_per_hr:.1} GB/hr).",
                    cfg.target_bitrate_mbps
                ),
            )
        };
        checks.push(serde_json::json!({
            "id": "storage",
            "title": "Recording Drive Runway",
            "status": status,
            "detail": detail,
            "freeGiB": (free_gib * 10.0).round() / 10.0,
            "hoursLeft": (hours_left * 10.0).round() / 10.0,
        }));
    } else {
        checks.push(serde_json::json!({
            "id": "storage",
            "title": "Recording Drive Runway",
            "status": "warn",
            "detail": "Set a valid local recording folder to monitor remaining recording hours."
        }));
    }

    // 3. USB Selective Suspend Check
    match read_usb_selective_suspend() {
        Some(true) => checks.push(serde_json::json!({
            "id": "usbsuspend",
            "title": "USB Selective Suspend",
            "status": "warn",
            "detail": "Enabled on current power plan — Windows may power-cycle USB capture cards or XLR audio interfaces mid-stream. Disable with 1 click below."
        })),
        Some(false) => checks.push(serde_json::json!({
            "id": "usbsuspend",
            "title": "USB Selective Suspend",
            "status": "ok",
            "detail": "Disabled on active power plan — USB capture cards & audio interfaces stay powered continuously."
        })),
        None => {}
    }

    // 4. Network Connection Check (Ethernet vs Wi-Fi)
    let wifi_scan = crate::wifi_analyzer::scan(false);
    if let Some(active_wifi) = wifi_scan.active {
        checks.push(serde_json::json!({
            "id": "network",
            "title": "Broadcast Network Link",
            "status": if active_wifi.rssi_dbm >= -60 { "warn" } else { "crit" },
            "detail": format!("Wi-Fi active ('{}', {} dBm) — wired Ethernet is strongly recommended for jitter-free streaming.", active_wifi.ssid, active_wifi.rssi_dbm)
        }));
    } else {
        checks.push(serde_json::json!({
            "id": "network",
            "title": "Broadcast Network Link",
            "status": "ok",
            "detail": "No active Wi-Fi link detected (wired Ethernet primary)."
        }));
    }

    let crits = checks.iter().filter(|c| c["status"] == "crit").count();
    let warns = checks.iter().filter(|c| c["status"] == "warn").count();
    let overall = if crits > 0 {
        "crit"
    } else if warns > 0 {
        "warn"
    } else {
        "ok"
    };
    let summary = if crits > 0 {
        format!("Readiness Check: {crits} critical issue(s) and {warns} warning(s) found.")
    } else if warns > 0 {
        format!("Readiness Check: Ready with {warns} advisory warning(s).")
    } else {
        "Readiness Check: All systems green — ready to record or go live!".into()
    };

    serde_json::json!({
        "overall": overall,
        "summary": summary,
        "checks": checks,
    })
}

fn disk_free_space(path: &str) -> Option<(u64, u64)> {
    if path.is_empty() {
        return None;
    }
    let p = Path::new(path);
    let probe = if p.exists() {
        p.to_path_buf()
    } else {
        p.ancestors().find(|a| a.exists())?.to_path_buf()
    };
    let wide: Vec<u16> = probe.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut avail = 0u64;
    let mut total = 0u64;
    let mut free = 0u64;
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut avail, &mut total, &mut free) };
    (ok != 0).then_some((avail, total))
}

// =============================================================================
// Phase 2: Studio Lighting Hub (Elgato Key Light + WLED local LAN APIs)
// =============================================================================

fn validate_lan_host(host: &str) -> Result<&str, String> {
    let clean = host.trim();
    if clean.is_empty()
        || clean.starts_with('-')
        || !clean
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':'))
    {
        return Err("Invalid studio light IP or hostname.".into());
    }
    Ok(clean)
}

pub fn kelvin_to_elgato_mired(kelvin: u32) -> u32 {
    let k = kelvin.clamp(2900, 7000);
    (1_000_000 / k).clamp(143, 344)
}

pub fn elgato_mired_to_kelvin(mired: u32) -> u32 {
    let m = mired.clamp(143, 344);
    ((1_000_000 / m) / 50) * 50
}

fn parse_hex_rgb(hex: &str) -> [u8; 3] {
    let h = hex.trim().trim_start_matches('#');
    if h.len() == 6
        && let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&h[0..2], 16),
            u8::from_str_radix(&h[2..4], 16),
            u8::from_str_radix(&h[4..6], 16),
        )
    {
        return [r, g, b];
    }
    [255, 255, 255]
}

fn poll_studio_light(light: &mut StudioLight) -> Result<(), String> {
    if light.kind == "wled" {
        let url = format!("http://{}:{}/json/state", light.host, light.port);
        let resp = secrets::http_request("GET", &url, &[], None, 2500, true, 32 * 1024)?;
        if !(200..300).contains(&resp.status) {
            return Err(format!("WLED HTTP {}", resp.status));
        }
        let val: serde_json::Value =
            serde_json::from_slice(&resp.body).map_err(|e| e.to_string())?;
        light.on = val.get("on").and_then(|v| v.as_bool()).unwrap_or(false);
        let bri = val.get("bri").and_then(|v| v.as_u64()).unwrap_or(128);
        light.brightness = ((bri * 100) / 255).min(100) as u8;
    } else {
        let url = format!("http://{}:{}/elgato/lights", light.host, light.port);
        let resp = secrets::http_request("GET", &url, &[], None, 2500, true, 16 * 1024)?;
        if !(200..300).contains(&resp.status) {
            return Err(format!("Elgato Key Light HTTP {}", resp.status));
        }
        let val: serde_json::Value =
            serde_json::from_slice(&resp.body).map_err(|e| e.to_string())?;
        if let Some(first) = val
            .get("lights")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
        {
            light.on = first.get("on").and_then(|v| v.as_u64()).unwrap_or(0) != 0;
            light.brightness = first
                .get("brightness")
                .and_then(|v| v.as_u64())
                .unwrap_or(light.brightness as u64)
                .min(100) as u8;
            if let Some(temp) = first.get("temperature").and_then(|v| v.as_u64()) {
                light.kelvin = elgato_mired_to_kelvin(temp as u32);
            }
        }
    }
    Ok(())
}

fn control_studio_light(
    light: &StudioLight,
    on: bool,
    brightness: Option<u8>,
    kelvin: Option<u32>,
    color_hex: Option<&str>,
) -> Result<(), String> {
    let bri = brightness.unwrap_or(light.brightness).min(100);
    if light.kind == "wled" {
        let url = format!("http://{}:{}/json/state", light.host, light.port);
        let mut body = serde_json::json!({
            "on": on,
            "bri": ((u32::from(bri) * 255) / 100).min(255),
        });
        if let Some(hex) = color_hex
            && !hex.trim().is_empty()
            && let Some(m) = body.as_object_mut()
        {
            let rgb = parse_hex_rgb(hex);
            m.insert("seg".into(), serde_json::json!([{ "col": [rgb] }]));
        }
        let payload = serde_json::to_vec(&body).map_err(|e| e.to_string())?;
        let resp = secrets::http_request(
            "POST",
            &url,
            &[("Content-Type", "application/json")],
            Some(&payload),
            3000,
            true,
            16 * 1024,
        )?;
        if !(200..300).contains(&resp.status) {
            return Err(format!("WLED returned HTTP {}", resp.status));
        }
    } else {
        let url = format!("http://{}:{}/elgato/lights", light.host, light.port);
        let mired = kelvin_to_elgato_mired(kelvin.unwrap_or(light.kelvin));
        let body = serde_json::json!({
            "numberOfLights": 1,
            "lights": [{
                "on": if on { 1 } else { 0 },
                "brightness": bri,
                "temperature": mired,
            }]
        });
        let payload = serde_json::to_vec(&body).map_err(|e| e.to_string())?;
        let resp = secrets::http_request(
            "PUT",
            &url,
            &[("Content-Type", "application/json")],
            Some(&payload),
            3000,
            true,
            16 * 1024,
        )?;
        if !(200..300).contains(&resp.status) {
            return Err(format!("Elgato Key Light returned HTTP {}", resp.status));
        }
    }
    Ok(())
}

// =============================================================================
// Phase 3: NLE Media Cache Cleaner & Optional FFmpeg Batch Pipeline
// =============================================================================

struct CacheTargetDef {
    id: &'static str,
    app: &'static str,
    label: &'static str,
    path: PathBuf,
}

fn nle_cache_targets(cfg: &CreatorConfig) -> Vec<CacheTargetDef> {
    let appdata = std::env::var("APPDATA").unwrap_or_default();
    let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let mut out = Vec::new();
    if !appdata.is_empty() {
        let adobe = PathBuf::from(&appdata).join("Adobe").join("Common");
        out.push(CacheTargetDef {
            id: "adobe_media_cache",
            app: "Adobe Premiere / AE",
            label: "Media Cache Files",
            path: adobe.join("Media Cache Files"),
        });
        out.push(CacheTargetDef {
            id: "adobe_media_db",
            app: "Adobe Premiere / AE",
            label: "Media Cache Index",
            path: adobe.join("Media Cache"),
        });
        out.push(CacheTargetDef {
            id: "adobe_peak_files",
            app: "Adobe Premiere / AE",
            label: "Audio Peak Files (.pek)",
            path: adobe.join("Peak Files"),
        });
        out.push(CacheTargetDef {
            id: "filmcraft_media_cache",
            app: "FilmCraft (Rust NLE)",
            label: "Media Cache & Render Previews",
            path: detect_filmcraft_cache_path(&appdata, &local),
        });
        out.push(CacheTargetDef {
            id: "filmcraft_logs",
            app: "FilmCraft (Rust NLE)",
            label: "Logs & Crash Reports",
            path: PathBuf::from(&appdata).join("FilmCraft").join("Logs"),
        });
        out.push(CacheTargetDef {
            id: "obs_logs",
            app: "OBS Studio",
            label: "Old OBS Logs & Crash Dumps",
            path: PathBuf::from(&appdata).join("obs-studio").join("logs"),
        });
    }
    if !local.is_empty() {
        out.push(CacheTargetDef {
            id: "resolve_cache",
            app: "DaVinci Resolve",
            label: "Default Render CacheClip",
            path: PathBuf::from(&local)
                .join("Blackmagic Design")
                .join("DaVinci Resolve")
                .join("CacheClip"),
        });
        out.push(CacheTargetDef {
            id: "capcut_cache",
            app: "CapCut Desktop",
            label: "CapCut Media Cache",
            path: PathBuf::from(&local)
                .join("CapCut")
                .join("User Data")
                .join("Cache"),
        });
    }
    if !cfg.resolve_cache_dir.trim().is_empty() {
        out.push(CacheTargetDef {
            id: "custom_scratch",
            app: "Custom NLE Scratch",
            label: "Configured Scratch / CacheClip",
            path: PathBuf::from(cfg.resolve_cache_dir.trim()),
        });
    }
    out
}

fn detect_filmcraft_cache_path(appdata: &str, local: &str) -> PathBuf {
    let prefs_path = PathBuf::from(appdata)
        .join("FilmCraft")
        .join("preferences.json");
    if let Ok(raw) = fs::read_to_string(&prefs_path)
        && let Some(custom) = parse_filmcraft_prefs_cache(&raw)
    {
        return PathBuf::from(custom);
    }
    let roaming_cache = PathBuf::from(appdata).join("FilmCraft").join("Media Cache");
    if roaming_cache.exists() || local.is_empty() {
        return roaming_cache;
    }
    let local_cache = PathBuf::from(local).join("FilmCraft").join("Media Cache");
    if local_cache.exists() {
        local_cache
    } else {
        roaming_cache
    }
}

fn parse_filmcraft_prefs_cache(raw: &str) -> Option<String> {
    let val: serde_json::Value = serde_json::from_str(raw).ok()?;
    for key in [
        "media_cache_path",
        "mediaCachePath",
        "media_cache_dir",
        "mediaCacheDir",
        "cache_path",
        "cache_dir",
    ] {
        if let Some(s) = val
            .get(key)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Some(s.to_owned());
        }
        if let Some(s) = val
            .get("media_cache")
            .or_else(|| val.get("storage"))
            .and_then(|sub| sub.get(key).or_else(|| sub.get("path")))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Some(s.to_owned());
        }
    }
    None
}

fn is_safe_cache_cleanup_path(canon: &Path, target_id: &str) -> bool {
    if canon.components().count() < 4 {
        return false;
    }
    if target_id == "filmcraft_media_cache" || target_id == "custom_scratch" {
        let lower = canon.to_string_lossy().to_ascii_lowercase();
        if !(lower.contains("cache")
            || lower.contains("scratch")
            || lower.contains("temp")
            || lower.contains("tmp")
            || lower.contains("filmcraft"))
        {
            return false;
        }
    }
    true
}

fn dir_stats(dir: &Path) -> (u64, u64) {
    if !dir.exists() {
        return (0, 0);
    }
    let mut files = 0u64;
    let mut bytes = 0u64;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let Ok(rd) = fs::read_dir(&cur) else {
            continue;
        };
        for entry in rd.flatten() {
            let Ok(meta) = fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push(entry.path());
            } else {
                files += 1;
                bytes = bytes.saturating_add(meta.len());
            }
        }
    }
    (files, bytes)
}

fn scan_nle_caches(cfg: &CreatorConfig) -> Vec<serde_json::Value> {
    nle_cache_targets(cfg)
        .into_iter()
        .map(|t| {
            let exists = t.path.exists();
            let (files, bytes) = if exists { dir_stats(&t.path) } else { (0, 0) };
            serde_json::json!({
                "id": t.id,
                "app": t.app,
                "label": t.label,
                "path": t.path.to_string_lossy(),
                "exists": exists,
                "files": files,
                "bytes": bytes,
            })
        })
        .collect()
}

fn clean_nle_cache(cfg: &CreatorConfig, target_id: &str) -> Result<(u64, u64, String), String> {
    let target = nle_cache_targets(cfg)
        .into_iter()
        .find(|t| t.id == target_id)
        .ok_or("Unknown cache target.")?;
    if !target.path.exists() {
        return Ok((0, 0, target.label.to_owned()));
    }
    // Safety guard: never allow cleaning a drive root, user profile root, or broad non-cache folder
    let canon = fs::canonicalize(&target.path)
        .map_err(|e| format!("Cannot resolve cache directory: {e}"))?;
    if !is_safe_cache_cleanup_path(&canon, target_id) {
        return Err(
            "Refused to clean a shallow or non-cache directory for safety (point Media Cache to a dedicated cache subfolder)."
                .into(),
        );
    }
    let mut removed = 0u64;
    let mut freed = 0u64;
    if let Ok(rd) = fs::read_dir(&canon) {
        for entry in rd.flatten() {
            let p = entry.path();
            let Ok(meta) = fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                let (f, b) = dir_stats(&p);
                if fs::remove_dir_all(&p).is_ok() {
                    removed += f;
                    freed = freed.saturating_add(b);
                }
            } else if fs::remove_file(&p).is_ok() {
                removed += 1;
                freed = freed.saturating_add(meta.len());
            }
        }
    }
    Ok((removed, freed, format!("{} — {}", target.app, target.label)))
}

fn detect_ffmpeg() -> serde_json::Value {
    let out = Command::new("ffmpeg")
        .arg("-version")
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    let Ok(o) = out else {
        return serde_json::json!({ "available": false, "version": "", "hwEncoders": [] });
    };
    if !o.status.success() {
        return serde_json::json!({ "available": false, "version": "", "hwEncoders": [] });
    }
    let ver = String::from_utf8_lossy(&o.stdout)
        .lines()
        .next()
        .unwrap_or("ffmpeg")
        .trim()
        .to_owned();
    let enc_out = Command::new("ffmpeg")
        .args(["-hide_banner", "-encoders"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()
        .map(|e| String::from_utf8_lossy(&e.stdout).into_owned())
        .unwrap_or_default();
    let mut hw = Vec::new();
    for candidate in ["h264_nvenc", "hevc_nvenc", "h264_amf", "h264_qsv"] {
        if enc_out.contains(candidate) {
            hw.push(candidate);
        }
    }
    serde_json::json!({
        "available": true,
        "version": ver,
        "hwEncoders": hw,
    })
}

fn run_ffmpeg_job(
    preset: &str,
    input_path: &str,
    fps: Option<u32>,
) -> Result<serde_json::Value, String> {
    let inp = PathBuf::from(input_path.trim());
    if !inp.is_file() {
        return Err("Select an existing video/audio file first.".into());
    }
    let parent = inp.parent().unwrap_or_else(|| Path::new("."));
    let stem = inp.file_stem().and_then(|s| s.to_str()).unwrap_or("output");
    let info = detect_ffmpeg();
    if !info["available"].as_bool().unwrap_or(false) {
        return Err(
            "FFmpeg is not installed on PATH. Install Gyan.FFmpeg from App Center → Installer."
                .into(),
        );
    }
    let hw_enc = info["hwEncoders"]
        .as_array()
        .and_then(|a| {
            a.iter()
                .filter_map(|v| v.as_str())
                .find(|s| *s == "h264_nvenc" || *s == "h264_amf" || *s == "h264_qsv")
        })
        .unwrap_or("libx264");

    let (out_path, args): (PathBuf, Vec<String>) = match preset.trim() {
        "remux_mp4" => {
            let out = parent.join(format!("{stem}_remux.mp4"));
            (
                out.clone(),
                vec![
                    "-y".into(),
                    "-i".into(),
                    inp.to_string_lossy().into_owned(),
                    "-c".into(),
                    "copy".into(),
                    "-movflags".into(),
                    "+faststart".into(),
                    out.to_string_lossy().into_owned(),
                ],
            )
        }
        "fix_vfr" => {
            let target_fps = fps.unwrap_or(60).clamp(24, 120);
            let out = parent.join(format!("{stem}_cfr{target_fps}.mp4"));
            (
                out.clone(),
                vec![
                    "-y".into(),
                    "-i".into(),
                    inp.to_string_lossy().into_owned(),
                    "-fps_mode".into(),
                    "cfr".into(),
                    "-r".into(),
                    target_fps.to_string(),
                    "-c:v".into(),
                    hw_enc.into(),
                    "-c:a".into(),
                    "aac".into(),
                    "-b:a".into(),
                    "192k".into(),
                    out.to_string_lossy().into_owned(),
                ],
            )
        }
        "proxy_720p" => {
            let proxy_dir = parent.join("Proxies");
            let _ = fs::create_dir_all(&proxy_dir);
            let out = proxy_dir.join(format!("{stem}_proxy720p.mp4"));
            (
                out.clone(),
                vec![
                    "-y".into(),
                    "-i".into(),
                    inp.to_string_lossy().into_owned(),
                    "-vf".into(),
                    "scale=-2:720".into(),
                    "-c:v".into(),
                    hw_enc.into(),
                    "-b:v".into(),
                    "4M".into(),
                    "-c:a".into(),
                    "aac".into(),
                    "-b:a".into(),
                    "128k".into(),
                    out.to_string_lossy().into_owned(),
                ],
            )
        }
        "normalize_youtube" => {
            let out = parent.join(format!("{stem}_yt_lufs14.mp4"));
            (
                out.clone(),
                vec![
                    "-y".into(),
                    "-i".into(),
                    inp.to_string_lossy().into_owned(),
                    "-c:v".into(),
                    "copy".into(),
                    "-af".into(),
                    "loudnorm=I=-14:TP=-1.5:LRA=11".into(),
                    "-c:a".into(),
                    "aac".into(),
                    "-b:a".into(),
                    "256k".into(),
                    out.to_string_lossy().into_owned(),
                ],
            )
        }
        _ => return Err(format!("Unknown FFmpeg preset '{preset}'.")),
    };

    let output = Command::new("ffmpeg")
        .args(&args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Failed launching ffmpeg: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let tail: String = stderr
            .lines()
            .rev()
            .take(4)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join(" | ");
        return Err(format!("FFmpeg failed: {tail}"));
    }
    Ok(serde_json::json!({
        "outputPath": out_path.to_string_lossy(),
        "encoder": hw_enc,
        "message": format!("FFmpeg '{preset}' complete → {}", out_path.file_name().unwrap_or_default().to_string_lossy()),
    }))
}

fn sanitize_filename(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ' ') {
                c
            } else {
                '_'
            }
        })
        .collect::<String>()
        .trim()
        .to_owned()
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_elgato_kelvin_and_mireds_accurately() {
        assert_eq!(kelvin_to_elgato_mired(7000), 143);
        assert_eq!(kelvin_to_elgato_mired(2900), 344);
        assert_eq!(kelvin_to_elgato_mired(5000), 200);
        assert_eq!(elgato_mired_to_kelvin(200), 5000);
    }

    #[test]
    fn classifies_creator_usb_devices_and_sanitizes_filenames() {
        assert_eq!(
            classify_creator_usb("Elgato Cam Link 4K", "Camera"),
            ("Capture Card", true)
        );
        assert_eq!(
            classify_creator_usb("Focusrite Scarlett 2i2", "MEDIA"),
            ("Audio / Mic", true)
        );
        assert_eq!(
            classify_creator_usb("Elgato Stream Deck MK.2", "HIDClass"),
            ("Control Deck", false)
        );
        assert_eq!(
            sanitize_filename("Ep 12: RTX 5090 / Test!"),
            "Ep 12_ RTX 5090 _ Test_"
        );
    }

    #[test]
    fn default_creator_config_includes_deck_buttons() {
        let cfg = CreatorConfig::default();
        assert!(cfg.deck_buttons.len() >= 6);
        assert!(cfg.target_bitrate_mbps > 0.0);
    }

    #[test]
    fn detects_filmcraft_custom_cache_and_guards_broad_paths() {
        let raw = r#"{ "media_cache_path": "D:\\Scratch\\FilmCraft Media Cache" }"#;
        assert_eq!(
            parse_filmcraft_prefs_cache(raw).as_deref(),
            Some(r"D:\Scratch\FilmCraft Media Cache")
        );
        assert!(is_safe_cache_cleanup_path(
            Path::new(r"C:\Users\Alice\AppData\Roaming\FilmCraft\Media Cache"),
            "filmcraft_media_cache"
        ));
        assert!(!is_safe_cache_cleanup_path(
            Path::new(r"C:\Users\Alice\Documents\Projects"),
            "filmcraft_media_cache"
        ));
        assert!(!is_safe_cache_cleanup_path(
            Path::new(r"D:\"),
            "custom_scratch"
        ));
    }
}
