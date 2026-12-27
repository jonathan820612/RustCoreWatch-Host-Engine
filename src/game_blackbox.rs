//! Game Performance Capture — Lightweight 90s Rolling Buffer & A/B Fix Compare (`v2.4.0`)
//!
//! Zero-idle overhead design:
//! - Remains completely passive (zero threads, zero ETW wakeups, zero disk writes) while disarmed.
//! - While armed, records compact 1 Hz samples (~90 s rolling ring buffer in RAM) fed by the
//!   existing fast telemetry worker + shared `hud_fps` DXGI/DWM collector.
//! - Persists to `game-blackbox.json` ONLY when the user stamps an incident, tags a fix/baseline,
//!   or deletes an entry.

use crate::hud_fps;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, VecDeque},
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const STORE_FILE: &str = "game-blackbox.json";
const MAX_RING_SAMPLES: usize = 90;
const MAX_SAVED_INCIDENTS: usize = 24;
const SAMPLE_MIN_GAP: Duration = Duration::from_millis(850);

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineSample {
    pub ts_ms: u64,
    pub fg_app: String,
    pub fg_pid: u32,
    pub fps: Option<f32>,
    pub frame_ms: Option<f32>,
    pub one_pct_low: Option<f32>,
    pub point_one_pct_low: Option<f32>,
    pub max_frame_ms: Option<f32>,
    pub stutter_count: u32,
    pub fps_source: String,
    pub cpu_pct: Option<f32>,
    pub cpu_mhz: Option<u64>,
    pub ram_pct: Option<f32>,
    pub commit_pct: Option<f32>,
    pub cpu_temp_c: Option<f32>,
    pub gpu_temp_c: Option<f32>,
    pub net_rx_kbps: f32,
    pub net_tx_kbps: f32,
    pub top_proc_name: String,
    pub top_proc_cpu_pct: f32,
    pub top_proc_ram_mb: u64,
    pub cpu_spike: bool,
    pub thermal_throttling: bool,
    pub power_throttling: bool,
    #[serde(default, skip_serializing)]
    pub frame_deltas_ms: Vec<f32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SessionMetrics {
    pub sample_count: usize,
    pub duration_secs: u64,
    pub dominant_app: String,
    pub dominant_pid: u32,
    pub fps_source: String,
    pub exact_frame_count: usize,
    pub dxgi_sample_count: usize,
    pub dwm_sample_count: usize,
    pub coverage_pct: u8,
    pub provenance_quality: String,
    pub avg_fps: Option<f32>,
    pub one_pct_low_fps: Option<f32>,
    pub point_one_pct_low_fps: Option<f32>,
    pub avg_frame_ms: Option<f32>,
    pub max_frame_ms: Option<f32>,
    pub frametime_variance_ms: Option<f32>,
    pub stutter_count: u32,
    pub peak_cpu_pct: Option<f32>,
    pub peak_ram_pct: Option<f32>,
    pub peak_cpu_temp_c: Option<f32>,
    pub peak_gpu_temp_c: Option<f32>,
    pub peak_net_kbps: f32,
    pub thermal_throttle_samples: usize,
    pub power_throttle_samples: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Suspect {
    pub id: String,
    pub severity: String,
    pub confidence: u8,
    pub title: String,
    pub evidence: String,
    pub next_step: String,
    pub drill_view: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagxClue {
    pub timestamp_ms: u64,
    pub provider: String,
    pub event_id: u16,
    pub severity: String,
    pub confidence: u8,
    pub summary: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct IncidentCapture {
    pub id: String,
    pub stamped_at_ms: u64,
    pub label: String,
    pub fix_tag: String,
    pub is_baseline: bool,
    pub trigger: String,
    pub metrics: SessionMetrics,
    pub suspects: Vec<Suspect>,
    pub recent_diagx_note: Option<String>,
    pub diagx_clues: Vec<DiagxClue>,
    pub samples: Vec<TimelineSample>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetricDelta {
    pub label: String,
    pub baseline: String,
    pub candidate: String,
    pub delta: String,
    pub improved: bool,
    pub regressed: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SessionComparison {
    pub baseline_id: String,
    pub baseline_label: String,
    pub candidate_id: String,
    pub candidate_label: String,
    pub fix_tag: String,
    pub verdict: String,
    pub summary: String,
    pub baseline_provenance: String,
    pub candidate_provenance: String,
    pub confidence_note: String,
    pub deltas: Vec<MetricDelta>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct PersistedStore {
    baseline_id: Option<String>,
    auto_stamp_hitch: Option<bool>,
    incidents: Vec<IncidentCapture>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlackboxStatus {
    pub armed: bool,
    pub auto_stamp_hitch: bool,
    pub hotkey_active: bool,
    pub hotkey_label: String,
    pub buffered_samples: usize,
    pub buffer_capacity: usize,
    pub live_fg_app: String,
    pub live_metrics: SessionMetrics,
    pub recent_samples: Vec<TimelineSample>,
    pub baseline_id: Option<String>,
    pub incidents: Vec<IncidentCapture>,
    pub last_comparison: Option<SessionComparison>,
}

struct InnerState {
    data_dir: Option<PathBuf>,
    ring: VecDeque<TimelineSample>,
    last_push: Option<Instant>,
    last_auto_stamp: Option<Instant>,
    auto_stamp_hitch: bool,
    hotkey_thread_id: u32,
    persisted: PersistedStore,
    last_comparison: Option<SessionComparison>,
}

pub struct BlackboxEngine {
    armed: AtomicBool,
    hotkey_active: AtomicBool,
    inner: Mutex<InnerState>,
}

pub fn foreground_process_info() -> (u32, String) {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
        },
        UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId},
    };
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return (0, "Desktop".into());
        }
        let mut pid = 0u32;
        let _ = GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 {
            return (0, "Desktop".into());
        }
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return (pid, format!("PID {pid}"));
        }
        let mut buf = [0u16; 260];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len) != 0;
        CloseHandle(handle);
        if ok && len > 0 {
            let full = String::from_utf16_lossy(&buf[..len as usize]);
            let name = full
                .rsplit(['\\', '/'])
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or(&full)
                .to_owned();
            (pid, name)
        } else {
            (pid, format!("PID {pid}"))
        }
    }
}

fn load_store(dir: Option<&Path>) -> PersistedStore {
    let Some(dir) = dir else {
        return PersistedStore::default();
    };
    let path = dir.join(STORE_FILE);
    let Ok(bytes) = fs::read(path) else {
        return PersistedStore::default();
    };
    if bytes.len() > 2 * 1024 * 1024 {
        return PersistedStore::default();
    }
    serde_json::from_slice(&bytes).unwrap_or_default()
}

fn save_store(dir: Option<&Path>, store: &PersistedStore) -> Result<(), String> {
    let Some(dir) = dir else {
        return Ok(());
    };
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let target = dir.join(STORE_FILE);
    let tmp = dir.join(format!("{STORE_FILE}.tmp"));
    let json = serde_json::to_vec_pretty(store).map_err(|e| e.to_string())?;
    let mut file = fs::File::create(&tmp).map_err(|e| e.to_string())?;
    file.write_all(&json).map_err(|e| e.to_string())?;
    file.sync_all().map_err(|e| e.to_string())?;
    drop(file);
    fs::rename(&tmp, &target).map_err(|e| e.to_string())?;
    Ok(())
}

fn stop_hotkey_thread_locked(st: &mut InnerState, hotkey_active: &AtomicBool) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT};
    if st.hotkey_thread_id != 0 {
        unsafe {
            let _ = PostThreadMessageW(st.hotkey_thread_id, WM_QUIT, 0, 0);
        }
        st.hotkey_thread_id = 0;
    }
    hotkey_active.store(false, Ordering::Release);
}

impl BlackboxEngine {
    pub fn open(data_dir: Option<&Path>) -> Self {
        let mut persisted = load_store(data_dir);
        if persisted.incidents.len() > MAX_SAVED_INCIDENTS {
            persisted.incidents.truncate(MAX_SAVED_INCIDENTS);
        }
        let auto_stamp = persisted.auto_stamp_hitch.unwrap_or(true);
        Self {
            armed: AtomicBool::new(false),
            hotkey_active: AtomicBool::new(false),
            inner: Mutex::new(InnerState {
                data_dir: data_dir.map(Path::to_path_buf),
                ring: VecDeque::with_capacity(MAX_RING_SAMPLES),
                last_push: None,
                last_auto_stamp: None,
                auto_stamp_hitch: auto_stamp,
                hotkey_thread_id: 0,
                persisted,
                last_comparison: None,
            }),
        }
    }

    pub fn is_armed(&self) -> bool {
        self.armed.load(Ordering::Acquire)
    }

    pub fn set_armed(&self, armed: bool) -> BlackboxStatus {
        self.armed.store(armed, Ordering::Release);
        hud_fps::set_blackbox_active(armed);
        if !armed {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            st.last_push = None;
            stop_hotkey_thread_locked(&mut st, &self.hotkey_active);
        }
        self.status()
    }

    pub fn set_auto_stamp(&self, enabled: bool) -> Result<BlackboxStatus, String> {
        {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            st.auto_stamp_hitch = enabled;
            st.persisted.auto_stamp_hitch = Some(enabled);
            save_store(st.data_dir.as_deref(), &st.persisted)?;
        }
        Ok(self.status())
    }

    pub fn stop(&self) {
        self.armed.store(false, Ordering::Release);
        hud_fps::set_blackbox_active(false);
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        stop_hotkey_thread_locked(&mut st, &self.hotkey_active);
    }

    /// Passive tick called from the existing fast telemetry worker ONLY while armed.
    /// Returns `Some(reason)` when auto-stamp detects a severe hitch/thermal event.
    pub fn record_tick(&self, sample: TimelineSample) -> Option<&'static str> {
        if !self.is_armed() {
            return None;
        }
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if let Some(prev) = st.last_push
            && now.duration_since(prev) < SAMPLE_MIN_GAP
        {
            return None;
        }
        st.last_push = Some(now);
        let reason = if sample.thermal_throttling {
            Some("Auto-Stamp (Thermal Throttle)")
        } else if sample.stutter_count >= 5 {
            Some("Auto-Stamp (Severe Stutter Spike)")
        } else if sample.max_frame_ms.is_some_and(|ms| ms >= 85.0) {
            Some("Auto-Stamp (Long Frame Hitch)")
        } else {
            None
        };
        if st.ring.len() >= MAX_RING_SAMPLES {
            st.ring.pop_front();
        }
        st.ring.push_back(sample);
        if st.auto_stamp_hitch
            && let Some(why) = reason
            && st.ring.len() >= 4
            && st
                .last_auto_stamp
                .is_none_or(|last| now.duration_since(last) >= Duration::from_secs(45))
        {
            st.last_auto_stamp = Some(now);
            return Some(why);
        }
        None
    }

    pub fn start_global_hotkey<F>(engine: &std::sync::Arc<Self>, on_trigger: F)
    where
        F: Fn() + Send + Sync + 'static,
    {
        use windows_sys::Win32::{
            System::Threading::GetCurrentThreadId,
            UI::{
                Input::KeyboardAndMouse::{
                    MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, UnregisterHotKey,
                },
                WindowsAndMessaging::{GetMessageW, MSG, WM_HOTKEY},
            },
        };
        const HOTKEY_ID: i32 = 0x4357;
        const VK_F9: u32 = 0x78;
        {
            let st = engine.inner.lock().unwrap_or_else(|e| e.into_inner());
            if st.hotkey_thread_id != 0 || !engine.is_armed() {
                return;
            }
        }
        let eng = engine.clone();
        let _ = std::thread::Builder::new()
            .name("corewatch-blackbox-hotkey".into())
            .spawn(move || unsafe {
                let tid = GetCurrentThreadId();
                if RegisterHotKey(
                    std::ptr::null_mut(),
                    HOTKEY_ID,
                    MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT,
                    VK_F9,
                ) == 0
                {
                    eng.hotkey_active.store(false, Ordering::Release);
                    return;
                }
                {
                    let mut st = eng.inner.lock().unwrap_or_else(|e| e.into_inner());
                    if !eng.is_armed() {
                        let _ = UnregisterHotKey(std::ptr::null_mut(), HOTKEY_ID);
                        return;
                    }
                    st.hotkey_thread_id = tid;
                }
                eng.hotkey_active.store(true, Ordering::Release);
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                    if msg.message == WM_HOTKEY
                        && msg.wParam == HOTKEY_ID as usize
                        && eng.is_armed()
                        && !crate::input_lab::is_keyboard_hotkey_lock_active()
                    {
                        on_trigger();
                    }
                }
                let _ = UnregisterHotKey(std::ptr::null_mut(), HOTKEY_ID);
                eng.hotkey_active.store(false, Ordering::Release);
                let mut st = eng.inner.lock().unwrap_or_else(|e| e.into_inner());
                if st.hotkey_thread_id == tid {
                    st.hotkey_thread_id = 0;
                }
            });
    }

    /// Force-pushes a test or synthetic sample cleanly (useful in unit tests).
    #[cfg(test)]
    pub fn push_sample_direct(&self, sample: TimelineSample) {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if st.ring.len() >= MAX_RING_SAMPLES {
            st.ring.pop_front();
        }
        st.ring.push_back(sample);
    }

    pub fn status(&self) -> BlackboxStatus {
        let st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let samples: Vec<TimelineSample> = st.ring.iter().cloned().collect();
        let live_metrics = compute_session_metrics(&samples);
        let live_fg_app = samples
            .last()
            .map(|s| s.fg_app.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Idle (Disarmed)".into());
        BlackboxStatus {
            armed: self.is_armed(),
            auto_stamp_hitch: st.auto_stamp_hitch,
            hotkey_active: self.hotkey_active.load(Ordering::Acquire),
            hotkey_label: "Ctrl+Shift+F9".into(),
            buffered_samples: samples.len(),
            buffer_capacity: MAX_RING_SAMPLES,
            live_fg_app,
            live_metrics,
            recent_samples: samples,
            baseline_id: st.persisted.baseline_id.clone(),
            incidents: st.persisted.incidents.clone(),
            last_comparison: st.last_comparison.clone(),
        }
    }

    pub fn stamp_incident(
        &self,
        label: Option<String>,
        fix_tag: Option<String>,
        trigger: &str,
        recent_diagx_note: Option<String>,
        diagx_clues: Vec<DiagxClue>,
        fallback_sample: Option<TimelineSample>,
    ) -> Result<IncidentCapture, String> {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut samples: Vec<TimelineSample> = st.ring.iter().cloned().collect();
        if samples.is_empty()
            && let Some(sample) = fallback_sample
        {
            samples.push(sample);
        }
        if samples.is_empty() {
            return Err(
                "No rolling telemetry samples captured yet. Start 90s Capture and play or wait 1 second before saving a snapshot."
                    .into(),
            );
        }
        let effective_note = recent_diagx_note.or_else(|| {
            diagx_clues
                .first()
                .map(|c| format!("{} (Event {}) — {}", c.provider, c.event_id, c.summary))
        });
        let metrics = compute_session_metrics(&samples);
        let suspects =
            analyze_suspects(&samples, &metrics, effective_note.as_deref(), &diagx_clues);
        let now_ms = now_epoch_ms();
        let clean_label = label
            .map(|s| s.trim().chars().take(64).collect::<String>())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("{} · {}", metrics.dominant_app, trigger));
        let clean_tag = fix_tag
            .unwrap_or_default()
            .trim()
            .chars()
            .take(80)
            .collect::<String>();
        let capture = IncidentCapture {
            id: format!("bb-{now_ms}"),
            stamped_at_ms: now_ms,
            label: clean_label,
            fix_tag: clean_tag,
            is_baseline: false,
            trigger: trigger.to_owned(),
            metrics,
            suspects,
            recent_diagx_note: effective_note,
            diagx_clues,
            samples,
        };
        st.persisted.incidents.insert(0, capture.clone());
        if st.persisted.incidents.len() > MAX_SAVED_INCIDENTS {
            st.persisted.incidents.truncate(MAX_SAVED_INCIDENTS);
        }
        save_store(st.data_dir.as_deref(), &st.persisted)?;
        Ok(capture)
    }

    pub fn set_baseline(
        &self,
        incident_id: &str,
        fix_tag: Option<String>,
    ) -> Result<BlackboxStatus, String> {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut found = false;
        for inc in &mut st.persisted.incidents {
            if inc.id == incident_id {
                inc.is_baseline = true;
                if let Some(tag) = &fix_tag {
                    inc.fix_tag = tag.trim().chars().take(80).collect();
                }
                found = true;
            } else {
                inc.is_baseline = false;
            }
        }
        if !found {
            return Err("Selected incident was not found.".into());
        }
        st.persisted.baseline_id = Some(incident_id.to_owned());
        save_store(st.data_dir.as_deref(), &st.persisted)?;
        drop(st);
        Ok(self.status())
    }

    pub fn compare_sessions(
        &self,
        baseline_id: Option<&str>,
        candidate_id: &str,
        fix_tag: Option<String>,
    ) -> Result<SessionComparison, String> {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let resolved_base = baseline_id
            .map(str::to_owned)
            .or_else(|| st.persisted.baseline_id.clone())
            .ok_or_else(|| "Mark a Baseline session first before comparing.".to_owned())?;
        let baseline = st
            .persisted
            .incidents
            .iter()
            .find(|i| i.id == resolved_base)
            .cloned()
            .ok_or_else(|| "Baseline incident could not be found.".to_owned())?;
        let candidate_idx = st
            .persisted
            .incidents
            .iter()
            .position(|i| i.id == candidate_id)
            .ok_or_else(|| "Follow-up session could not be found.".to_owned())?;
        if let Some(tag) = fix_tag.as_ref().map(|s| s.trim()).filter(|s| !s.is_empty()) {
            st.persisted.incidents[candidate_idx].fix_tag = tag.chars().take(80).collect();
            let _ = save_store(st.data_dir.as_deref(), &st.persisted);
        }
        let candidate = &st.persisted.incidents[candidate_idx];
        let comparison = compare_incident_pair(&baseline, candidate);
        st.last_comparison = Some(comparison.clone());
        Ok(comparison)
    }

    pub fn delete_incident(&self, incident_id: &str) -> Result<BlackboxStatus, String> {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let before = st.persisted.incidents.len();
        st.persisted.incidents.retain(|i| i.id != incident_id);
        if st.persisted.incidents.len() == before {
            return Err("Incident not found.".into());
        }
        if st.persisted.baseline_id.as_deref() == Some(incident_id) {
            st.persisted.baseline_id = None;
        }
        if st
            .last_comparison
            .as_ref()
            .is_some_and(|c| c.baseline_id == incident_id || c.candidate_id == incident_id)
        {
            st.last_comparison = None;
        }
        save_store(st.data_dir.as_deref(), &st.persisted)?;
        drop(st);
        Ok(self.status())
    }

    pub fn export_markdown(&self, incident_id: &str) -> Result<String, String> {
        let st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let inc = st
            .persisted
            .incidents
            .iter()
            .find(|i| i.id == incident_id)
            .ok_or_else(|| "Incident not found.".to_owned())?;
        Ok(format_incident_markdown(inc, st.last_comparison.as_ref()))
    }
}

#[derive(Default)]
pub struct LiveSampleInput<'a> {
    pub fps: Option<hud_fps::FpsSnapshot>,
    pub frame_deltas_ms: Vec<f32>,
    pub cpu_pct: Option<f32>,
    pub cpu_mhz: Option<u64>,
    pub ram: Option<(u64, u64)>,
    pub commit: Option<(u64, u64)>,
    pub net_kbps: (f32, f32),
    pub top_proc: Option<(&'a str, f32, u64, bool)>,
    pub temps_c: (Option<f32>, Option<f32>),
    pub throttling: (bool, bool),
    pub fg: Option<(u32, String)>,
}

pub fn build_live_sample(input: LiveSampleInput<'_>) -> TimelineSample {
    let (fg_pid, fg_app) = input.fg.unwrap_or_else(foreground_process_info);
    let ram_pct = input
        .ram
        .filter(|(_, total)| *total > 0)
        .map(|(used, total)| ((used as f64 / total as f64) * 100.0) as f32);
    let commit_pct = input
        .commit
        .filter(|(_, total)| *total > 0)
        .map(|(used, total)| ((used as f64 / total as f64) * 100.0) as f32);
    let (top_name, top_cpu, top_ram_bytes, cpu_spike) =
        input.top_proc.unwrap_or(("", 0.0, 0, false));
    let fps_snap = input.fps.unwrap_or_default();
    TimelineSample {
        ts_ms: now_epoch_ms(),
        fg_app,
        fg_pid,
        fps: fps_snap.fps.map(|v| v as f32),
        frame_ms: fps_snap.frame_ms.map(|v| v as f32),
        one_pct_low: fps_snap.one_pct_low.map(|v| v as f32),
        point_one_pct_low: fps_snap.point_one_pct_low.map(|v| v as f32),
        max_frame_ms: fps_snap.max_frame_ms.map(|v| v as f32),
        stutter_count: fps_snap.stutter_count,
        fps_source: if fps_snap.source.is_empty() {
            "None".into()
        } else {
            fps_snap.source.into()
        },
        cpu_pct: input.cpu_pct,
        cpu_mhz: input.cpu_mhz,
        ram_pct,
        commit_pct,
        cpu_temp_c: input.temps_c.0,
        gpu_temp_c: input.temps_c.1,
        net_rx_kbps: input.net_kbps.0,
        net_tx_kbps: input.net_kbps.1,
        top_proc_name: top_name.to_owned(),
        top_proc_cpu_pct: top_cpu,
        top_proc_ram_mb: top_ram_bytes / (1024 * 1024),
        cpu_spike,
        thermal_throttling: input.throttling.0,
        power_throttling: input.throttling.1,
        frame_deltas_ms: input.frame_deltas_ms,
    }
}

pub fn compute_session_metrics(samples: &[TimelineSample]) -> SessionMetrics {
    if samples.is_empty() {
        return SessionMetrics::default();
    }
    let mut app_counts: HashMap<(&str, u32), usize> = HashMap::new();
    let mut source_counts: HashMap<&str, usize> = HashMap::new();
    let mut dxgi_sample_count = 0usize;
    let mut dwm_sample_count = 0usize;
    let mut fps_vals = Vec::new();
    let mut one_pct_vals = Vec::new();
    let mut point_one_vals = Vec::new();
    let mut frame_ms_vals = Vec::new();
    let mut max_frame_ms: Option<f32> = None;
    let mut fallback_stutter_count = 0u32;
    let mut peak_cpu: Option<f32> = None;
    let mut peak_ram: Option<f32> = None;
    let mut peak_cpu_temp: Option<f32> = None;
    let mut peak_gpu_temp: Option<f32> = None;
    let mut peak_net_kbps = 0.0f32;
    let mut thermal_throttle_samples = 0usize;
    let mut power_throttle_samples = 0usize;

    for s in samples {
        if !s.fg_app.is_empty() {
            *app_counts.entry((s.fg_app.as_str(), s.fg_pid)).or_default() += 1;
        }
        if !s.fps_source.is_empty() && s.fps_source != "None" {
            *source_counts.entry(s.fps_source.as_str()).or_default() += 1;
            if s.fps_source.eq_ignore_ascii_case("DXGI") {
                dxgi_sample_count += 1;
            } else if s.fps_source.eq_ignore_ascii_case("DWM") {
                dwm_sample_count += 1;
            }
        }
        if let Some(v) = s.fps.filter(|v| v.is_finite() && *v > 0.0) {
            fps_vals.push(v);
        }
        if let Some(v) = s.one_pct_low.filter(|v| v.is_finite() && *v > 0.0) {
            one_pct_vals.push(v);
        }
        if let Some(v) = s.point_one_pct_low.filter(|v| v.is_finite() && *v > 0.0) {
            point_one_vals.push(v);
        }
        if let Some(v) = s.frame_ms.filter(|v| v.is_finite() && *v > 0.0) {
            frame_ms_vals.push(v);
        }
        if let Some(v) = s.max_frame_ms.filter(|v| v.is_finite()) {
            max_frame_ms = Some(max_frame_ms.map_or(v, |m| m.max(v)));
        }
        fallback_stutter_count = fallback_stutter_count.saturating_add(s.stutter_count);
        if let Some(v) = s.cpu_pct {
            peak_cpu = Some(peak_cpu.map_or(v, |m| m.max(v)));
        }
        if let Some(v) = s.ram_pct {
            peak_ram = Some(peak_ram.map_or(v, |m| m.max(v)));
        }
        if let Some(v) = s.cpu_temp_c {
            peak_cpu_temp = Some(peak_cpu_temp.map_or(v, |m| m.max(v)));
        }
        if let Some(v) = s.gpu_temp_c {
            peak_gpu_temp = Some(peak_gpu_temp.map_or(v, |m| m.max(v)));
        }
        peak_net_kbps = peak_net_kbps.max(s.net_rx_kbps + s.net_tx_kbps);
        if s.thermal_throttling {
            thermal_throttle_samples += 1;
        }
        if s.power_throttling {
            power_throttle_samples += 1;
        }
    }

    let ((dominant_app, dominant_pid), dominant_count) = app_counts
        .into_iter()
        .max_by_key(|(_, c)| *c)
        .map_or((("Desktop", 0), 0), |((name, pid), c)| ((name, pid), c));
    let coverage_pct = ((dominant_count * 100) / samples.len().max(1)).min(100) as u8;

    // Pool monotonic DXGI frame deltas from the session (filtered to dominant app when present)
    let mut exact_deltas: Vec<f64> = Vec::new();
    for s in samples {
        let app_matches = dominant_app == "Desktop" || s.fg_app.eq_ignore_ascii_case(dominant_app);
        if app_matches && !s.frame_deltas_ms.is_empty() {
            exact_deltas.extend(
                s.frame_deltas_ms
                    .iter()
                    .copied()
                    .filter(|d| d.is_finite() && *d > 0.05 && *d < 2000.0)
                    .map(f64::from),
            );
        }
    }
    if exact_deltas.is_empty() {
        for s in samples {
            exact_deltas.extend(
                s.frame_deltas_ms
                    .iter()
                    .copied()
                    .filter(|d| d.is_finite() && *d > 0.05 && *d < 2000.0)
                    .map(f64::from),
            );
        }
    }

    let exact_frame_count = exact_deltas.len();
    let exact_stats = (exact_frame_count >= 12)
        .then(|| hud_fps::compute_detailed_frame_stats(&exact_deltas))
        .flatten();

    let avg = |vals: &[f32]| -> Option<f32> {
        (!vals.is_empty()).then(|| vals.iter().sum::<f32>() / vals.len() as f32)
    };
    let min_val = |vals: &[f32]| -> Option<f32> { vals.iter().copied().reduce(f32::min) };

    let (
        avg_fps,
        one_pct_low_fps,
        point_one_pct_low_fps,
        avg_frame_ms,
        max_frame_ms,
        frametime_variance_ms,
        stutter_count,
    ) = if let Some(st) = exact_stats {
        let mean = st.avg_frame_ms;
        let var = exact_deltas
            .iter()
            .map(|&v| {
                let d = v - mean;
                d * d
            })
            .sum::<f64>()
            / exact_deltas.len().max(1) as f64;
        (
            Some(st.avg_fps as f32),
            st.one_pct_low.map(|v| v as f32),
            st.point_one_pct_low.map(|v| v as f32),
            Some(mean as f32),
            Some(st.max_frame_ms as f32),
            Some(var.sqrt() as f32),
            st.stutter_count,
        )
    } else {
        let avg_fm = avg(&frame_ms_vals);
        let var_fm = avg_fm.map(|mean| {
            let var = frame_ms_vals
                .iter()
                .map(|&v| {
                    let d = v - mean;
                    d * d
                })
                .sum::<f32>()
                / frame_ms_vals.len().max(1) as f32;
            var.sqrt()
        });
        (
            avg(&fps_vals),
            min_val(&one_pct_vals),
            min_val(&point_one_vals),
            avg_fm,
            max_frame_ms,
            var_fm,
            fallback_stutter_count,
        )
    };

    let first_ts = samples.first().map_or(0, |s| s.ts_ms);
    let last_ts = samples.last().map_or(0, |s| s.ts_ms);
    let duration_secs = last_ts
        .saturating_sub(first_ts)
        .checked_div(1000)
        .unwrap_or(0)
        .max(samples.len() as u64);

    let fps_source = if exact_stats.is_some() {
        "DXGI".to_owned()
    } else {
        source_counts
            .into_iter()
            .max_by_key(|(_, c)| *c)
            .map_or_else(|| "Pending".into(), |(src, _)| src.to_owned())
    };

    let provenance_quality = if dxgi_sample_count > 0 && dwm_sample_count == 0 {
        if exact_stats.is_some() {
            "High (Monotonic DXGI ETW)"
        } else {
            "High (DXGI ETW)"
        }
    } else if dxgi_sample_count > 0 {
        "Mixed (DXGI + DWM)"
    } else if dwm_sample_count > 0 {
        "Low (DWM Compositor Fallback)"
    } else {
        "No Frame Data"
    }
    .to_owned();

    SessionMetrics {
        sample_count: samples.len(),
        duration_secs,
        dominant_app: dominant_app.to_owned(),
        dominant_pid,
        fps_source,
        exact_frame_count,
        dxgi_sample_count,
        dwm_sample_count,
        coverage_pct,
        provenance_quality,
        avg_fps,
        one_pct_low_fps,
        point_one_pct_low_fps,
        avg_frame_ms,
        max_frame_ms,
        frametime_variance_ms,
        stutter_count,
        peak_cpu_pct: peak_cpu,
        peak_ram_pct: peak_ram,
        peak_cpu_temp_c: peak_cpu_temp,
        peak_gpu_temp_c: peak_gpu_temp,
        peak_net_kbps,
        thermal_throttle_samples,
        power_throttle_samples,
    }
}

pub fn analyze_suspects(
    samples: &[TimelineSample],
    metrics: &SessionMetrics,
    recent_diagx_note: Option<&str>,
    diagx_clues: &[DiagxClue],
) -> Vec<Suspect> {
    let mut suspects = Vec::new();

    if metrics.thermal_throttle_samples > 0
        || metrics.peak_cpu_temp_c.is_some_and(|t| t >= 90.0)
        || metrics.peak_gpu_temp_c.is_some_and(|t| t >= 85.0)
    {
        let conf = if metrics.thermal_throttle_samples > 0 {
            92
        } else {
            76
        };
        suspects.push(Suspect {
            id: "thermal-throttle".into(),
            severity: if metrics.thermal_throttle_samples > 0 { "crit" } else { "warn" }.into(),
            confidence: conf,
            title: "Thermal Throttling / Heat Ceiling".into(),
            evidence: format!(
                "{} throttled sample(s) · Peak CPU {} · Peak GPU {}",
                metrics.thermal_throttle_samples,
                metrics
                    .peak_cpu_temp_c
                    .map_or_else(|| "n/a".into(), |v| format!("{v:.0} C")),
                metrics
                    .peak_gpu_temp_c
                    .map_or_else(|| "n/a".into(), |v| format!("{v:.0} C"))
            ),
            next_step: "Open Thermal Lab to inspect fan/pump RPM & raise your gaming fan curve, or clear dust filters.".into(),
            drill_view: "thermal".into(),
        });
    }

    if metrics.power_throttle_samples > 0 {
        suspects.push(Suspect {
            id: "power-limit".into(),
            severity: "warn".into(),
            confidence: 80,
            title: "CPU Power / EDP Limit Engaged".into(),
            evidence: format!(
                "{} sample(s) hit Windows power-limit throttling flags.",
                metrics.power_throttle_samples
            ),
            next_step: "Switch to High Performance / Gaming System Profile or verify laptop AC adapter wattage.".into(),
            drill_view: "profiles".into(),
        });
    }

    let mut bg_hogs: HashMap<&str, (usize, f32, u64)> = HashMap::new();
    for s in samples {
        if !s.top_proc_name.is_empty()
            && !s.top_proc_name.eq_ignore_ascii_case(&s.fg_app)
            && (s.cpu_spike || s.top_proc_cpu_pct >= 15.0)
        {
            let entry = bg_hogs.entry(s.top_proc_name.as_str()).or_default();
            entry.0 += 1;
            entry.1 = entry.1.max(s.top_proc_cpu_pct);
            entry.2 = entry.2.max(s.top_proc_ram_mb);
        }
    }
    if let Some((name, (hits, peak_cpu, ram_mb))) =
        bg_hogs.into_iter().max_by_key(|(_, v)| (v.0, v.1 as u32))
    {
        let conf = (62 + hits.min(8) * 4).min(94) as u8;
        suspects.push(Suspect {
            id: "background-cpu-spike".into(),
            severity: if peak_cpu >= 25.0 { "crit" } else { "warn" }.into(),
            confidence: conf,
            title: format!("Background CPU Contention: {name}"),
            evidence: format!(
                "Spiked during {hits} window sample(s) up to {peak_cpu:.1}% CPU ({ram_mb} MB RAM) behind {}.",
                metrics.dominant_app
            ),
            next_step: format!(
                "Throttle or close {name} in Tasks & Ports before gaming, then stamp a comparison session."
            ),
            drill_view: "tasks".into(),
        });
    }

    if let Some(peak_ram) = metrics.peak_ram_pct.filter(|&r| r >= 88.0) {
        suspects.push(Suspect {
            id: "memory-pressure".into(),
            severity: if peak_ram >= 94.0 { "crit" } else { "warn" }.into(),
            confidence: 82,
            title: "High System RAM Pressure / Paging Risk".into(),
            evidence: format!("Physical RAM peaked at {peak_ram:.1}% during the incident window."),
            next_step: "Close heavy background browsers/overlays in Tasks & Ports to stop pagefile texture stutters.".into(),
            drill_view: "tasks".into(),
        });
    }

    if metrics.peak_net_kbps >= 4000.0 {
        suspects.push(Suspect {
            id: "network-burst".into(),
            severity: "warn".into(),
            confidence: 68,
            title: "Heavy Background Network Transfer".into(),
            evidence: format!(
                "Adapter throughput spiked to {:.1} MB/s during the capture window.",
                metrics.peak_net_kbps / 1024.0
            ),
            next_step: "Pause background updaters/downloads or run Network Manager Latency Check."
                .into(),
            drill_view: "network".into(),
        });
    }

    if !diagx_clues.is_empty() {
        for clue in diagx_clues.iter().take(2) {
            suspects.push(Suspect {
                id: format!("diagx-{}-{}", clue.provider, clue.event_id),
                severity: clue.severity.clone(),
                confidence: clue.confidence,
                title: format!("UltimaDiagX Clue: {} ({})", clue.provider, clue.event_id),
                evidence: clue.summary.clone(),
                next_step: "Open UltimaDiagX to inspect this matching event & crash correlation."
                    .into(),
                drill_view: "diagx".into(),
            });
        }
    } else if let Some(note) = recent_diagx_note.filter(|n| !n.trim().is_empty()) {
        suspects.push(Suspect {
            id: "diagx-event".into(),
            severity: "crit".into(),
            confidence: 88,
            title: "Windows / Driver Error Logged Near Window".into(),
            evidence: note.to_owned(),
            next_step: "Inspect the matching TDR, WHEA, or driver reset event inside UltimaDiagX."
                .into(),
            drill_view: "diagx".into(),
        });
    }

    if metrics.stutter_count >= 4 || metrics.max_frame_ms.is_some_and(|m| m >= 35.0) {
        suspects.push(Suspect {
            id: "frametime-pacing".into(),
            severity: "warn".into(),
            confidence: if metrics.stutter_count >= 10 { 78 } else { 64 },
            title: "Frame Pacing Variance / Hitch Spikes".into(),
            evidence: format!(
                "{} stutter frame(s) (>2x median) · Max frame time {}",
                metrics.stutter_count,
                metrics
                    .max_frame_ms
                    .map_or_else(|| "n/a".into(), |v| format!("{v:.1} ms"))
            ),
            next_step: "Try capping FPS slightly below monitor refresh, toggling Windows HAGS/MPO, and tagging a Follow-Up test.".into(),
            drill_view: "dashboard".into(),
        });
    }

    suspects.sort_by_key(|a| std::cmp::Reverse(a.confidence));
    if suspects.is_empty() {
        suspects.push(Suspect {
            id: "clean-frame-pacing".into(),
            severity: "ok".into(),
            confidence: 90,
            title: "No Major Hardware or Background Fault Detected".into(),
            evidence: format!(
                "Captured {} samples ({} stutters, Peak CPU {}, Peak RAM {}).",
                metrics.sample_count,
                metrics.stutter_count,
                metrics
                    .peak_cpu_pct
                    .map_or_else(|| "n/a".into(), |v| format!("{v:.0}%")),
                metrics
                    .peak_ram_pct
                    .map_or_else(|| "n/a".into(), |v| format!("{v:.0}%")),
            ),
            next_step: "Mark this capture as your Baseline, apply a tweak, and stamp another run to verify A/B gains.".into(),
            drill_view: "dashboard".into(),
        });
    }
    suspects
}

struct DeltaSpec<'a> {
    label: &'a str,
    baseline: Option<f32>,
    candidate: Option<f32>,
    unit: &'a str,
    higher_is_better: bool,
    threshold: f32,
    weight: i32,
}

fn push_opt_delta(deltas: &mut Vec<MetricDelta>, score: &mut i32, spec: DeltaSpec<'_>) {
    if let (Some(x), Some(y)) = (spec.baseline, spec.candidate) {
        let diff = y - x;
        let improved = if spec.higher_is_better {
            diff >= spec.threshold
        } else {
            diff <= -spec.threshold
        };
        let regressed = if spec.higher_is_better {
            diff <= -spec.threshold
        } else {
            diff >= spec.threshold
        };
        if improved {
            *score += spec.weight;
        } else if regressed {
            *score -= spec.weight;
        }
        deltas.push(MetricDelta {
            label: spec.label.to_owned(),
            baseline: format!("{x:.1} {}", spec.unit),
            candidate: format!("{y:.1} {}", spec.unit),
            delta: format!("{diff:+.1} {}", spec.unit),
            improved,
            regressed,
        });
    }
}

pub fn compare_incident_pair(
    baseline: &IncidentCapture,
    candidate: &IncidentCapture,
) -> SessionComparison {
    let b = &baseline.metrics;
    let c = &candidate.metrics;
    let mut deltas = Vec::new();
    let mut score = 0i32;

    push_opt_delta(
        &mut deltas,
        &mut score,
        DeltaSpec {
            label: "Avg FPS",
            baseline: b.avg_fps,
            candidate: c.avg_fps,
            unit: "FPS",
            higher_is_better: true,
            threshold: 1.5,
            weight: 2,
        },
    );
    push_opt_delta(
        &mut deltas,
        &mut score,
        DeltaSpec {
            label: "1% Low FPS",
            baseline: b.one_pct_low_fps,
            candidate: c.one_pct_low_fps,
            unit: "FPS",
            higher_is_better: true,
            threshold: 1.5,
            weight: 3,
        },
    );
    push_opt_delta(
        &mut deltas,
        &mut score,
        DeltaSpec {
            label: "0.1% Low FPS",
            baseline: b.point_one_pct_low_fps,
            candidate: c.point_one_pct_low_fps,
            unit: "FPS",
            higher_is_better: true,
            threshold: 1.5,
            weight: 2,
        },
    );
    push_opt_delta(
        &mut deltas,
        &mut score,
        DeltaSpec {
            label: "Max Frame Time",
            baseline: b.max_frame_ms,
            candidate: c.max_frame_ms,
            unit: "ms",
            higher_is_better: false,
            threshold: 2.0,
            weight: 2,
        },
    );
    push_opt_delta(
        &mut deltas,
        &mut score,
        DeltaSpec {
            label: "Frametime StdDev",
            baseline: b.frametime_variance_ms,
            candidate: c.frametime_variance_ms,
            unit: "ms",
            higher_is_better: false,
            threshold: 0.5,
            weight: 1,
        },
    );

    let stutter_diff = c.stutter_count as i64 - b.stutter_count as i64;
    let stutter_improved = stutter_diff <= -2;
    let stutter_regressed = stutter_diff >= 2;
    if stutter_improved {
        score += 3;
    } else if stutter_regressed {
        score -= 3;
    }
    deltas.push(MetricDelta {
        label: "Stutters (>2x median)".into(),
        baseline: format!("{}", b.stutter_count),
        candidate: format!("{}", c.stutter_count),
        delta: format!("{stutter_diff:+}"),
        improved: stutter_improved,
        regressed: stutter_regressed,
    });

    push_opt_delta(
        &mut deltas,
        &mut score,
        DeltaSpec {
            label: "Peak CPU Temp",
            baseline: b.peak_cpu_temp_c,
            candidate: c.peak_cpu_temp_c,
            unit: "C",
            higher_is_better: false,
            threshold: 2.0,
            weight: 1,
        },
    );
    push_opt_delta(
        &mut deltas,
        &mut score,
        DeltaSpec {
            label: "Peak GPU Temp",
            baseline: b.peak_gpu_temp_c,
            candidate: c.peak_gpu_temp_c,
            unit: "C",
            higher_is_better: false,
            threshold: 2.0,
            weight: 1,
        },
    );

    let base_prov = format!(
        "{} · {} samples ({}% {})",
        b.provenance_quality, b.sample_count, b.coverage_pct, b.dominant_app
    );
    let cand_prov = format!(
        "{} · {} samples ({}% {})",
        c.provenance_quality, c.sample_count, c.coverage_pct, c.dominant_app
    );

    let mut inconclusive_reasons = Vec::new();
    if b.sample_count < 5 || c.sample_count < 5 {
        inconclusive_reasons.push("insufficient sample count (< 5 samples)");
    }
    if b.dxgi_sample_count == 0 || c.dxgi_sample_count == 0 {
        inconclusive_reasons.push("compositor/DWM fallback without per-game DXGI ETW frames");
    }
    if !b.dominant_app.eq_ignore_ascii_case(&c.dominant_app)
        && b.dominant_app != "Desktop"
        && c.dominant_app != "Desktop"
    {
        inconclusive_reasons.push("dominant executable differs between Baseline and Follow-Up");
    }

    let (verdict, summary, confidence_note) = if !inconclusive_reasons.is_empty() {
        let joined = inconclusive_reasons.join("; ");
        (
            "Inconclusive",
            format!("Comparison marked Inconclusive: {joined}."),
            format!(
                "Verify both runs capture ≥ 5s of the same game with DXGI ETW active (run as Admin for DXGI Present telemetry). Reason: {joined}."
            ),
        )
    } else if score >= 2 {
        (
            "Improved",
            "Follow-up session outperformed the Baseline on frame pacing, lows, or thermals."
                .into(),
            format!(
                "High-confidence DXGI comparison across {} frames (Baseline) vs {} frames (Follow-Up).",
                b.exact_frame_count, c.exact_frame_count
            ),
        )
    } else if score <= -2 {
        (
            "Regressed",
            "Follow-up session degraded vs. Baseline — consider rolling back the tagged change."
                .into(),
            format!(
                "High-confidence DXGI comparison across {} frames (Baseline) vs {} frames (Follow-Up).",
                b.exact_frame_count, c.exact_frame_count
            ),
        )
    } else {
        (
            "Unchanged",
            "No statistically meaningful improvement or regression across captured metrics.".into(),
            format!(
                "High-confidence DXGI comparison across {} frames (Baseline) vs {} frames (Follow-Up).",
                b.exact_frame_count, c.exact_frame_count
            ),
        )
    };

    let tag = if !candidate.fix_tag.is_empty() {
        candidate.fix_tag.clone()
    } else {
        "Untagged Change".into()
    };

    SessionComparison {
        baseline_id: baseline.id.clone(),
        baseline_label: baseline.label.clone(),
        candidate_id: candidate.id.clone(),
        candidate_label: candidate.label.clone(),
        fix_tag: tag,
        verdict: verdict.into(),
        summary,
        baseline_provenance: base_prov,
        candidate_provenance: cand_prov,
        confidence_note,
        deltas,
    }
}

fn format_incident_markdown(
    inc: &IncidentCapture,
    comparison: Option<&SessionComparison>,
) -> String {
    let mut out = format!(
        "# RustCoreWatch Performance Capture Snapshot\n- **Session:** {}\n- **Dominant App:** {} ({}% coverage)\n- **Capture Provenance:** {} · {} frames\n- **Trigger:** {}\n- **Samples:** {} ({}s)\n",
        inc.label,
        inc.metrics.dominant_app,
        inc.metrics.coverage_pct,
        inc.metrics.provenance_quality,
        inc.metrics.exact_frame_count,
        inc.trigger,
        inc.metrics.sample_count,
        inc.metrics.duration_secs
    );
    if !inc.diagx_clues.is_empty() {
        out.push_str("\n## Correlated UltimaDiagX Clues\n");
        for c in &inc.diagx_clues {
            out.push_str(&format!(
                "- [{}% conf] {} (Event {}) — {}\n",
                c.confidence, c.provider, c.event_id, c.summary
            ));
        }
    }
    if !inc.fix_tag.is_empty() {
        out.push_str(&format!("- **Tagged Change:** {}\n", inc.fix_tag));
    }
    if let Some(fps) = inc.metrics.avg_fps {
        out.push_str(&format!(
            "- **Avg FPS:** {fps:.1} ({})\n",
            inc.metrics.fps_source
        ));
    }
    if let Some(low) = inc.metrics.one_pct_low_fps {
        out.push_str(&format!("- **1% Low FPS:** {low:.1}\n"));
    }
    out.push_str(&format!(
        "- **Stutters (>2x median):** {}\n\n## Ranked Suspects\n",
        inc.metrics.stutter_count
    ));
    for s in &inc.suspects {
        out.push_str(&format!(
            "1. **{}** ({}% confidence) — {}\n   - Next Step: {}\n",
            s.title, s.confidence, s.evidence, s.next_step
        ));
    }
    if let Some(cmp) = comparison
        && (cmp.baseline_id == inc.id || cmp.candidate_id == inc.id)
    {
        out.push_str(&format!(
            "\n## Before/After Verification ({})\n- Baseline: {}\n- Follow-Up: {}\n- Change: {}\n",
            cmp.verdict, cmp.baseline_label, cmp.candidate_label, cmp.fix_tag
        ));
        for d in &cmp.deltas {
            out.push_str(&format!(
                "- {}: {} -> {} ({})\n",
                d.label, d.baseline, d.candidate, d.delta
            ));
        }
    }
    let mut redacted = out;
    if let Ok(profile) = std::env::var("USERPROFILE")
        && !profile.is_empty()
    {
        redacted = redacted.replace(&profile, "%USERPROFILE%");
    }
    redacted
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_sample(
        ts_ms: u64,
        fps: f32,
        low: f32,
        stutters: u32,
        bg_proc: &str,
        bg_cpu: f32,
        cpu_temp: f32,
    ) -> TimelineSample {
        TimelineSample {
            ts_ms,
            fg_app: "EldenRing.exe".into(),
            fg_pid: 4242,
            fps: Some(fps),
            frame_ms: Some(1000.0 / fps),
            one_pct_low: Some(low),
            point_one_pct_low: Some(low * 0.85),
            max_frame_ms: Some(if stutters > 0 { 42.0 } else { 1000.0 / fps }),
            stutter_count: stutters,
            fps_source: "DXGI".into(),
            cpu_pct: Some(58.0),
            cpu_mhz: Some(4700),
            ram_pct: Some(64.0),
            commit_pct: Some(70.0),
            cpu_temp_c: Some(cpu_temp),
            gpu_temp_c: Some(71.0),
            net_rx_kbps: 120.0,
            net_tx_kbps: 24.0,
            top_proc_name: bg_proc.into(),
            top_proc_cpu_pct: bg_cpu,
            top_proc_ram_mb: 1450,
            cpu_spike: bg_cpu >= 15.0,
            thermal_throttling: cpu_temp >= 95.0,
            power_throttling: false,
            frame_deltas_ms: Vec::new(),
        }
    }

    #[test]
    fn stamps_ranks_suspects_and_verifies_ab_improvement() {
        let dir = tempfile::tempdir().unwrap();
        let engine = BlackboxEngine::open(Some(dir.path()));
        assert!(!engine.is_armed());

        for i in 0..5 {
            engine.push_sample_direct(synthetic_sample(
                1000 + i * 1000,
                92.0,
                44.0,
                3,
                "chrome.exe",
                29.5,
                96.0,
            ));
        }
        let baseline = engine
            .stamp_incident(
                Some("Before Fix".into()),
                None,
                "Manual Stamp",
                None,
                Vec::new(),
                None,
            )
            .unwrap();
        assert_eq!(baseline.metrics.stutter_count, 15);
        assert!(baseline.suspects.iter().any(|s| s.id == "thermal-throttle"));
        assert!(
            baseline
                .suspects
                .iter()
                .any(|s| s.id == "background-cpu-spike")
        );
        engine
            .set_baseline(&baseline.id, Some("Baseline".into()))
            .unwrap();

        // Simulate post-fix clean run
        let engine2 = BlackboxEngine::open(Some(dir.path()));
        for i in 0..5 {
            engine2.push_sample_direct(synthetic_sample(
                20_000 + i * 1000,
                118.0,
                96.0,
                0,
                "EldenRing.exe",
                4.0,
                74.0,
            ));
        }
        let after = engine2
            .stamp_incident(
                Some("After FPS Cap + Closed Browser".into()),
                Some("120 FPS Cap + Closed Chrome".into()),
                "Manual Stamp",
                None,
                Vec::new(),
                None,
            )
            .unwrap();
        let cmp = engine2.compare_sessions(None, &after.id, None).unwrap();
        assert_eq!(cmp.verdict, "Improved");
        assert!(
            cmp.deltas
                .iter()
                .any(|d| d.label == "1% Low FPS" && d.improved)
        );
        assert!(
            cmp.deltas
                .iter()
                .any(|d| d.label == "Stutters (>2x median)" && d.improved)
        );
    }

    #[test]
    fn monotonic_frame_deltas_prevent_hitch_double_counting_and_compute_true_session_lows() {
        let mut samples = Vec::new();
        for i in 0..5 {
            let mut s = synthetic_sample(1000 + i * 1000, 120.0, 120.0, 2, "", 2.0, 65.0);
            s.frame_deltas_ms = vec![8.33; 100];
            if i == 2 {
                // Inject exactly 2 real hitches in the entire 5-second session
                s.frame_deltas_ms[10] = 32.0;
                s.frame_deltas_ms[50] = 35.0;
            }
            samples.push(s);
        }
        let metrics = compute_session_metrics(&samples);
        assert_eq!(metrics.exact_frame_count, 500);
        assert_eq!(
            metrics.stutter_count, 2,
            "must not sum rolling fallback stutter_count"
        );
        assert_eq!(metrics.provenance_quality, "High (Monotonic DXGI ETW)");
        assert!(metrics.one_pct_low_fps.unwrap() > 100.0);
    }

    #[test]
    fn comparison_marks_dwm_only_short_or_mismatched_app_runs_inconclusive() {
        let base_s = vec![synthetic_sample(1000, 120.0, 95.0, 0, "", 2.0, 65.0); 5];
        let mut dwm_s = vec![synthetic_sample(2000, 60.0, 60.0, 0, "", 2.0, 65.0); 5];
        for s in &mut dwm_s {
            s.fps_source = "DWM".into();
        }
        let b = IncidentCapture {
            id: "b".into(),
            label: "Base".into(),
            metrics: compute_session_metrics(&base_s),
            ..Default::default()
        };
        let c = IncidentCapture {
            id: "c".into(),
            label: "DWM".into(),
            fix_tag: "Test".into(),
            metrics: compute_session_metrics(&dwm_s),
            ..Default::default()
        };
        let cmp = compare_incident_pair(&b, &c);
        assert_eq!(cmp.verdict, "Inconclusive");
        assert!(cmp.confidence_note.contains("DXGI ETW"));
    }

    #[test]
    fn structured_diagx_clues_surface_in_suspects_and_markdown() {
        let engine = BlackboxEngine::open(None);
        for i in 0..5 {
            engine.push_sample_direct(synthetic_sample(
                1000 + i * 1000,
                90.0,
                60.0,
                1,
                "",
                2.0,
                70.0,
            ));
        }
        let clue = DiagxClue {
            timestamp_ms: 3500,
            provider: "Display".into(),
            event_id: 4101,
            severity: "crit".into(),
            confidence: 95,
            summary: "Display driver nvlddmkm stopped responding".into(),
        };
        let cap = engine
            .stamp_incident(None, None, "Manual Stamp", None, vec![clue], None)
            .unwrap();
        assert_eq!(cap.diagx_clues.len(), 1);
        assert!(cap.suspects.iter().any(|s| s.id == "diagx-Display-4101"));
        let md = engine.export_markdown(&cap.id).unwrap();
        assert!(md.contains("Display (Event 4101)"));
        assert!(md.contains("Capture Provenance"));
    }

    #[test]
    fn auto_stamp_triggers_on_hitch_with_cooldown() {
        let engine = BlackboxEngine::open(None);
        engine.armed.store(true, Ordering::Release);
        for i in 0..3 {
            engine.push_sample_direct(synthetic_sample(
                1000 + i * 1000,
                120.0,
                100.0,
                0,
                "",
                2.0,
                65.0,
            ));
        }
        // Fourth sample hits thermal throttling -> should fire auto-stamp once
        let triggered = engine.record_tick(synthetic_sample(4000, 75.0, 40.0, 6, "", 5.0, 96.0));
        assert!(triggered.is_some());
        // Cooldown prevents spamming on immediate next tick
        let mut s2 = synthetic_sample(5500, 75.0, 40.0, 6, "", 5.0, 96.0);
        s2.ts_ms = 5500;
        engine.inner.lock().unwrap().last_push = None;
        assert!(engine.record_tick(s2).is_none());
    }
}
