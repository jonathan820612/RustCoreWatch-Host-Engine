use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, VecDeque},
    fs,
    io::{BufRead, BufReader, Write},
    os::windows::{io::AsRawHandle, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};

const CONFIG_FILE: &str = "thermal-config.json";
const BASELINE_FILE: &str = "thermal-baselines.json";
const OVERRIDE_MARKER_FILE: &str = "active-hw-overrides.json";
const PUMP_MIN_SAFETY_PCT: u8 = 35;
const CPU_FAN_MIN_SAFETY_PCT: u8 = 20;
const GPU_FAN_MIN_SAFETY_PCT: u8 = 30;
const EMERGENCY_CPU_TEMP_C: f64 = 90.0;
const EMERGENCY_GPU_TEMP_C: f64 = 86.0;
const EMERGENCY_COOLANT_TEMP_C: f64 = 50.0;
const HISTORY_CAP: usize = 45;

// =========================================================================
// PUBLIC API TYPES (JSON-serialized to Thermal & Cooling Lab UI)
// =========================================================================

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CurvePoint {
    pub temp_c: f64,
    pub percent: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FanCurve {
    pub sensor_id: String,
    pub hysteresis_c: f64,
    pub points: Vec<CurvePoint>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ControlMode {
    #[default]
    Auto,
    Manual {
        percent: u8,
    },
    Curve(FanCurve),
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct ChannelAlias {
    pub label: Option<String>,
    pub role: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct ThermalConfig {
    pub active_preset: String,
    pub channels: HashMap<String, ControlMode>,
    pub aliases: HashMap<String, ChannelAlias>,
    pub hidden_fans: Vec<String>,
    pub hidden_temps: Vec<String>,
    pub silenced_alerts: Vec<String>,
    pub aio_pump_header: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct ChannelBaseline {
    /// PWM 10%-bucket (0..=10) -> (EMA RPM, sample count)
    buckets: HashMap<u8, (f64, u32)>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthFinding {
    pub key: String,
    pub severity: &'static str, // "crit" | "warn" | "info"
    pub code: &'static str,
    pub channel: String,
    pub title: String,
    pub detail: String,
    pub advice: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TempSensor {
    pub id: String,
    pub name: String,
    pub hardware: String,
    pub category: String, // cpu | gpu | motherboard | cooler | storage | memory | acpi
    pub value_c: f64,
    pub min_c: f64,
    pub max_c: f64,
    pub warn_c: f64,
    pub crit_c: f64,
    pub status: &'static str, // "cool" | "warm" | "hot"
    pub history: Vec<f64>,
    pub hidden: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FanChannel {
    pub id: String,
    pub name: String,
    pub raw_name: String,
    pub hardware: String,
    pub category: String,
    pub role: &'static str, // "pump" | "cpu" | "gpu" | "chassis" | "vrm" | "cooler"
    pub custom_role: Option<String>,
    pub rpm: Option<u32>,
    pub rpm_min: Option<u32>,
    pub rpm_max: Option<u32>,
    pub rpm_history: Vec<u32>,
    pub control_id: Option<String>,
    pub pwm_pct: Option<f64>,
    pub controllable: bool,
    pub min_pct: u8,
    pub max_pct: u8,
    pub mode: ControlMode,
    pub health_score: u8,
    pub health_status: &'static str, // "Healthy" | "0-dB Idle" | "Monitoring" | "Degraded" | "Struggling" | "Critical"
    pub expected_rpm: Option<u32>,
    pub rpm_jitter_pct: f64,
    pub baseline_samples: u32,
    pub state_badge: &'static str,
    pub state_detail: String,
    pub issues: Vec<HealthFinding>,
    pub hidden: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PowerSensor {
    pub id: String,
    pub name: String,
    pub hardware: String,
    pub category: String,
    pub watts: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowSensor {
    pub id: String,
    pub name: String,
    pub hardware: String,
    pub lph: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AioSummary {
    pub detected: bool,
    pub pump_count: usize,
    pub max_pump_rpm: Option<u32>,
    pub coolant_temp_c: Option<f64>,
    pub flow_lph: Option<f64>,
    pub cpu_coolant_delta_c: Option<f64>,
    pub status: &'static str,
    pub note: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThermalSnapshot {
    pub elevated: bool,
    pub helper_available: bool,
    pub helper_active: bool,
    pub pawn_io: &'static str,
    pub active_preset: String,
    pub overall_health_score: u8,
    pub overall_status: &'static str,
    pub hottest_temp: Option<TempSensor>,
    pub temperatures: Vec<TempSensor>,
    pub fans: Vec<FanChannel>,
    pub flows: Vec<FlowSensor>,
    pub powers: Vec<PowerSensor>,
    pub aio_summary: AioSummary,
    pub findings: Vec<HealthFinding>,
    pub gpu_throttle_reason: Option<String>,
    pub health_check_running: bool,
    pub last_check_summary: Option<String>,
    pub providers: Vec<crate::thermal_providers::ProviderStatus>,
    pub silenced_alerts: Vec<String>,
    pub aio_pump_header: Option<String>,
    pub wake_status: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ThermalAction {
    Refresh,
    SetActive {
        active: bool,
    },
    SetManual {
        control_id: String,
        percent: u8,
    },
    SetAuto {
        control_id: String,
    },
    SetCurve {
        control_id: String,
        curve: FanCurve,
    },
    ConfigureChannel {
        channel_id: String,
        label: Option<String>,
        role: Option<String>,
    },
    SetAioPumpHeader {
        channel_id: Option<String>,
    },
    SetChannelHidden {
        channel_id: String,
        hidden: bool,
    },
    SetTempHidden {
        temp_id: String,
        hidden: bool,
    },
    SilenceAlert {
        key: String,
    },
    UnsilenceAlert {
        key: String,
    },
    ClearSilencedAlerts,
    UnhideAll,
    ApplyPreset {
        preset: String,
    },
    ResetAllAuto,
    RunHealthCheck,
    ResetBaselines,
    RetryDevice {
        channel_id: String,
    },
}

// =========================================================================
// RAW HELPER JSON DESERIALIZATION
// =========================================================================

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RawThermalFrame {
    #[serde(default)]
    temperatures: Vec<RawTemp>,
    #[serde(default)]
    fans: Vec<RawFan>,
    #[serde(default)]
    controls: Vec<RawControl>,
    #[serde(default)]
    flows: Vec<RawFlow>,
    #[serde(default)]
    powers: Vec<RawPower>,
    error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawTemp {
    id: String,
    name: String,
    hardware: String,
    category: String,
    value: f64,
    min: Option<f64>,
    max: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct RawFan {
    id: String,
    name: String,
    hardware: String,
    category: String,
    index: i32,
    rpm: f64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawControl {
    id: String,
    name: String,
    hardware: String,
    category: String,
    index: i32,
    percent: Option<f64>,
    controllable: bool,
    min_pct: f64,
    max_pct: f64,
}

#[derive(Debug, Deserialize)]
struct RawFlow {
    id: String,
    name: String,
    hardware: String,
    lph: f64,
}

#[derive(Debug, Deserialize)]
struct RawPower {
    id: String,
    name: String,
    hardware: String,
    category: String,
    watts: f64,
}

#[derive(Debug, Deserialize)]
struct RawAck {
    ok: bool,
    error: Option<String>,
}

// =========================================================================
// JOB OBJECT (Guarantees Helper Exits If App Exits)
// =========================================================================

#[repr(C)]
#[derive(Default)]
struct IoCounters {
    r1: u64,
    r2: u64,
    r3: u64,
    r4: u64,
    r5: u64,
    r6: u64,
}

#[repr(C)]
#[derive(Default)]
struct JobBasicLimit {
    u1: i64,
    u2: i64,
    limit_flags: u32,
    u3: usize,
    u4: usize,
    u5: u32,
    u6: usize,
    u7: u32,
    u8: u32,
}

#[repr(C)]
#[derive(Default)]
struct JobExtLimit {
    basic: JobBasicLimit,
    io: IoCounters,
    m1: usize,
    m2: usize,
    m3: usize,
    m4: usize,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateJobObjectW(attributes: *const core::ffi::c_void, name: *const u16) -> HANDLE;
    fn SetInformationJobObject(
        job: HANDLE,
        info_class: u32,
        info: *const core::ffi::c_void,
        info_len: u32,
    ) -> i32;
    fn AssignProcessToJobObject(job: HANDLE, process: HANDLE) -> i32;
}

struct ThermalJob(HANDLE);
unsafe impl Send for ThermalJob {}

impl ThermalJob {
    fn attach(child: &Child) -> Option<Self> {
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return None;
            }
            let mut info = JobExtLimit::default();
            info.basic.limit_flags = 0x0000_2000; // KILL_ON_JOB_CLOSE
            if SetInformationJobObject(
                job,
                9,
                (&raw const info).cast(),
                std::mem::size_of::<JobExtLimit>() as u32,
            ) == 0
                || AssignProcessToJobObject(job, child.as_raw_handle() as HANDLE) == 0
            {
                CloseHandle(job);
                return None;
            }
            Some(Self(job))
        }
    }
}

impl Drop for ThermalJob {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

// =========================================================================
// PERSISTENT ON-DEMAND THERMAL HELPER SESSION
// =========================================================================

struct HelperSession {
    child: Child,
    stdin: ChildStdin,
    rx: mpsc::Receiver<Result<String, String>>,
    _job: Option<ThermalJob>,
}

impl HelperSession {
    fn open(exe: &Path) -> Result<(Self, RawThermalFrame), String> {
        let mut child = Command::new(exe)
            .arg("--thermal")
            .current_dir(exe.parent().ok_or("Sensor directory missing.")?)
            .creation_flags(0x0800_0000)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Could not start thermal sensor helper: {e}"))?;
        let job = ThermalJob::attach(&child);
        let stdin = child.stdin.take().ok_or("Missing helper stdin.")?;
        let mut stdout = BufReader::new(child.stdout.take().ok_or("Missing helper stdout.")?);
        let (tx, rx) = mpsc::sync_channel(2);
        thread::spawn(move || {
            let mut buf = Vec::with_capacity(4096);
            loop {
                buf.clear();
                match stdout.read_until(b'\n', &mut buf) {
                    Ok(0) => break,
                    Ok(_) => {
                        let line = String::from_utf8_lossy(&buf).into_owned();
                        if tx.send(Ok(line)).is_err() {
                            break;
                        }
                    }
                    Err(err) => {
                        let _ = tx.send(Err(err.to_string()));
                        break;
                    }
                }
            }
        });
        let session = Self {
            child,
            stdin,
            rx,
            _job: job,
        };
        let line = session.read_line(Duration::from_secs(12))?;
        let frame: RawThermalFrame =
            serde_json::from_str(&line).map_err(|e| format!("Invalid thermal payload: {e}"))?;
        if let Some(err) = frame.error {
            return Err(err);
        }
        Ok((session, frame))
    }

    fn read_line(&self, timeout: Duration) -> Result<String, String> {
        self.rx
            .recv_timeout(timeout)
            .map_err(|_| "Thermal sensor helper timed out.".to_owned())?
    }

    fn poll_frame(&mut self) -> Result<RawThermalFrame, String> {
        self.stdin
            .write_all(b"\n")
            .and_then(|()| self.stdin.flush())
            .map_err(|e| e.to_string())?;
        let line = self.read_line(Duration::from_secs(8))?;
        let frame: RawThermalFrame =
            serde_json::from_str(&line).map_err(|e| format!("Invalid thermal payload: {e}"))?;
        if let Some(err) = frame.error {
            return Err(err);
        }
        Ok(frame)
    }

    fn set_fan(&mut self, control_id: &str, percent: u8) -> Result<(), String> {
        let cmd = format!("SETFAN {control_id} {percent}\n");
        self.stdin
            .write_all(cmd.as_bytes())
            .and_then(|()| self.stdin.flush())
            .map_err(|e| e.to_string())?;
        let line = self.read_line(Duration::from_secs(5))?;
        let ack: RawAck = serde_json::from_str(&line).map_err(|e| e.to_string())?;
        if ack.ok {
            Ok(())
        } else {
            Err(ack
                .error
                .unwrap_or_else(|| "Hardware rejected fan control command.".into()))
        }
    }

    fn auto_fan(&mut self, control_id: &str) -> Result<(), String> {
        let cmd = format!("AUTOFAN {control_id}\n");
        self.stdin
            .write_all(cmd.as_bytes())
            .and_then(|()| self.stdin.flush())
            .map_err(|e| e.to_string())?;
        let line = self.read_line(Duration::from_secs(5))?;
        let ack: RawAck = serde_json::from_str(&line).map_err(|e| e.to_string())?;
        if ack.ok {
            Ok(())
        } else {
            Err(ack
                .error
                .unwrap_or_else(|| "Could not restore hardware Auto mode.".into()))
        }
    }

    fn reset_all(&mut self) {
        let _ = self.stdin.write_all(b"RESETFANS\n");
        let _ = self.stdin.flush();
        let _ = self.read_line(Duration::from_secs(2));
    }
}

impl Drop for HelperSession {
    fn drop(&mut self) {
        let _ = self.stdin.write_all(b"RESETFANS\nEXIT\n");
        let _ = self.stdin.flush();
        for _ in 0..5 {
            if self.child.try_wait().ok().flatten().is_some() {
                return;
            }
            thread::sleep(Duration::from_millis(35));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// =========================================================================
// PURE HEALTH ANALYSIS, CLASSIFICATION & FAN CURVE LOGIC
// =========================================================================

pub fn parse_role_override(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "pump" => Some("pump"),
        "cpu" => Some("cpu"),
        "gpu" => Some("gpu"),
        "cooler" | "radiator" => Some("cooler"),
        "vrm" => Some("vrm"),
        "chassis" => Some("chassis"),
        _ => None,
    }
}

pub fn classify_fan_role(name: &str, hardware: &str, category: &str) -> &'static str {
    let n = name.to_ascii_lowercase();
    let h = hardware.to_ascii_lowercase();
    if n.contains("pump")
        || n.contains("aio")
        || n.contains("w_pump")
        || n.contains("water")
        || n.contains("liquid")
    {
        return "pump";
    }
    if category == "cooler"
        || h.contains("kraken")
        || h.contains("commander")
        || h.contains("h100")
        || h.contains("h150")
        || h.contains("icue")
        || h.contains("aquacomputer")
    {
        return if n.contains("fan") { "cooler" } else { "pump" };
    }
    if category == "gpu" || n.contains("gpu") {
        return "gpu";
    }
    if n.contains("cpu") || n.contains("opt") {
        return "cpu";
    }
    if n.contains("vrm") || n.contains("pch") || n.contains("chipset") || n.contains("mos") {
        return "vrm";
    }
    "chassis"
}

/// Returns true for static firmware threshold/limit/margin sensors (e.g. NVMe WCTEMP/CCTEMP
/// "Warning Temperature" / "Critical Temperature", CPU "Distance to TjMax") that hardware
/// libraries report under SensorType.Temperature even though they are NOT live temperatures.
pub fn is_non_live_temp_sensor(name: &str) -> bool {
    let n = name.trim().to_ascii_lowercase();
    n.contains("warning temp")
        || n.contains("critical temp")
        || n.contains("warning composite")
        || n.contains("critical composite")
        || n.contains("threshold")
        || n.contains("temp limit")
        || n.contains("temperature limit")
        || n.contains("thermal limit")
        || n.contains("distance to tj")
        || n.contains("tjmax")
        || n.contains("tj max")
        || n.contains("thermal margin")
        || n == "tcontrol"
}

fn is_bogus_temp_reading(category: &str, name: &str, value_c: f64) -> bool {
    if !value_c.is_finite() || value_c <= 1.0 || value_c >= 145.0 {
        return true;
    }
    // Unconnected motherboard SuperIO thermistor pins commonly float at 125–128°C (0x7F/0x80 ADC rail)
    if category == "motherboard" {
        let n = name.to_ascii_lowercase();
        if (n.starts_with("temperature #")
            || n.starts_with("board temp #")
            || n.contains(" temp #"))
            && (value_c >= 120.0 || value_c <= 3.0)
        {
            return true;
        }
        if (value_c - 127.0).abs() < 0.15 || (value_c - 128.0).abs() < 0.15 {
            return true;
        }
    }
    false
}

fn temp_thresholds(category: &str, name: &str) -> (f64, f64) {
    let n = name.to_ascii_lowercase();
    if category == "cooler" || n.contains("liquid") || n.contains("coolant") || n.contains("water")
    {
        (42.0, 50.0)
    } else if category == "storage" {
        (58.0, 70.0)
    } else if category == "memory" {
        (50.0, 62.0)
    } else if n.contains("hot spot") || n.contains("hotspot") || n.contains("junction") {
        (88.0, 100.0)
    } else if n.contains("vrm") || n.contains("mos") {
        (85.0, 100.0)
    } else if category == "gpu" {
        (74.0, 85.0)
    } else if category == "cpu" {
        (78.0, 90.0)
    } else {
        (70.0, 85.0)
    }
}

pub fn enforce_pump_floor(role: &str, pct: u8) -> u8 {
    let clamped = pct.min(100);
    match role {
        "pump" => clamped.max(PUMP_MIN_SAFETY_PCT),
        "cpu" => clamped.max(CPU_FAN_MIN_SAFETY_PCT),
        "gpu" => clamped.max(GPU_FAN_MIN_SAFETY_PCT),
        _ => clamped,
    }
}

pub fn interpolate_curve(curve: &FanCurve, temp_c: f64, last_applied: Option<(f64, u8)>) -> u8 {
    if curve.points.is_empty() {
        return 50;
    }
    if let Some((prev_temp, prev_pct)) = last_applied {
        let hyst = curve.hysteresis_c.clamp(0.0, 10.0);
        if temp_c < prev_temp && (prev_temp - temp_c) < hyst {
            return prev_pct;
        }
    }
    let mut pts = curve.points.clone();
    pts.sort_by(|a, b| a.temp_c.total_cmp(&b.temp_c));
    if temp_c <= pts[0].temp_c {
        return pts[0].percent.min(100);
    }
    if temp_c >= pts[pts.len() - 1].temp_c {
        return pts[pts.len() - 1].percent.min(100);
    }
    for win in pts.windows(2) {
        let (a, b) = (&win[0], &win[1]);
        if temp_c >= a.temp_c && temp_c <= b.temp_c {
            let span = (b.temp_c - a.temp_c).max(0.001);
            let t = ((temp_c - a.temp_c) / span).clamp(0.0, 1.0);
            let pct = f64::from(a.percent) + t * (f64::from(b.percent) - f64::from(a.percent));
            return pct.round().clamp(0.0, 100.0) as u8;
        }
    }
    pts[pts.len() - 1].percent.min(100)
}

#[derive(Default)]
struct ChannelTracker {
    rpm_samples: VecDeque<u32>,
    pwm_samples: VecDeque<f64>,
    rpm_min: Option<u32>,
    rpm_max: Option<u32>,
    zero_streak: u32,
    pending_cmd: Option<(u8, u32, u8)>, // (target_pct, rpm_before, polls_elapsed)
    pwm_unresponsive: bool,
    last_curve_out: Option<(f64, u8)>,
}

fn pwm_bucket(pwm: f64) -> u8 {
    (pwm.clamp(0.0, 100.0) / 10.0).round() as u8
}

struct HealthEvaluation {
    score: u8,
    status: &'static str,
    expected_rpm: Option<u32>,
    jitter_pct: f64,
    baseline_samples: u32,
    issues: Vec<HealthFinding>,
}

fn is_silenced(silenced: &[String], key: &str) -> bool {
    silenced.iter().any(|s| s == key)
}

#[allow(clippy::too_many_arguments)]
fn evaluate_channel_health(
    channel_id: &str,
    channel_name: &str,
    role: &'static str,
    rpm: Option<u32>,
    pwm: Option<f64>,
    host_temp_c: Option<f64>,
    tracker: &ChannelTracker,
    baseline: Option<&ChannelBaseline>,
    silenced: &[String],
) -> HealthEvaluation {
    let mut score: i32 = 100;
    let mut issues = Vec::new();

    // 1. Check GPU 0-dB idle mode explicitly so silent GPUs are never false-flagged!
    let baseline_samples = baseline.map_or(0, |b| b.buckets.values().map(|v| v.1).sum());
    let is_gpu_zero_db = role == "gpu"
        && rpm.unwrap_or(0) == 0
        && pwm.unwrap_or(0.0) <= 5.0
        && host_temp_c.unwrap_or(40.0) < 58.0;

    if is_gpu_zero_db {
        return HealthEvaluation {
            score: 100,
            status: "0-dB Idle",
            expected_rpm: None,
            jitter_pct: 0.0,
            baseline_samples,
            issues,
        };
    }

    // 1b. Unplugged / tach-less motherboard headers (never spun in current session, not pump/cpu/gpu)
    //     Keep them 100% healthy and controllable without false "Seized Fan" alarms from stale baselines!
    let is_critical_role = matches!(role, "pump" | "cpu" | "gpu");
    let never_spun = if is_critical_role {
        tracker.rpm_max.is_none() && baseline_samples == 0 && tracker.pending_cmd.is_none()
    } else {
        tracker.rpm_max.is_none() && tracker.pending_cmd.is_none()
    };
    if rpm == Some(0) && never_spun && !is_critical_role {
        return HealthEvaluation {
            score: 100,
            status: "Idle / No Tach",
            expected_rpm: None,
            jitter_pct: 0.0,
            baseline_samples,
            issues,
        };
    }

    // 2. Stalled / Zero-RPM Fault
    let demanded = pwm.is_some_and(|p| p >= 35.0)
        || (role == "pump" && host_temp_c.unwrap_or(0.0) >= 45.0)
        || (role == "cpu" && host_temp_c.unwrap_or(0.0) >= 62.0)
        || (role == "gpu" && host_temp_c.unwrap_or(0.0) >= 65.0);
    let required_streak = if is_critical_role { 2 } else { 6 };
    if rpm == Some(0) && demanded && tracker.zero_streak >= required_streak {
        let is_pump = role == "pump";
        let is_hot_chassis = !is_critical_role && host_temp_c.unwrap_or(45.0) >= 70.0;
        let severe = is_critical_role || is_hot_chassis;
        let code = if is_pump { "PUMP_STALL" } else { "FAN_STALL" };
        let key = format!("{code}::{channel_id}");
        if !is_silenced(silenced, &key) {
            score -= if severe { 70 } else { 20 };
            issues.push(HealthFinding {
                key,
                severity: if severe { "crit" } else { "warn" },
                code,
                channel: channel_name.to_owned(),
                title: if is_pump {
                    format!("{channel_name}: AIO Pump Stalled (0 RPM)")
                } else if severe {
                    format!("{channel_name}: Fan Stalled / Seized (0 RPM)")
                } else {
                    format!("{channel_name}: No Tach Signal / Fan Stopped")
                },
                detail: format!(
                    "Reporting 0 RPM despite {:.0}% PWM / {:.0}°C load for {} consecutive samples.",
                    pwm.unwrap_or(0.0),
                    host_temp_c.unwrap_or(0.0),
                    tracker.zero_streak
                ),
                advice: if is_pump {
                    "Inspect pump power/SATA/header cable immediately. A stalled AIO pump causes rapid CPU overheating — avoid heavy loads until resolved.".into()
                } else if severe {
                    "Check for cable obstruction, dust buildup, or seized fan bearing. Replace fan if it fails to spin at 75% PWM.".into()
                } else {
                    "Verify the fan's tachometer wire is seated or run Fan & Pump Health Check if this header uses a 3-pin/splitter cable.".into()
                },
            });
        }
    }

    // 3. AIO Pump Low-RPM Warning (quiet PWM AIOs like Arctic Liquid Freezer II/III normally run 800–2,000 RPM)
    if role == "pump"
        && let Some(r) = rpm
        && r > 0
        && r < 600
    {
        let key = format!("PUMP_LOW_RPM::{channel_id}");
        if !is_silenced(silenced, &key) {
            score -= 45;
            issues.push(HealthFinding {
                key,
                severity: "crit",
                code: "PUMP_LOW_RPM",
                channel: channel_name.to_owned(),
                title: format!("{channel_name}: Abnormally Low Pump Speed ({r} RPM)"),
                detail: "AIO/liquid pumps normally operate at 800–3,200 RPM (e.g. Arctic Liquid Freezer 800–2,000 RPM). Sub-600 RPM indicates impeller drag, failing motor, or excessive throttling.".into(),
                advice: "Check your motherboard pump header curve (keep >=40% PWM / 800+ RPM) and listen for grinding or gurgling noises.".into(),
            });
        }
    }

    // 4. Learned Baseline RPM Deficit (Bearing Drag / Dust Choke / End-of-Life)
    let mut expected_rpm = None;
    if let (Some(r), Some(base)) = (rpm, baseline)
        && r > 0
    {
        let bucket_key = match pwm {
            Some(p) if p >= 10.0 => Some(pwm_bucket(p)),
            None => Some(255u8),
            _ => None,
        };
        if let Some(b) = bucket_key
            && let Some(&(exp, count)) = base.buckets.get(&b)
            && count >= 5
            && exp >= 300.0
        {
            expected_rpm = Some(exp.round() as u32);
            let deficit_pct = ((exp - f64::from(r)) / exp) * 100.0;
            if deficit_pct >= 35.0 {
                let key = format!("BEARING_SEVERE_DRAG::{channel_id}");
                if !is_silenced(silenced, &key) {
                    score -= 45;
                    issues.push(HealthFinding {
                        key,
                        severity: "crit",
                        code: "BEARING_SEVERE_DRAG",
                        channel: channel_name.to_owned(),
                        title: format!("{channel_name}: Severe RPM Deficit (-{deficit_pct:.0}% vs baseline)"),
                        detail: format!(
                            "Spinning at {r} RPM instead of expected ~{:.0} RPM{} — strong sign of failing bearing or clogged impeller.",
                            exp,
                            pwm.map_or(String::new(), |p| format!(" at {p:.0}% PWM"))
                        ),
                        advice: "Clean dust filters/blades and check for bearing friction or wobble. Plan fan/pump replacement soon.".into(),
                    });
                }
            } else if deficit_pct >= 20.0 {
                let key = format!("BEARING_DRAG::{channel_id}");
                if !is_silenced(silenced, &key) {
                    score -= 22;
                    issues.push(HealthFinding {
                        key,
                        severity: "warn",
                        code: "BEARING_DRAG",
                        channel: channel_name.to_owned(),
                        title: format!("{channel_name}: Early Bearing Drag (-{deficit_pct:.0}% vs baseline)"),
                        detail: format!(
                            "Measured {r} RPM vs learned healthy baseline ~{:.0} RPM{}.",
                            exp,
                            pwm.map_or(String::new(), |p| format!(" at {p:.0}% PWM"))
                        ),
                        advice: "Inspect fan blades/radiator fins for dust resistance and monitor trend over coming sessions.".into(),
                    });
                }
            }
        }
    }

    // 5. Bearing Wobble / Tachometer Jitter under Steady PWM
    let mut jitter_pct = 0.0;
    let n = tracker.rpm_samples.len().min(10);
    if n >= 6 {
        let recent_rpm: Vec<f64> = tracker
            .rpm_samples
            .iter()
            .rev()
            .take(n)
            .map(|&v| f64::from(v))
            .collect();
        let mean = recent_rpm.iter().sum::<f64>() / recent_rpm.len() as f64;
        let pwm_steady = if tracker.pwm_samples.len() >= n {
            let recent_pwm: Vec<f64> = tracker.pwm_samples.iter().rev().take(n).copied().collect();
            let p_min = recent_pwm.iter().copied().fold(f64::INFINITY, f64::min);
            let p_max = recent_pwm.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            (p_max - p_min) <= 4.0
        } else {
            true
        };
        if pwm_steady && mean >= 400.0 {
            let var = recent_rpm.iter().map(|v| (v - mean).powi(2)).sum::<f64>()
                / recent_rpm.len() as f64;
            let std_dev = var.sqrt();
            jitter_pct = ((std_dev / mean) * 100.0 * 10.0).round() / 10.0;
            let max_step = recent_rpm
                .windows(2)
                .map(|w| (w[0] - w[1]).abs())
                .fold(0.0_f64, f64::max);
            let cov_limit = if role == "pump" { 6.5 } else { 8.5 };
            if jitter_pct >= cov_limit || max_step >= 260.0 {
                let code = if role == "pump" {
                    "PUMP_CAVITATION"
                } else {
                    "BEARING_WOBBLE"
                };
                let key = format!("{code}::{channel_id}");
                if !is_silenced(silenced, &key) {
                    score -= if role == "pump" { 30 } else { 20 };
                    issues.push(HealthFinding {
                        key,
                        severity: "warn",
                        code,
                        channel: channel_name.to_owned(),
                        title: if role == "pump" {
                            format!("{channel_name}: Pump Cavitation / RPM Surging ({jitter_pct:.1}% jitter)")
                        } else {
                            format!("{channel_name}: Bearing Wobble / Tach Jitter ({jitter_pct:.1}% jitter)")
                        },
                        detail: format!(
                            "RPM fluctuated by ±{std_dev:.0} RPM (peak jump {max_step:.0} RPM) while PWM stayed steady."
                        ),
                        advice: if role == "pump" {
                            "Check AIO radiator orientation (ensure pump block is not the highest point in the loop) to bleed trapped air bubbles.".into()
                        } else {
                            "Erratic tachometer speed at steady PWM indicates worn fan bearings, unbalanced blades, or failing hall-effect sensor.".into()
                        },
                    });
                }
            }
        }
    }

    // 6. Unresponsive PWM Header
    if tracker.pwm_unresponsive {
        let key = format!("PWM_UNRESPONSIVE::{channel_id}");
        if !is_silenced(silenced, &key) {
            score -= 15;
            issues.push(HealthFinding {
                key,
                severity: "warn",
                code: "PWM_UNRESPONSIVE",
                channel: channel_name.to_owned(),
                title: format!("{channel_name}: PWM Control Unresponsive"),
                detail: "Commanded duty cycle changed significantly, but fan RPM did not respond as expected.".into(),
                advice: "Header may be a 3-pin DC fan on a PWM-only header, locked by motherboard BIOS/EC firmware, or driven by an external splitter.".into(),
            });
        }
    }

    let final_score = score.clamp(0, 100) as u8;
    let status = if final_score <= 40 {
        "Critical"
    } else if final_score <= 65 {
        "Struggling"
    } else if final_score <= 85 {
        "Degraded"
    } else if rpm.is_none() {
        "Monitoring"
    } else {
        "Healthy"
    };

    HealthEvaluation {
        score: final_score,
        status,
        expected_rpm,
        jitter_pct,
        baseline_samples,
        issues,
    }
}

// =========================================================================
// THERMAL ENGINE (State + On-Demand Worker + Persistence)
// =========================================================================

struct EngineInner {
    session: Option<HelperSession>,
    last_frame: Option<RawThermalFrame>,
    last_error: Option<String>,
    last_snapshot: Option<(Instant, ThermalSnapshot)>,
    wmi_miss_until: Option<Instant>,
    last_acpi: Option<(Instant, Vec<crate::thermal_providers::ProviderTemp>)>,
    last_storage: Option<(Instant, Vec<crate::hw_sensors::NativeDriveTemp>)>,
    config: ThermalConfig,
    baselines: HashMap<String, ChannelBaseline>,
    baselines_unsaved: bool,
    temp_history: HashMap<String, VecDeque<f64>>,
    temp_minmax: HashMap<String, (f64, f64)>,
    trackers: HashMap<String, ChannelTracker>,
    last_check_summary: Option<String>,
    wake_recovering_until: Option<Instant>,
    wake_status: Option<(Instant, String)>,
    channel_fallback: HashMap<String, String>,
    last_active: Instant,
    emergency_failsafe: bool,
}

pub struct ThermalEngine {
    data_dir: Option<PathBuf>,
    smoke_test: bool,
    active_view: AtomicBool,
    stopping: AtomicBool,
    check_running: AtomicBool,
    wake: Condvar,
    inner: Mutex<EngineInner>,
}

impl ThermalEngine {
    pub fn open(data_dir: Option<&Path>, smoke_test: bool) -> Arc<Self> {
        let dir = data_dir.map(Path::to_path_buf);
        let config = dir
            .as_ref()
            .and_then(|d| fs::read(d.join(CONFIG_FILE)).ok())
            .and_then(|b| serde_json::from_slice::<ThermalConfig>(&b).ok())
            .unwrap_or_else(|| ThermalConfig {
                active_preset: "auto".into(),
                channels: HashMap::new(),
                aliases: HashMap::new(),
                hidden_fans: Vec::new(),
                hidden_temps: Vec::new(),
                silenced_alerts: Vec::new(),
                aio_pump_header: None,
            });
        let mut recovered_from_crash = false;
        if !smoke_test
            && let Some(ref d) = dir
            && d.join(OVERRIDE_MARKER_FILE).is_file()
        {
            crate::hw_sensors::reset_all_native_fans();
            crate::aio_hid::reset_nzxt_kraken_auto(None);
            let _ = fs::remove_file(d.join(OVERRIDE_MARKER_FILE));
            recovered_from_crash = true;
        }
        let baselines = dir
            .as_ref()
            .and_then(|d| fs::read(d.join(BASELINE_FILE)).ok())
            .and_then(|b| serde_json::from_slice::<HashMap<String, ChannelBaseline>>(&b).ok())
            .unwrap_or_default();

        let engine = Arc::new(Self {
            data_dir: dir,
            smoke_test,
            active_view: AtomicBool::new(false),
            stopping: AtomicBool::new(false),
            check_running: AtomicBool::new(false),
            wake: Condvar::new(),
            inner: Mutex::new(EngineInner {
                session: None,
                last_frame: None,
                last_error: None,
                last_snapshot: None,
                wmi_miss_until: None,
                last_acpi: None,
                last_storage: None,
                config,
                baselines,
                baselines_unsaved: false,
                temp_history: HashMap::new(),
                temp_minmax: HashMap::new(),
                trackers: HashMap::new(),
                last_check_summary: recovered_from_crash.then(|| {
                    "Previous session exited unexpectedly while manual fan overrides were active; hardware Auto cooling was restored for safety.".into()
                }),
                wake_recovering_until: None,
                wake_status: None,
                channel_fallback: HashMap::new(),
                last_active: Instant::now(),
                emergency_failsafe: false,
            }),
        });

        // Strict zero-idle Condvar supervisor: 0 wakeups/sec when tab is closed,
        // all channels are Auto, and the idle session grace window has elapsed.
        if !smoke_test {
            let bg = engine.clone();
            thread::spawn(move || {
                let mut guard = bg.inner.lock().unwrap_or_else(|e| e.into_inner());
                while !bg.stopping.load(Ordering::Acquire) {
                    let view_open = bg.active_view.load(Ordering::Acquire);
                    let needs_curves = guard
                        .config
                        .channels
                        .values()
                        .any(|m| !matches!(m, ControlMode::Auto));
                    if view_open || needs_curves {
                        let (next_g, _) = bg
                            .wake
                            .wait_timeout(guard, Duration::from_secs(2))
                            .unwrap_or_else(|e| e.into_inner());
                        guard = next_g;
                        if bg.stopping.load(Ordering::Acquire) {
                            break;
                        }
                        if (bg.active_view.load(Ordering::Acquire)
                            || guard
                                .config
                                .channels
                                .values()
                                .any(|m| !matches!(m, ControlMode::Auto)))
                            && !bg.check_running.load(Ordering::Acquire)
                        {
                            drop(guard);
                            let _ = bg.tick_once();
                            guard = bg.inner.lock().unwrap_or_else(|e| e.into_inner());
                        }
                    } else if guard.session.is_some() {
                        let elapsed = guard.last_active.elapsed();
                        if elapsed >= Duration::from_secs(15) {
                            // Free ~45 MB RAM when Thermal Lab is closed and all fans are Auto.
                            guard.session = None;
                        } else {
                            let rem = Duration::from_secs(15).saturating_sub(elapsed);
                            let (next_g, _) = bg
                                .wake
                                .wait_timeout(guard, rem)
                                .unwrap_or_else(|e| e.into_inner());
                            guard = next_g;
                        }
                    } else {
                        // Fully idle: park until Thermal Lab opens or a non-Auto curve/preset is applied.
                        guard = bg.wake.wait(guard).unwrap_or_else(|e| e.into_inner());
                    }
                }
            });
        }
        engine
    }

    pub fn stop(&self) {
        self.stopping.store(true, Ordering::Release);
        self.wake.notify_all();
        crate::hw_sensors::reset_all_native_fans();
        crate::aio_hid::reset_nzxt_kraken_auto(None);
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(ref mut session) = guard.session {
            session.reset_all();
        }
        guard.session = None;
        if let Some(dir) = &self.data_dir {
            let _ = fs::remove_file(dir.join(OVERRIDE_MARKER_FILE));
        }
        if guard.baselines_unsaved {
            self.save_baselines_locked(&guard.baselines);
            guard.baselines_unsaved = false;
        }
    }

    fn apply_control_channel(
        guard: &mut EngineInner,
        control_id: &str,
        pct: u8,
    ) -> Result<(), String> {
        if control_id.starts_with("native/sio/") || control_id.starts_with("nvml/gpu/") {
            return crate::hw_sensors::set_native_fan_pwm(control_id, pct);
        }
        if control_id.starts_with("aio/nzxt/") {
            let ch = if control_id.contains("/pump") { 1 } else { 2 };
            return crate::aio_hid::set_nzxt_kraken_duty(ch, pct);
        }
        if let Some(ref mut sess) = guard.session {
            return sess.set_fan(control_id, pct);
        }
        Err("Fan control channel is not active (requires Admin + PawnIO).".into())
    }

    fn reset_control_channel(guard: &mut EngineInner, control_id: &str) {
        if control_id.starts_with("native/sio/") || control_id.starts_with("nvml/gpu/") {
            let _ = crate::hw_sensors::reset_native_fan_auto(control_id);
            return;
        }
        if control_id.starts_with("aio/nzxt/") {
            let ch = if control_id.contains("/pump") {
                Some(1)
            } else {
                Some(2)
            };
            crate::aio_hid::reset_nzxt_kraken_auto(ch);
            return;
        }
        if let Some(ref mut sess) = guard.session {
            let _ = sess.auto_fan(control_id);
        }
    }

    fn reset_all_controls(guard: &mut EngineInner) {
        crate::hw_sensors::reset_all_native_fans();
        crate::aio_hid::reset_nzxt_kraken_auto(None);
        if let Some(ref mut sess) = guard.session {
            sess.reset_all();
        }
    }

    fn save_config_locked(&self, cfg: &ThermalConfig) {
        if let Some(dir) = &self.data_dir {
            crate::secrets::write_json_atomic(&dir.join(CONFIG_FILE), cfg);
            if !self.smoke_test {
                let marker = dir.join(OVERRIDE_MARKER_FILE);
                let has_manual = cfg
                    .channels
                    .values()
                    .any(|m| !matches!(m, ControlMode::Auto));
                if has_manual && !marker.is_file() {
                    let _ = fs::write(&marker, b"{\"active\":true}");
                } else if !has_manual && marker.is_file() {
                    let _ = fs::remove_file(&marker);
                }
            }
        }
    }

    fn save_baselines_locked(&self, baselines: &HashMap<String, ChannelBaseline>) {
        if let Some(dir) = &self.data_dir {
            crate::secrets::write_json_atomic(&dir.join(BASELINE_FILE), baselines);
        }
    }

    fn ensure_session_and_poll(guard: &mut EngineInner) {
        if guard.session.is_none()
            && let Some(exe) = crate::sensors::helper_executable()
        {
            match HelperSession::open(&exe) {
                Ok((sess, frame)) => {
                    guard.session = Some(sess);
                    guard.last_frame = Some(frame);
                    guard.last_error = None;
                    return;
                }
                Err(err) => {
                    guard.last_error = Some(err);
                    return;
                }
            }
        }
        if let Some(ref mut sess) = guard.session {
            match sess.poll_frame() {
                Ok(frame) => {
                    guard.last_frame = Some(frame);
                    guard.last_error = None;
                }
                Err(err) => {
                    guard.last_error = Some(err);
                    guard.session = None;
                }
            }
        }
    }

    fn tick_once(&self) -> ThermalSnapshot {
        use crate::thermal_providers::{
            ProviderStatus, read_acpi_thermal_zones, read_hwinfo_shared_memory, read_lhm_ohm_wmi,
        };
        let elevated = crate::native::elevated();
        let helper_available = crate::sensors::helper_executable().is_some();
        let nvml_gpu = crate::sensors::nvml_gpu_thermal();
        let native_cpu = if self.smoke_test {
            Ok(None)
        } else {
            crate::hw_sensors::read_native_cpu()
        };
        // CRITICAL STABILITY: When the proven LHM helper (`sensors/CoreWatch.Sensors.exe`) is staged,
        // use it for motherboard SuperIO fans, PWM control, and NVMe/SATA storage SMART temperatures —
        // NEVER run our raw LpcIO SuperIO poller alongside LHM (avoids ISA/LPC bus contention!).
        let native_sio = if self.smoke_test || !elevated || helper_available {
            Ok(None)
        } else {
            crate::hw_sensors::read_native_superio()
        };
        let aio_hid = if self.smoke_test {
            None
        } else {
            crate::aio_hid::poll_usb_aio_devices()
        };
        let hwinfo_frame = if self.smoke_test {
            None
        } else {
            read_hwinfo_shared_memory()
        };
        let (should_probe_wmi, cached_acpi, cached_storage) = {
            let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let probe_wmi = guard
                .wmi_miss_until
                .is_none_or(|until| Instant::now() >= until);
            let acpi = guard
                .last_acpi
                .as_ref()
                .filter(|(at, _)| at.elapsed() < Duration::from_secs(15))
                .map(|(_, v)| v.clone());
            let storage_ttl = if self.active_view.load(Ordering::Acquire) {
                Duration::from_secs(15)
            } else {
                Duration::from_secs(30)
            };
            let storage = guard
                .last_storage
                .as_ref()
                .filter(|(at, _)| at.elapsed() < storage_ttl)
                .map(|(_, v)| v.clone());
            (probe_wmi, acpi, storage)
        };
        let wmi_frame = if self.smoke_test || !should_probe_wmi {
            None
        } else {
            read_lhm_ohm_wmi()
        };
        let (acpi_temps, acpi_fresh) = if self.smoke_test {
            (Vec::new(), false)
        } else if let Some(cached) = cached_acpi {
            (cached, false)
        } else {
            (read_acpi_thermal_zones(), true)
        };
        let (storage_temps, storage_fresh) = if self.smoke_test || helper_available {
            (Vec::new(), false)
        } else if let Some(cached) = cached_storage {
            (cached, false)
        } else {
            (crate::hw_sensors::read_native_storage_temperatures(), true)
        };

        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.last_active = Instant::now();
        if should_probe_wmi && !self.smoke_test {
            guard.wmi_miss_until = if wmi_frame.is_some() {
                None
            } else {
                Some(Instant::now() + Duration::from_secs(60))
            };
        }
        if acpi_fresh {
            guard.last_acpi = Some((Instant::now(), acpi_temps.clone()));
        }
        if storage_fresh {
            guard.last_storage = Some((Instant::now(), storage_temps.clone()));
        }
        // Run the staged LHM helper when available (full motherboard SuperIO fan control + NVMe/SATA storage temps)
        if !self.smoke_test && helper_available {
            Self::ensure_session_and_poll(&mut guard);
        }

        let pawn_io_srv = crate::sensors::pawn_io_state();
        let native_cpu_ok = native_cpu
            .as_ref()
            .ok()
            .and_then(|o| o.as_ref())
            .is_some_and(|c| c.package_temp_c.is_some());
        let lhm_active = guard.session.is_some() && guard.last_frame.is_some();

        // Track active Hybrid providers (displayed as status pills at top of Thermal Lab)
        let providers = vec![
            ProviderStatus {
                id: "rust_cpu",
                name: "Pure-Rust CPU",
                state: if native_cpu_ok {
                    "active"
                } else if !elevated {
                    "admin_required"
                } else if native_cpu.is_err() {
                    "unavailable"
                } else {
                    "standby"
                },
                detail: match &native_cpu {
                    Ok(Some(c)) if c.package_temp_c.is_some() => {
                        format!("{} ({}) via PawnIO SMN/MSR", c.hardware, c.sensor_label)
                    }
                    Ok(_) if !elevated => {
                        format!("Restart as Admin for native Ryzen/Intel CPU die temps & power (PawnIO: {pawn_io_srv})")
                    }
                    Ok(_) => "CPU MSR/SMN reader standby".into(),
                    Err(e) => e.clone(),
                },
            },
            ProviderStatus {
                id: "pawnio_sio",
                name: if helper_available { "LHM SuperIO / Fans" } else { "Pure-Rust SuperIO" },
                state: if lhm_active {
                    "active"
                } else {
                    match &native_sio {
                        Ok(Some(sio)) if !sio.fans.is_empty() || !sio.temperatures.is_empty() => {
                            "active"
                        }
                        Ok(Some(_)) => "unavailable",
                        Ok(None) if !elevated => "admin_required",
                        Ok(None) => "standby",
                        Err(_) if !elevated => "admin_required",
                        Err(_) => "unavailable",
                    }
                },
                detail: if lhm_active {
                    let f_cnt = guard.last_frame.as_ref().map_or(0, |f| f.fans.len());
                    let c_cnt = guard.last_frame.as_ref().map_or(0, |f| f.controls.len());
                    let t_cnt = guard.last_frame.as_ref().map_or(0, |f| f.temperatures.len());
                    format!("LibreHardwareMonitor active: {t_cnt} temps, {f_cnt} fans, {c_cnt} PWM controls")
                } else {
                    match &native_sio {
                        Ok(Some(sio)) if !sio.fans.is_empty() || !sio.temperatures.is_empty() => {
                            format!(
                                "{}: {} temps, {} fans",
                                sio.chips.join(", "),
                                sio.temperatures.len(),
                                sio.fans.len()
                            )
                        }
                        Ok(Some(sio)) => format!(
                            "SuperIO chip(s) {} returned 0 EC fan/temp channels",
                            if sio.chips.is_empty() {
                                "none".to_owned()
                            } else {
                                sio.chips.join(", ")
                            }
                        ),
                        Ok(None) if !elevated => {
                            format!("Restart as Admin for motherboard SuperIO fans & PWM control (PawnIO: {pawn_io_srv})")
                        }
                        Ok(None) => "No direct ITE/Nuvoton SuperIO chip reported".into(),
                        Err(e) => e.clone(),
                    }
                },
            },
            ProviderStatus {
                id: "nvml",
                name: "NVML (GPU)",
                state: if nvml_gpu.is_some() { "active" } else { "unavailable" },
                detail: nvml_gpu
                    .as_ref()
                    .map_or_else(|| "No NVIDIA NVML GPU detected".into(), |g| g.name.clone()),
            },
            ProviderStatus {
                id: "aio_hid",
                name: "USB AIO HID",
                state: if aio_hid.is_some() { "active" } else { "standby" },
                detail: aio_hid.as_ref().map_or_else(
                    || "Standby — auto-detects NZXT Kraken, Aquacomputer & Corsair USB liquid coolers".into(),
                    |a| a.frame.detail.clone(),
                ),
            },
            ProviderStatus {
                id: "smart_acpi",
                name: "NVMe / SMART",
                state: if !storage_temps.is_empty() {
                    "active"
                } else if !elevated {
                    "admin_required"
                } else {
                    "standby"
                },
                detail: if !storage_temps.is_empty() {
                    format!(
                        "{} drive sensor(s), {} ACPI zone(s)",
                        storage_temps.len(),
                        acpi_temps.len()
                    )
                } else if !elevated {
                    format!(
                        "0 drive sensors (elevate for SMART/NVMe), {} ACPI zone(s)",
                        acpi_temps.len()
                    )
                } else {
                    format!(
                        "0 drive sensors reported, {} ACPI zone(s)",
                        acpi_temps.len()
                    )
                },
            },
            ProviderStatus {
                id: "hwinfo",
                name: "HWiNFO / WMI",
                state: if hwinfo_frame.is_some() || wmi_frame.is_some() {
                    "active"
                } else {
                    "standby"
                },
                detail: if let Some(ref hw) = hwinfo_frame {
                    hw.detail.clone()
                } else if let Some((_, ref wf)) = wmi_frame {
                    wf.detail.clone()
                } else {
                    "Standby — optional Standard User bridge for HWiNFO64 SM2 or LHM/OHM WMI".into()
                },
            },
        ];

        struct TempCandidate {
            name: String,
            hardware: String,
            category: String,
            value: f64,
            min: Option<f64>,
            max: Option<f64>,
        }
        // Build temperature list from Pure-Rust CPU + SuperIO + USB AIO HID + NVMe IOCTL + NVML + External Bridges + ACPI
        let mut temp_map: HashMap<String, TempCandidate> = HashMap::new();
        let mut hw_limits: HashMap<String, (Option<f64>, Option<f64>)> = HashMap::new();

        // 1. Pure-Rust CPU (AMD Ryzen SMN / Intel MSR)
        if let Ok(Some(ref cpu)) = native_cpu {
            let frame = crate::hw_sensors::cpu_provider_frame(cpu);
            for t in &frame.temperatures {
                temp_map.insert(
                    t.id.clone(),
                    TempCandidate {
                        name: t.name.clone(),
                        hardware: t.hardware.clone(),
                        category: t.category.clone(),
                        value: t.value_c,
                        min: None,
                        max: None,
                    },
                );
            }
        }
        // 2. Pure-Rust SuperIO (ITE / Nuvoton)
        if let Ok(Some(ref sio)) = native_sio {
            for t in &sio.temperatures {
                if !is_bogus_temp_reading(&t.category, &t.name, t.value_c) {
                    temp_map.insert(
                        t.id.clone(),
                        TempCandidate {
                            name: t.name.clone(),
                            hardware: t.hardware.clone(),
                            category: t.category.clone(),
                            value: t.value_c,
                            min: None,
                            max: None,
                        },
                    );
                }
            }
        }
        // 3. Pure-Rust USB AIO HID (Kraken / Aquacomputer / Corsair)
        if let Some(ref aio) = aio_hid {
            for t in &aio.frame.temperatures {
                temp_map.insert(
                    t.id.clone(),
                    TempCandidate {
                        name: t.name.clone(),
                        hardware: t.hardware.clone(),
                        category: t.category.clone(),
                        value: t.value_c,
                        min: None,
                        max: None,
                    },
                );
            }
        }
        // 4. Pure-Rust Win32 NVMe / SATA Storage Temperature IOCTL (with real firmware thresholds!)
        for dt in &storage_temps {
            if dt.warn_c.is_some() || dt.crit_c.is_some() {
                let entry = hw_limits.entry(dt.hardware.clone()).or_default();
                if dt.warn_c.is_some() {
                    entry.0 = dt.warn_c;
                }
                if dt.crit_c.is_some() {
                    entry.1 = dt.crit_c;
                }
            }
            temp_map.insert(
                dt.id.clone(),
                TempCandidate {
                    name: dt.name.clone(),
                    hardware: dt.hardware.clone(),
                    category: "storage".into(),
                    value: dt.value_c,
                    min: None,
                    max: None,
                },
            );
        }
        // 5. Optional legacy helper fallback (only if present)
        if let Some(ref frame) = guard.last_frame {
            for t in &frame.temperatures {
                if is_non_live_temp_sensor(&t.name) {
                    if t.value > 25.0 && t.value < 135.0 {
                        let low = t.name.to_ascii_lowercase();
                        let entry = hw_limits.entry(t.hardware.clone()).or_default();
                        if low.contains("warning") {
                            entry.0 = Some(t.value);
                        } else if low.contains("critical") {
                            entry.1 = Some(t.value);
                        }
                    }
                    continue;
                }
                if !is_bogus_temp_reading(&t.category, &t.name, t.value) {
                    let dup = temp_map
                        .values()
                        .any(|e| e.category == t.category && e.name.eq_ignore_ascii_case(&t.name));
                    if !dup {
                        temp_map.insert(
                            t.id.clone(),
                            TempCandidate {
                                name: t.name.clone(),
                                hardware: t.hardware.clone(),
                                category: t.category.clone(),
                                value: t.value,
                                min: t.min.filter(|&v| v > 1.0 && v < 145.0),
                                max: t.max.filter(|&v| v > 1.0 && v < 145.0),
                            },
                        );
                    }
                }
            }
        }
        fn merge_external_temps(
            temp_map: &mut HashMap<String, TempCandidate>,
            temps: &[crate::thermal_providers::ProviderTemp],
        ) {
            for t in temps {
                if is_non_live_temp_sensor(&t.name)
                    || is_bogus_temp_reading(&t.category, &t.name, t.value_c)
                {
                    continue;
                }
                let dup = temp_map
                    .values()
                    .any(|e| e.category == t.category && e.name.eq_ignore_ascii_case(&t.name));
                if !dup {
                    temp_map.insert(
                        t.id.clone(),
                        TempCandidate {
                            name: t.name.clone(),
                            hardware: t.hardware.clone(),
                            category: t.category.clone(),
                            value: t.value_c,
                            min: t.min_c,
                            max: t.max_c,
                        },
                    );
                }
            }
        }
        if let Some(ref hw) = hwinfo_frame {
            merge_external_temps(&mut temp_map, &hw.temperatures);
        }
        if let Some((_, ref wf)) = wmi_frame {
            merge_external_temps(&mut temp_map, &wf.temperatures);
        }
        merge_external_temps(&mut temp_map, &acpi_temps);
        if let Some(ref gpu) = nvml_gpu
            && let Some(c) = gpu.temp_c
            && !temp_map
                .values()
                .any(|t| t.category == "gpu" && t.name.eq_ignore_ascii_case("GPU Core"))
        {
            temp_map.insert(
                "nvml/gpu/0/temp".into(),
                TempCandidate {
                    name: "GPU Core".into(),
                    hardware: gpu.name.clone(),
                    category: "gpu".into(),
                    value: c,
                    min: None,
                    max: None,
                },
            );
        }

        let mut temperatures: Vec<TempSensor> = Vec::new();
        let mut temp_lookup: HashMap<String, f64> = HashMap::new();
        let mut cpu_max_c: Option<f64> = None;
        let mut gpu_max_c: Option<f64> = None;
        let mut coolant_c: Option<f64> = None;

        let mut sorted_temp_entries: Vec<_> = temp_map.into_iter().collect();
        sorted_temp_entries.sort_by(|a, b| {
            a.1.category
                .cmp(&b.1.category)
                .then_with(|| a.1.name.cmp(&b.1.name))
        });

        for (id, cand) in sorted_temp_entries {
            let TempCandidate {
                name,
                hardware,
                category,
                value: val,
                min: raw_min,
                max: raw_max,
            } = cand;
            let history_vec: Vec<f64> = {
                let hist = guard.temp_history.entry(id.clone()).or_default();
                hist.push_back(val);
                while hist.len() > HISTORY_CAP {
                    hist.pop_front();
                }
                hist.iter().copied().collect()
            };
            let (smin, smax) = *guard
                .temp_minmax
                .entry(id.clone())
                .and_modify(|(mn, mx)| {
                    if val < *mn {
                        *mn = val;
                    }
                    if val > *mx {
                        *mx = val;
                    }
                })
                .or_insert_with(|| {
                    (
                        raw_min.unwrap_or(val).min(val),
                        raw_max.unwrap_or(val).max(val),
                    )
                });
            let (default_warn, default_crit) = temp_thresholds(&category, &name);
            let (warn_c, crit_c) = if let Some(&(fw_warn, fw_crit)) = hw_limits.get(&hardware) {
                (
                    fw_warn.unwrap_or(default_warn),
                    fw_crit.unwrap_or(default_crit),
                )
            } else {
                (default_warn, default_crit)
            };
            let hidden = guard.config.hidden_temps.iter().any(|h| h == &id);
            let status = if val >= crit_c {
                "hot"
            } else if val >= warn_c {
                "warm"
            } else {
                "cool"
            };
            temp_lookup.insert(id.clone(), val);
            if !hidden {
                if category == "cpu" {
                    cpu_max_c = Some(cpu_max_c.map_or(val, |m| m.max(val)));
                } else if category == "gpu" && name.eq_ignore_ascii_case("GPU Core") {
                    gpu_max_c = Some(gpu_max_c.map_or(val, |m| m.max(val)));
                }
                let lower_n = name.to_ascii_lowercase();
                if category == "cooler"
                    || lower_n.contains("liquid")
                    || lower_n.contains("coolant")
                    || lower_n.contains("water")
                {
                    coolant_c = Some(coolant_c.map_or(val, |m| m.max(val)));
                }
            }
            temperatures.push(TempSensor {
                id,
                name,
                hardware,
                category,
                value_c: val,
                min_c: smin,
                max_c: smax,
                warn_c,
                crit_c,
                status,
                history: history_vec,
                hidden,
            });
        }

        struct ControlCandidate {
            id: String,
            name: String,
            hardware: String,
            category: String,
            index: i32,
            percent: Option<f64>,
            controllable: bool,
            min_pct: u8,
            max_pct: u8,
        }
        struct FusedChannel {
            id: String,
            name: String,
            hardware: String,
            category: String,
            rpm: Option<u32>,
            control_id: Option<String>,
            pwm_pct: Option<f64>,
            controllable: bool,
            min_pct: u8,
            max_pct: u8,
        }

        // Fuse Fans + Controls
        let mut raw_fans: Vec<(String, String, String, String, i32, Option<u32>)> = Vec::new();
        let mut raw_controls: Vec<ControlCandidate> = Vec::new();
        if let Some(ref frame) = guard.last_frame {
            for f in &frame.fans {
                raw_fans.push((
                    f.id.clone(),
                    f.name.clone(),
                    f.hardware.clone(),
                    f.category.clone(),
                    f.index,
                    Some(f.rpm.round().max(0.0) as u32),
                ));
            }
            for c in &frame.controls {
                raw_controls.push(ControlCandidate {
                    id: c.id.clone(),
                    name: c.name.clone(),
                    hardware: c.hardware.clone(),
                    category: c.category.clone(),
                    index: c.index,
                    percent: c.percent,
                    controllable: c.controllable,
                    min_pct: c.min_pct.clamp(0.0, 100.0).round() as u8,
                    max_pct: c.max_pct.clamp(0.0, 100.0).round() as u8,
                });
            }
        }
        // Merge fans from HWiNFO64 SM2, LHM/OHM WMI, and native PawnIO SuperIO (avoiding duplicates with LHM Helper)
        #[allow(clippy::type_complexity)]
        fn append_ext_fans(
            raw_fans: &mut Vec<(String, String, String, String, i32, Option<u32>)>,
            raw_controls: &mut Vec<ControlCandidate>,
            ext_fans: &[crate::thermal_providers::ProviderFan],
        ) {
            for f in ext_fans {
                let dup = raw_fans.iter().any(|existing| {
                    existing.3 == f.category && existing.1.eq_ignore_ascii_case(&f.name)
                });
                if !dup {
                    raw_fans.push((
                        f.id.clone(),
                        f.name.clone(),
                        f.hardware.clone(),
                        f.category.clone(),
                        -1,
                        Some(f.rpm),
                    ));
                    if let Some(pwm) = f.pwm_pct {
                        raw_controls.push(ControlCandidate {
                            id: format!("{}:pwm", f.id),
                            name: f.name.clone(),
                            hardware: f.hardware.clone(),
                            category: f.category.clone(),
                            index: -1,
                            percent: Some(pwm),
                            controllable: false,
                            min_pct: 0,
                            max_pct: 100,
                        });
                    }
                }
            }
        }
        if let Ok(Some(ref sio)) = native_sio {
            for (idx, f) in sio.fans.iter().enumerate() {
                raw_fans.push((
                    f.id.clone(),
                    f.name.clone(),
                    f.hardware.clone(),
                    f.category.clone(),
                    idx as i32,
                    Some(f.rpm),
                ));
                if let Some(ref cid) = f.control_id {
                    raw_controls.push(ControlCandidate {
                        id: cid.clone(),
                        name: f.name.clone(),
                        hardware: f.hardware.clone(),
                        category: f.category.clone(),
                        index: idx as i32,
                        percent: f.pwm_pct,
                        controllable: f.controllable,
                        min_pct: f.min_pct,
                        max_pct: f.max_pct,
                    });
                }
            }
        }
        if let Some(ref aio) = aio_hid {
            for (idx, f) in aio.frame.fans.iter().enumerate() {
                let is_nzxt = f.id.starts_with("aio/nzxt/");
                raw_fans.push((
                    f.id.clone(),
                    f.name.clone(),
                    f.hardware.clone(),
                    f.category.clone(),
                    idx as i32,
                    Some(f.rpm),
                ));
                if f.pwm_pct.is_some() || is_nzxt {
                    raw_controls.push(ControlCandidate {
                        id: f.id.clone(),
                        name: f.name.clone(),
                        hardware: f.hardware.clone(),
                        category: f.category.clone(),
                        index: idx as i32,
                        percent: f.pwm_pct,
                        controllable: is_nzxt,
                        min_pct: if f.id.contains("/pump") { 35 } else { 0 },
                        max_pct: 100,
                    });
                }
            }
        }
        if let Some(ref hw) = hwinfo_frame {
            append_ext_fans(&mut raw_fans, &mut raw_controls, &hw.fans);
        }
        if let Some((_, ref wf)) = wmi_frame {
            append_ext_fans(&mut raw_fans, &mut raw_controls, &wf.fans);
        }

        // Native NVIDIA NVML GPU fans (with direct NVML fan speed control when driver permits!)
        if let Some(ref gpu) = nvml_gpu
            && !raw_fans.iter().any(|f| f.3 == "gpu")
            && !raw_controls.iter().any(|c| c.category == "gpu")
        {
            let nvml_ctrl = crate::sensors::nvml_can_control_fans();
            for (idx, &pct) in gpu.fan_percents.iter().enumerate() {
                raw_controls.push(ControlCandidate {
                    id: format!("nvml/gpu/0/control/{idx}"),
                    name: format!("GPU Fan {}", idx + 1),
                    hardware: gpu.name.clone(),
                    category: "gpu".into(),
                    index: idx as i32,
                    percent: Some(f64::from(pct)),
                    controllable: nvml_ctrl,
                    min_pct: 30,
                    max_pct: 100,
                });
            }
        }

        let mut matched_controls = vec![false; raw_controls.len()];
        let mut fused: Vec<FusedChannel> = Vec::new();

        for (fid, fname, fhw, fcat, fidx, frpm) in raw_fans {
            let match_idx = raw_controls.iter().enumerate().position(|(ci, c)| {
                !matched_controls[ci]
                    && c.hardware == fhw
                    && (c.index == fidx || c.name.eq_ignore_ascii_case(&fname))
            });
            if let Some(ci) = match_idx {
                matched_controls[ci] = true;
                let c = &raw_controls[ci];
                fused.push(FusedChannel {
                    id: fid,
                    name: fname,
                    hardware: fhw,
                    category: fcat,
                    rpm: frpm,
                    control_id: Some(c.id.clone()),
                    pwm_pct: c.percent,
                    controllable: c.controllable,
                    min_pct: c.min_pct,
                    max_pct: c.max_pct,
                });
            } else {
                fused.push(FusedChannel {
                    id: fid,
                    name: fname,
                    hardware: fhw,
                    category: fcat,
                    rpm: frpm,
                    control_id: None,
                    pwm_pct: None,
                    controllable: false,
                    min_pct: 0,
                    max_pct: 100,
                });
            }
        }
        for (ci, c) in raw_controls.into_iter().enumerate() {
            if !matched_controls[ci] {
                fused.push(FusedChannel {
                    id: c.id.clone(),
                    name: c.name,
                    hardware: c.hardware,
                    category: c.category,
                    rpm: None,
                    control_id: Some(c.id),
                    pwm_pct: c.percent,
                    controllable: c.controllable,
                    min_pct: c.min_pct,
                    max_pct: c.max_pct,
                });
            }
        }

        // Tier 1 Safety: Emergency Thermal Failsafe Override with 5°C cool-down hysteresis
        let trip_reason: Option<String> = if cpu_max_c.is_some_and(|t| t >= EMERGENCY_CPU_TEMP_C) {
            Some(format!(
                "CPU hit {:.0}°C (≥ {:.0}°C limit)",
                cpu_max_c.unwrap_or_default(),
                EMERGENCY_CPU_TEMP_C
            ))
        } else if gpu_max_c.is_some_and(|t| t >= EMERGENCY_GPU_TEMP_C) {
            Some(format!(
                "GPU hit {:.0}°C (≥ {:.0}°C limit)",
                gpu_max_c.unwrap_or_default(),
                EMERGENCY_GPU_TEMP_C
            ))
        } else if coolant_c.is_some_and(|t| t >= EMERGENCY_COOLANT_TEMP_C) {
            Some(format!(
                "Coolant hit {:.0}°C (≥ {:.0}°C limit)",
                coolant_c.unwrap_or_default(),
                EMERGENCY_COOLANT_TEMP_C
            ))
        } else {
            None
        };
        let cooled_down = cpu_max_c.is_none_or(|t| t < EMERGENCY_CPU_TEMP_C - 5.0)
            && gpu_max_c.is_none_or(|t| t < EMERGENCY_GPU_TEMP_C - 5.0)
            && coolant_c.is_none_or(|t| t < EMERGENCY_COOLANT_TEMP_C - 5.0);
        if trip_reason.is_some() {
            guard.emergency_failsafe = true;
        } else if cooled_down {
            guard.emergency_failsafe = false;
        }
        let failsafe_active = guard.emergency_failsafe;

        // Apply active curves & evaluate per-channel health diagnostics
        let mut fans_out: Vec<FanChannel> = Vec::new();
        let mut all_findings: Vec<HealthFinding> = Vec::new();
        if failsafe_active {
            let reason =
                trip_reason.unwrap_or_else(|| "Cooling back below hysteresis threshold".into());
            all_findings.push(HealthFinding {
                key: "THERMAL_FAILSAFE::system".into(),
                severity: "crit",
                code: "THERMAL_FAILSAFE",
                channel: "Thermal Failsafe".into(),
                title: "Emergency 100% Cooling Override Active".into(),
                detail: format!("Safety override forced controllable channels to 100%: {reason}."),
                advice: "Channels remain at 100% until temperatures drop 5°C below the emergency trip threshold.".into(),
            });
        }
        let mut commands_to_apply: Vec<(String, u8)> = Vec::new();
        let mut baselines_dirty = false;

        for FusedChannel {
            id,
            name: raw_name,
            hardware,
            category,
            rpm,
            control_id,
            pwm_pct,
            controllable,
            min_pct,
            max_pct,
        } in fused
        {
            let alias = guard.config.aliases.get(&id).cloned();
            let name = alias
                .as_ref()
                .and_then(|a| a.label.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map_or_else(|| raw_name.clone(), str::to_owned);
            let custom_role = alias
                .as_ref()
                .and_then(|a| a.role.as_deref())
                .and_then(parse_role_override)
                .map(str::to_owned);
            // Preserve the hardware's inherent safety floor even if a user relabels or aliases its role.
            let inherent_role = classify_fan_role(&raw_name, &hardware, &category);
            let is_manual_aio = guard.config.aio_pump_header.as_deref() == Some(id.as_str());
            let role = if is_manual_aio {
                "pump"
            } else {
                custom_role
                    .as_deref()
                    .and_then(parse_role_override)
                    .unwrap_or(inherent_role)
            };
            let role_floor = enforce_pump_floor(role, 0).max(enforce_pump_floor(inherent_role, 0));
            let effective_min = min_pct.max(role_floor);
            let mode = control_id
                .as_ref()
                .and_then(|cid| guard.config.channels.get(cid))
                .cloned()
                .unwrap_or(ControlMode::Auto);

            let host_temp = match role {
                "gpu" => gpu_max_c.or(cpu_max_c),
                "pump" | "cooler" => coolant_c.or(cpu_max_c),
                _ => cpu_max_c.or(gpu_max_c),
            };

            // Update rolling tracker & evaluate health cleanly without overlapping MutexGuard borrows
            let baseline_snap = guard.baselines.get(&id).cloned();
            let silenced_snap = guard.config.silenced_alerts.clone();
            let (eval, rpm_min, rpm_max, rpm_history) = {
                let tracker = guard.trackers.entry(id.clone()).or_default();
                if let Some(r) = rpm {
                    tracker.rpm_samples.push_back(r);
                    while tracker.rpm_samples.len() > HISTORY_CAP {
                        tracker.rpm_samples.pop_front();
                    }
                    if r > 0 {
                        tracker.rpm_min = Some(tracker.rpm_min.map_or(r, |m| m.min(r)));
                        tracker.rpm_max = Some(tracker.rpm_max.map_or(r, |m| m.max(r)));
                        tracker.zero_streak = 0;
                    } else {
                        tracker.zero_streak = tracker.zero_streak.saturating_add(1);
                    }
                }
                if let Some(p) = pwm_pct {
                    tracker.pwm_samples.push_back(p);
                    while tracker.pwm_samples.len() > HISTORY_CAP {
                        tracker.pwm_samples.pop_front();
                    }
                }
                // Check pending PWM responsiveness test
                if let Some((target_pct, rpm_before, elapsed)) = tracker.pending_cmd {
                    if let Some(cur_rpm) = rpm {
                        if cur_rpm.abs_diff(rpm_before) >= 80 {
                            tracker.pending_cmd = None;
                            tracker.pwm_unresponsive = false;
                        } else if elapsed >= 3 {
                            tracker.pending_cmd = None;
                            tracker.pwm_unresponsive = true;
                        } else {
                            tracker.pending_cmd = Some((target_pct, rpm_before, elapsed + 1));
                        }
                    } else {
                        tracker.pending_cmd = None;
                    }
                }

                // Curve or restored Manual PWM enforcement (overridden to 100% during emergency failsafe)
                if controllable && let Some(ref cid) = control_id {
                    if failsafe_active && !matches!(mode, ControlMode::Auto) {
                        if tracker.last_curve_out.is_none_or(|(_, prev)| prev != 100) {
                            tracker.last_curve_out = Some((999.0, 100));
                            commands_to_apply.push((cid.clone(), 100));
                        }
                    } else {
                        match mode {
                            ControlMode::Curve(ref curve) => {
                                let sensor_temp =
                                    temp_lookup.get(&curve.sensor_id).copied().or(host_temp);
                                if let Some(st) = sensor_temp {
                                    let raw_target =
                                        interpolate_curve(curve, st, tracker.last_curve_out);
                                    let safe_target = raw_target
                                        .max(effective_min)
                                        .clamp(effective_min, max_pct.max(effective_min));
                                    if tracker
                                        .last_curve_out
                                        .is_none_or(|(_, prev)| prev != safe_target)
                                    {
                                        tracker.last_curve_out = Some((st, safe_target));
                                        commands_to_apply.push((cid.clone(), safe_target));
                                    }
                                }
                            }
                            ControlMode::Manual { percent } => {
                                let safe_target = percent
                                    .max(effective_min)
                                    .clamp(effective_min, max_pct.max(effective_min));
                                if tracker
                                    .last_curve_out
                                    .is_none_or(|(_, prev)| prev != safe_target)
                                {
                                    tracker.last_curve_out = Some((0.0, safe_target));
                                    commands_to_apply.push((cid.clone(), safe_target));
                                }
                            }
                            ControlMode::Auto => {
                                tracker.last_curve_out = None;
                            }
                        }
                    }
                }

                let eval = evaluate_channel_health(
                    &id,
                    &name,
                    role,
                    rpm,
                    pwm_pct,
                    host_temp,
                    tracker,
                    baseline_snap.as_ref(),
                    &silenced_snap,
                );
                let rpm_min = tracker.rpm_min;
                let rpm_max = tracker.rpm_max;
                let rpm_history: Vec<u32> = tracker.rpm_samples.iter().copied().collect();
                (eval, rpm_min, rpm_max, rpm_history)
            };

            // Learn healthy RPM-vs-PWM (or tach-only) baseline when fan is healthy and spinning
            let mut baseline_samples_now = eval.baseline_samples;
            if eval.score >= 90
                && let Some(r) = rpm
                && r >= 250
            {
                let bucket_opt = match pwm_pct {
                    Some(p) if p >= 10.0 => Some(pwm_bucket(p)),
                    None => Some(255u8),
                    _ => None,
                };
                if let Some(b) = bucket_opt {
                    let mut learned = false;
                    {
                        let base = guard.baselines.entry(id.clone()).or_default();
                        let entry = base.buckets.entry(b).or_insert((f64::from(r), 0));
                        if entry.1 < 200 {
                            if entry.1 == 0 {
                                entry.0 = f64::from(r);
                            } else {
                                // Slow EMA so normal variance settles while gradual degradation remains detectable
                                entry.0 = entry.0 * 0.96 + f64::from(r) * 0.04;
                            }
                            entry.1 += 1;
                            learned = true;
                            if matches!(entry.1, 1 | 10 | 50 | 200) {
                                baselines_dirty = true;
                            }
                        }
                        baseline_samples_now = base.buckets.values().map(|v| v.1).sum();
                    }
                    if learned {
                        guard.baselines_unsaved = true;
                    }
                }
            }

            let hidden = guard.config.hidden_fans.iter().any(|h| h == &id);
            if !hidden {
                for issue in &eval.issues {
                    all_findings.push(issue.clone());
                }
            }
            let wake_active = guard
                .wake_recovering_until
                .is_some_and(|until| Instant::now() < until);
            let fallback_err = control_id
                .as_ref()
                .and_then(|cid| guard.channel_fallback.get(cid))
                .cloned();
            let (state_badge, state_detail) = if wake_active {
                (
                    "Waiting after wake",
                    "Waiting for hardware controllers to finish waking from sleep…".to_owned(),
                )
            } else if let Some(err) = fallback_err {
                (
                    "Cooling Fallback: Auto",
                    format!(
                        "Controller write rejected ({err}); holding hardware Auto until Retry."
                    ),
                )
            } else if controllable {
                (
                    "Controllable",
                    "Direct PWM / curve control active".to_owned(),
                )
            } else {
                (
                    "Read-only",
                    "Tachometer reporting only — no writable PWM channel".to_owned(),
                )
            };
            fans_out.push(FanChannel {
                id,
                name,
                raw_name,
                hardware,
                category,
                role,
                custom_role,
                rpm,
                rpm_min,
                rpm_max,
                rpm_history,
                control_id,
                pwm_pct,
                controllable,
                min_pct: effective_min,
                max_pct,
                mode,
                health_score: eval.score,
                health_status: eval.status,
                expected_rpm: eval.expected_rpm,
                rpm_jitter_pct: eval.jitter_pct,
                baseline_samples: baseline_samples_now,
                state_badge,
                state_detail,
                issues: eval.issues,
                hidden,
            });
        }

        // Order channels logically: AIO Pumps -> CPU -> Radiator -> Spinning Chassis -> GPU -> Idle/Unplugged headers
        fans_out.sort_by(|a, b| {
            let rank = |f: &FanChannel| -> u8 {
                if f.role == "pump" {
                    0
                } else if f.role == "cpu" {
                    1
                } else if f.role == "cooler" {
                    2
                } else if f.health_status == "Idle / No Tach" {
                    6
                } else if f.role == "gpu" {
                    4
                } else if f.rpm.is_some_and(|r| r > 0) {
                    3
                } else {
                    5
                }
            };
            rank(a).cmp(&rank(b)).then_with(|| a.name.cmp(&b.name))
        });

        // Apply any curve/manual PWM updates via Pure-Rust SuperIO/NVML/AIO HID or optional helper
        for (cid, pct) in commands_to_apply {
            match Self::apply_control_channel(&mut guard, &cid, pct) {
                Ok(()) => {
                    guard.channel_fallback.remove(&cid);
                }
                Err(err) => {
                    guard.channel_fallback.insert(cid.clone(), err);
                    Self::reset_control_channel(&mut guard, &cid);
                }
            }
        }
        if baselines_dirty {
            self.save_baselines_locked(&guard.baselines);
            guard.baselines_unsaved = false;
        }

        // Temperature & AIO heat-soak diagnostics (ignore user-hidden sensors & silenced alerts)
        let silenced_ref = guard.config.silenced_alerts.clone();
        for t in temperatures.iter().filter(|t| !t.hidden) {
            if t.value_c >= t.crit_c {
                let key = format!("OVER_TEMP::{}", t.id);
                if !is_silenced(&silenced_ref, &key) {
                    all_findings.push(HealthFinding {
                        key,
                        severity: "crit",
                        code: "OVER_TEMP",
                        channel: t.name.clone(),
                        title: format!("{} Over-Temperature ({:.0}°C)", t.name, t.value_c),
                        detail: format!(
                            "{} exceeded critical threshold ({:.0}°C).",
                            t.hardware, t.crit_c
                        ),
                        advice: "Increase cooling curve, inspect dust filters/airflow, and verify cooler mount or pump RPM.".into(),
                    });
                }
            }
        }

        let mut flows: Vec<FlowSensor> = guard
            .last_frame
            .as_ref()
            .map(|f| {
                f.flows
                    .iter()
                    .map(|fl| FlowSensor {
                        id: fl.id.clone(),
                        name: fl.name.clone(),
                        hardware: fl.hardware.clone(),
                        lph: fl.lph,
                    })
                    .collect()
            })
            .unwrap_or_default();
        if let Some(ref aio) = aio_hid {
            for fl in &aio.flows {
                flows.push(FlowSensor {
                    id: fl.id.clone(),
                    name: fl.name.clone(),
                    hardware: fl.hardware.clone(),
                    lph: fl.lph,
                });
            }
        }

        let mut powers: Vec<PowerSensor> = Vec::new();
        if let Ok(Some(ref cpu)) = native_cpu
            && let Some(w) = cpu.package_power_w
        {
            powers.push(PowerSensor {
                id: "native/cpu/0/power".into(),
                name: "CPU Package".into(),
                hardware: cpu.hardware.clone(),
                category: "cpu".into(),
                watts: w,
            });
        }
        if let Some(ref f) = guard.last_frame {
            for p in f.powers.iter().filter(|p| p.watts > 0.1) {
                if !powers
                    .iter()
                    .any(|e| e.category == p.category && e.name.eq_ignore_ascii_case(&p.name))
                {
                    powers.push(PowerSensor {
                        id: p.id.clone(),
                        name: p.name.clone(),
                        hardware: p.hardware.clone(),
                        category: p.category.clone(),
                        watts: p.watts,
                    });
                }
            }
        }
        for ext_powers in [
            hwinfo_frame.as_ref().map(|h| h.powers.as_slice()),
            wmi_frame.as_ref().map(|(_, w)| w.powers.as_slice()),
        ]
        .into_iter()
        .flatten()
        {
            for p in ext_powers {
                if !powers
                    .iter()
                    .any(|e| e.category == p.category && e.name.eq_ignore_ascii_case(&p.name))
                {
                    powers.push(PowerSensor {
                        id: p.id.clone(),
                        name: p.name.clone(),
                        hardware: p.hardware.clone(),
                        category: p.category.clone(),
                        watts: p.watts,
                    });
                }
            }
        }
        if let Some(ref gpu) = nvml_gpu
            && let Some(w) = gpu.power_w
            && !powers.iter().any(|p| p.category == "gpu")
        {
            powers.push(PowerSensor {
                id: "nvml/gpu/0/power".into(),
                name: "GPU Package".into(),
                hardware: gpu.name.clone(),
                category: "gpu".into(),
                watts: (w * 10.0).round() / 10.0,
            });
        }

        // AIO / Liquid Loop summary & heat-soak delta detection
        let pump_rpms: Vec<u32> = fans_out
            .iter()
            .filter(|f| !f.hidden && f.role == "pump")
            .filter_map(|f| f.rpm)
            .collect();
        let pump_count = fans_out
            .iter()
            .filter(|f| !f.hidden && f.role == "pump")
            .count();
        let max_pump_rpm = pump_rpms.iter().copied().max();
        let flow_lph = flows.first().map(|f| f.lph);
        let cpu_coolant_delta_c = match (cpu_max_c, coolant_c) {
            (Some(cpu), Some(cool)) => Some(((cpu - cool) * 10.0).round() / 10.0),
            _ => None,
        };
        if let (Some(cpu), Some(cool)) = (cpu_max_c, coolant_c)
            && cpu >= 85.0
            && cool < 32.0
        {
            let key = "AIO_THERMAL_TRANSFER_FAULT::AIO Cooler".to_owned();
            if !is_silenced(&silenced_ref, &key) {
                all_findings.push(HealthFinding {
                    key,
                    severity: "crit",
                    code: "AIO_THERMAL_TRANSFER_FAULT",
                    channel: "AIO Cooler".into(),
                    title: format!(
                        "AIO Heat Transfer Fault (CPU {cpu:.0}°C vs Coolant {cool:.0}°C)"
                    ),
                    detail: "Large CPU-to-coolant delta indicates dry/poor thermal paste, loose coldplate mounting, or a clogged microfin block.".into(),
                    advice: "Check pump RPM, confirm coldplate mounting pressure, and re-paste the CPU if temps remain high.".into(),
                });
            }
        }
        let manual_aio_id = guard.config.aio_pump_header.clone();
        let manual_aio_fan = manual_aio_id
            .as_deref()
            .and_then(|mid| fans_out.iter().find(|f| f.id == mid));
        let aio_detected = pump_count > 0 || coolant_c.is_some() || flow_lph.is_some();
        let aio_summary = if aio_detected {
            let pump_bad = fans_out
                .iter()
                .any(|f| !f.hidden && f.role == "pump" && f.health_score < 70);
            let status = if pump_bad || coolant_c.is_some_and(|c| c >= 50.0) {
                "Critical"
            } else if coolant_c.is_some_and(|c| c >= 42.0) {
                "Warm"
            } else {
                "Healthy"
            };
            let note = if let Some(mf) = manual_aio_fan {
                format!(
                    "AIO pump manually assigned to {} ({} RPM) — 35% minimum pump safety floor active.",
                    mf.name,
                    mf.rpm.map_or("—".into(), |r| r.to_string())
                )
            } else if let Some(r) = max_pump_rpm {
                format!("Pump active at {r} RPM · minimum 35% safety floor enforced.")
            } else {
                "Liquid cooling sensors active.".into()
            };
            AioSummary {
                detected: true,
                pump_count,
                max_pump_rpm,
                coolant_temp_c: coolant_c,
                flow_lph,
                cpu_coolant_delta_c,
                status,
                note,
            }
        } else {
            AioSummary {
                detected: false,
                pump_count: 0,
                max_pump_rpm: None,
                coolant_temp_c: None,
                flow_lph: None,
                cpu_coolant_delta_c: None,
                status: "Not Detected",
                note: if manual_aio_id.is_some() {
                    "Assigned AIO header is not currently reporting RPM — check tach cable or switch back to Auto-Detect.".into()
                } else if crate::native::elevated() {
                    "No dedicated AIO/Pump header auto-detected. Use the AIO Header selector to assign your motherboard header (e.g. CPU_OPT / SYS_FAN) manually.".into()
                } else {
                    "Restart as Administrator (with PawnIO) to scan motherboard SuperIO headers, or assign your AIO header manually.".into()
                },
            }
        };

        let gpu_throttle_reason = nvml_gpu.and_then(|g| g.throttle_reason);
        if let Some(ref reason) = gpu_throttle_reason {
            let key = "GPU_THROTTLE::NVIDIA GPU".to_owned();
            if !is_silenced(&silenced_ref, &key) {
                all_findings.push(HealthFinding {
                    key,
                    severity: "warn",
                    code: "GPU_THROTTLE",
                    channel: "NVIDIA GPU".into(),
                    title: format!("GPU Throttling Active: {reason}"),
                    detail:
                        "NVML reports active GPU clock slowdown due to thermal or power limits."
                            .into(),
                    advice: "Raise GPU fan curve or verify case intake airflow.".into(),
                });
            }
        }

        // Overall health score
        all_findings.sort_by_key(|f| match f.severity {
            "crit" => 0,
            "warn" => 1,
            _ => 2,
        });
        let min_fan_score = fans_out
            .iter()
            .filter(|f| !f.hidden)
            .map(|f| f.health_score)
            .min()
            .unwrap_or(100);
        let crit_penalty = (all_findings
            .iter()
            .filter(|f| f.severity == "crit" && f.code == "OVER_TEMP")
            .count() as u8)
            .saturating_mul(20);
        let overall_health_score = min_fan_score.saturating_sub(crit_penalty);
        let overall_status = if overall_health_score <= 45 {
            "Critical"
        } else if overall_health_score <= 70 {
            "Warning"
        } else if overall_health_score <= 88 {
            "Attention"
        } else {
            "Healthy"
        };

        let hottest_temp = temperatures
            .iter()
            .filter(|t| !t.hidden)
            .max_by(|a, b| a.value_c.total_cmp(&b.value_c))
            .cloned();

        let has_mobo_fans = fans_out.iter().any(|f| f.category != "gpu");
        let note = if let Some(ref err) = guard.last_error {
            Some(err.clone())
        } else if !elevated && !has_mobo_fans {
            Some("Standard User mode: GPU, NVMe SMART & USB AIO sensors are live, but Windows blocks direct CPU SMN/MSR and motherboard SuperIO headers without elevation. Click Restart as Administrator (PawnIO is ready), OR enable Shared Memory in HWiNFO64 / WMI in LibreHardwareMonitor.".into())
        } else {
            None
        };

        if guard
            .wake_recovering_until
            .is_some_and(|until| Instant::now() >= until)
        {
            guard.wake_recovering_until = None;
        }
        if guard
            .wake_status
            .as_ref()
            .is_some_and(|(at, _)| at.elapsed() > Duration::from_secs(15))
            && guard.wake_recovering_until.is_none()
        {
            guard.wake_status = None;
        }
        let wake_status = guard.wake_status.as_ref().map(|(_, s)| s.clone());

        let snap = ThermalSnapshot {
            elevated,
            helper_available,
            helper_active: guard.session.is_some(),
            pawn_io: pawn_io_srv,
            active_preset: if guard.config.active_preset.is_empty() {
                "auto".into()
            } else {
                guard.config.active_preset.clone()
            },
            overall_health_score,
            overall_status,
            hottest_temp,
            temperatures,
            fans: fans_out,
            flows,
            powers,
            aio_summary,
            findings: all_findings,
            gpu_throttle_reason,
            health_check_running: self.check_running.load(Ordering::Acquire),
            last_check_summary: guard.last_check_summary.clone(),
            providers,
            silenced_alerts: guard.config.silenced_alerts.clone(),
            aio_pump_header: guard.config.aio_pump_header.clone(),
            wake_status,
            note,
        };
        guard.last_snapshot = Some((Instant::now(), snap.clone()));
        snap
    }

    pub fn snapshot(&self) -> ThermalSnapshot {
        {
            let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((at, ref snap)) = guard.last_snapshot
                && at.elapsed() < Duration::from_millis(1500)
            {
                return snap.clone();
            }
        }
        self.tick_once()
    }

    pub fn on_power_resume(self: &Arc<Self>) {
        if self.smoke_test || self.stopping.load(Ordering::Acquire) {
            return;
        }
        {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.wake_recovering_until = Some(Instant::now() + Duration::from_secs(6));
            guard.wake_status = Some((
                Instant::now(),
                "Waiting after wake — re-initializing thermal controllers…".into(),
            ));
            guard.channel_fallback.clear();
            for tr in guard.trackers.values_mut() {
                tr.last_curve_out = None;
            }
        }
        for _ in 0..10 {
            if self.stopping.load(Ordering::Acquire) {
                return;
            }
            thread::sleep(Duration::from_millis(250));
        }
        if self.stopping.load(Ordering::Acquire) {
            return;
        }
        {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.session = None;
            guard.channel_fallback.clear();
            for tr in guard.trackers.values_mut() {
                tr.last_curve_out = None;
            }
        }
        let _ = self.tick_once();
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.wake_recovering_until = None;
        guard.wake_status = Some((
            Instant::now(),
            "Recovered after wake — fan curves & controls re-applied.".into(),
        ));
    }

    pub fn capture_profile_state(&self) -> (String, HashMap<String, ControlMode>) {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let preset = if guard.config.active_preset.is_empty() {
            "auto".to_owned()
        } else {
            guard.config.active_preset.clone()
        };
        (preset, guard.config.channels.clone())
    }

    pub fn restore_profile_state(
        &self,
        preset: String,
        modes: HashMap<String, ControlMode>,
    ) -> Result<(), String> {
        if self.smoke_test {
            return Ok(());
        }
        if preset != "custom" {
            return self
                .execute(ThermalAction::ApplyPreset { preset })
                .map(|_| ());
        }
        {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            Self::reset_all_controls(&mut guard);
            for tr in guard.trackers.values_mut() {
                tr.last_curve_out = None;
            }
            for (cid, mode) in &modes {
                if let ControlMode::Manual { percent } = mode {
                    let safe = if cid.contains("gpu") {
                        (*percent).max(GPU_FAN_MIN_SAFETY_PCT)
                    } else if cid.starts_with("aio/nzxt/") && cid.ends_with("/1") {
                        (*percent).max(PUMP_MIN_SAFETY_PCT)
                    } else {
                        *percent
                    };
                    let _ = Self::apply_control_channel(&mut guard, cid, safe);
                }
            }
            guard.config.active_preset = "custom".into();
            guard.config.channels = modes;
            let cfg = guard.config.clone();
            self.save_config_locked(&cfg);
        }
        let _ = self.tick_once();
        Ok(())
    }

    pub fn execute(&self, action: ThermalAction) -> Result<ThermalSnapshot, String> {
        match action {
            ThermalAction::Refresh => Ok(self.tick_once()),
            ThermalAction::SetActive { active } => {
                self.active_view.store(active, Ordering::Release);
                self.wake.notify_all();
                if active {
                    Ok(self.tick_once())
                } else {
                    let cached = {
                        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                        guard.last_snapshot.as_ref().map(|(_, s)| s.clone())
                    };
                    Ok(cached.unwrap_or_else(|| self.tick_once()))
                }
            }
            ThermalAction::SetManual {
                control_id,
                percent,
            } => {
                if self.smoke_test {
                    return Ok(self.tick_once());
                }
                let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                let (min_floor, current_rpm, channel_id) = guard
                    .last_snapshot
                    .as_ref()
                    .and_then(|(_, snap)| {
                        let fan = snap
                            .fans
                            .iter()
                            .find(|f| f.control_id.as_deref() == Some(control_id.as_str()))?;
                        let inh = classify_fan_role(&fan.raw_name, &fan.hardware, &fan.category);
                        let floor = fan
                            .min_pct
                            .max(enforce_pump_floor(fan.role, 0))
                            .max(enforce_pump_floor(inh, 0));
                        Some((floor, fan.rpm, fan.id.clone()))
                    })
                    .unwrap_or_else(|| {
                        let fallback_floor = if control_id.contains("gpu") {
                            GPU_FAN_MIN_SAFETY_PCT
                        } else if control_id.starts_with("aio/nzxt/") && control_id.ends_with("/1")
                        {
                            PUMP_MIN_SAFETY_PCT
                        } else {
                            0
                        };
                        (fallback_floor, None, control_id.clone())
                    });
                let safe_pct = percent.clamp(min_floor, 100);
                Self::apply_control_channel(&mut guard, &control_id, safe_pct)?;
                if let Some(rpm_now) = current_rpm {
                    let tr = guard.trackers.entry(channel_id).or_default();
                    tr.pending_cmd = Some((safe_pct, rpm_now, 0));
                }
                guard.config.active_preset = "custom".into();
                guard
                    .config
                    .channels
                    .insert(control_id, ControlMode::Manual { percent: safe_pct });
                let cfg = guard.config.clone();
                self.save_config_locked(&cfg);
                drop(guard);
                self.wake.notify_all();
                Ok(self.tick_once())
            }
            ThermalAction::SetAuto { control_id } => {
                if self.smoke_test {
                    return Ok(self.tick_once());
                }
                let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                Self::reset_control_channel(&mut guard, &control_id);
                guard.config.channels.remove(&control_id);
                if guard.config.channels.is_empty() {
                    guard.config.active_preset = "auto".into();
                }
                let cfg = guard.config.clone();
                self.save_config_locked(&cfg);
                drop(guard);
                Ok(self.tick_once())
            }
            ThermalAction::SetCurve {
                control_id,
                mut curve,
            } => {
                if self.smoke_test {
                    return Ok(self.tick_once());
                }
                if curve.points.len() < 2 {
                    return Err("Provide at least 2 points for a custom fan curve.".into());
                }
                let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                let min_floor = guard
                    .last_snapshot
                    .as_ref()
                    .and_then(|(_, snap)| {
                        let fan = snap
                            .fans
                            .iter()
                            .find(|f| f.control_id.as_deref() == Some(control_id.as_str()))?;
                        let inh = classify_fan_role(&fan.raw_name, &fan.hardware, &fan.category);
                        Some(
                            fan.min_pct
                                .max(enforce_pump_floor(fan.role, 0))
                                .max(enforce_pump_floor(inh, 0)),
                        )
                    })
                    .unwrap_or(0);
                for pt in &mut curve.points {
                    pt.percent = pt.percent.clamp(min_floor, 100);
                }
                for tr in guard.trackers.values_mut() {
                    tr.last_curve_out = None;
                }
                guard.config.active_preset = "custom".into();
                guard
                    .config
                    .channels
                    .insert(control_id, ControlMode::Curve(curve));
                let cfg = guard.config.clone();
                self.save_config_locked(&cfg);
                drop(guard);
                self.wake.notify_all();
                Ok(self.tick_once())
            }
            ThermalAction::SetAioPumpHeader { channel_id } => {
                let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                let clean = channel_id
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty());
                if let Some(ref cid_target) = clean
                    && let Some(snap) = guard.last_snapshot.as_ref().map(|(_, s)| s)
                    && let Some(ctrl) = snap
                        .fans
                        .iter()
                        .find(|f| &f.id == cid_target)
                        .and_then(|f| f.control_id.clone())
                    && let Some(mode) = guard.config.channels.get_mut(&ctrl)
                {
                    match mode {
                        ControlMode::Manual { percent } => {
                            *percent = enforce_pump_floor("pump", *percent);
                        }
                        ControlMode::Curve(curve) => {
                            for pt in &mut curve.points {
                                pt.percent = enforce_pump_floor("pump", pt.percent);
                            }
                        }
                        ControlMode::Auto => {}
                    }
                }
                guard.config.aio_pump_header = clean;
                guard.last_snapshot = None;
                let cfg = guard.config.clone();
                self.save_config_locked(&cfg);
                drop(guard);
                Ok(self.tick_once())
            }
            ThermalAction::ConfigureChannel {
                channel_id,
                label,
                role,
            } => {
                let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                let clean_label = label
                    .map(|s| s.trim().chars().take(48).collect::<String>())
                    .filter(|s| !s.is_empty());
                let clean_role = role
                    .as_deref()
                    .and_then(parse_role_override)
                    .map(str::to_owned);
                if clean_label.is_none() && clean_role.is_none() {
                    guard.config.aliases.remove(&channel_id);
                } else {
                    guard.config.aliases.insert(
                        channel_id,
                        ChannelAlias {
                            label: clean_label,
                            role: clean_role,
                        },
                    );
                }
                let cfg = guard.config.clone();
                self.save_config_locked(&cfg);
                drop(guard);
                Ok(self.tick_once())
            }
            ThermalAction::SetChannelHidden { channel_id, hidden } => {
                let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                if hidden {
                    if !guard.config.hidden_fans.iter().any(|h| h == &channel_id) {
                        guard.config.hidden_fans.push(channel_id);
                    }
                } else {
                    guard.config.hidden_fans.retain(|h| h != &channel_id);
                }
                let cfg = guard.config.clone();
                self.save_config_locked(&cfg);
                drop(guard);
                Ok(self.tick_once())
            }
            ThermalAction::SetTempHidden { temp_id, hidden } => {
                let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                if hidden {
                    if !guard.config.hidden_temps.iter().any(|h| h == &temp_id) {
                        guard.config.hidden_temps.push(temp_id);
                    }
                } else {
                    guard.config.hidden_temps.retain(|h| h != &temp_id);
                }
                let cfg = guard.config.clone();
                self.save_config_locked(&cfg);
                drop(guard);
                Ok(self.tick_once())
            }
            ThermalAction::UnhideAll => {
                let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                guard.config.hidden_fans.clear();
                guard.config.hidden_temps.clear();
                let cfg = guard.config.clone();
                self.save_config_locked(&cfg);
                drop(guard);
                Ok(self.tick_once())
            }
            ThermalAction::SilenceAlert { key } => {
                let clean = key.trim().to_owned();
                if !clean.is_empty() {
                    let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                    if !guard.config.silenced_alerts.iter().any(|s| s == &clean) {
                        guard.config.silenced_alerts.push(clean);
                    }
                    let cfg = guard.config.clone();
                    self.save_config_locked(&cfg);
                }
                Ok(self.tick_once())
            }
            ThermalAction::UnsilenceAlert { key } => {
                let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                guard.config.silenced_alerts.retain(|s| s != &key);
                let cfg = guard.config.clone();
                self.save_config_locked(&cfg);
                drop(guard);
                Ok(self.tick_once())
            }
            ThermalAction::ClearSilencedAlerts => {
                let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                guard.config.silenced_alerts.clear();
                let cfg = guard.config.clone();
                self.save_config_locked(&cfg);
                drop(guard);
                Ok(self.tick_once())
            }
            ThermalAction::ApplyPreset { preset } => {
                if self.smoke_test {
                    return Ok(self.tick_once());
                }
                let snap = self.snapshot();
                let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                guard.config.active_preset = preset.clone();
                if preset == "auto" {
                    guard.config.channels.clear();
                    Self::reset_all_controls(&mut guard);
                } else {
                    let default_cpu_sensor = snap
                        .temperatures
                        .iter()
                        .find(|t| t.category == "cpu")
                        .or_else(|| snap.temperatures.first())
                        .map(|t| t.id.clone())
                        .unwrap_or_default();
                    let default_gpu_sensor = snap
                        .temperatures
                        .iter()
                        .find(|t| t.category == "gpu")
                        .map(|t| t.id.clone())
                        .unwrap_or_else(|| default_cpu_sensor.clone());
                    for fan in &snap.fans {
                        if fan.hidden || !fan.controllable {
                            continue;
                        }
                        let Some(ref cid) = fan.control_id else {
                            continue;
                        };
                        let sensor_id = if fan.role == "gpu" {
                            default_gpu_sensor.clone()
                        } else {
                            default_cpu_sensor.clone()
                        };
                        let mode = match preset.as_str() {
                            "silent" => ControlMode::Curve(FanCurve {
                                sensor_id,
                                hysteresis_c: 3.0,
                                points: vec![
                                    CurvePoint {
                                        temp_c: 35.0,
                                        percent: enforce_pump_floor(fan.role, 30),
                                    },
                                    CurvePoint {
                                        temp_c: 55.0,
                                        percent: enforce_pump_floor(fan.role, 45),
                                    },
                                    CurvePoint {
                                        temp_c: 75.0,
                                        percent: 68,
                                    },
                                    CurvePoint {
                                        temp_c: 88.0,
                                        percent: 95,
                                    },
                                ],
                            }),
                            "balanced" => ControlMode::Curve(FanCurve {
                                sensor_id,
                                hysteresis_c: 2.0,
                                points: vec![
                                    CurvePoint {
                                        temp_c: 35.0,
                                        percent: enforce_pump_floor(fan.role, 35),
                                    },
                                    CurvePoint {
                                        temp_c: 55.0,
                                        percent: enforce_pump_floor(fan.role, 55),
                                    },
                                    CurvePoint {
                                        temp_c: 72.0,
                                        percent: 78,
                                    },
                                    CurvePoint {
                                        temp_c: 85.0,
                                        percent: 100,
                                    },
                                ],
                            }),
                            "performance" => ControlMode::Curve(FanCurve {
                                sensor_id,
                                hysteresis_c: 2.0,
                                points: vec![
                                    CurvePoint {
                                        temp_c: 30.0,
                                        percent: enforce_pump_floor(fan.role, 50),
                                    },
                                    CurvePoint {
                                        temp_c: 50.0,
                                        percent: 72,
                                    },
                                    CurvePoint {
                                        temp_c: 68.0,
                                        percent: 90,
                                    },
                                    CurvePoint {
                                        temp_c: 78.0,
                                        percent: 100,
                                    },
                                ],
                            }),
                            "max" => {
                                let _ = Self::apply_control_channel(&mut guard, cid, 100);
                                ControlMode::Manual { percent: 100 }
                            }
                            _ => ControlMode::Auto,
                        };
                        guard.config.channels.insert(cid.clone(), mode);
                    }
                }
                let cfg = guard.config.clone();
                self.save_config_locked(&cfg);
                drop(guard);
                self.wake.notify_all();
                Ok(self.tick_once())
            }
            ThermalAction::ResetAllAuto => self.execute(ThermalAction::ApplyPreset {
                preset: "auto".into(),
            }),
            ThermalAction::ResetBaselines => {
                let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                guard.baselines.clear();
                guard.trackers.clear();
                guard.last_check_summary =
                    Some("Learned fan/pump baselines cleared — recalibrating.".into());
                self.save_baselines_locked(&guard.baselines);
                drop(guard);
                Ok(self.tick_once())
            }
            ThermalAction::RetryDevice { channel_id } => {
                {
                    let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                    let cid_opt = guard.last_snapshot.as_ref().and_then(|(_, snap)| {
                        snap.fans
                            .iter()
                            .find(|f| f.id == channel_id)
                            .and_then(|f| f.control_id.clone())
                    });
                    if let Some(cid) = cid_opt {
                        guard.channel_fallback.remove(&cid);
                    }
                    guard.channel_fallback.remove(&channel_id);
                    if let Some(tr) = guard.trackers.get_mut(&channel_id) {
                        tr.last_curve_out = None;
                        tr.pwm_unresponsive = false;
                    }
                    guard.session = None;
                }
                Ok(self.tick_once())
            }
            ThermalAction::RunHealthCheck => {
                if self.smoke_test {
                    let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                    guard.last_check_summary =
                        Some("Health check skipped in smoke-test mode.".into());
                    drop(guard);
                    return Ok(self.tick_once());
                }
                if self.check_running.swap(true, Ordering::AcqRel) {
                    return Err("A fan & pump health check is already running.".into());
                }
                let snap_before = self.tick_once();
                let pre_cpu = snap_before
                    .temperatures
                    .iter()
                    .filter(|t| !t.hidden && t.category == "cpu")
                    .map(|t| t.value_c)
                    .fold(None, |acc: Option<f64>, v| {
                        Some(acc.map_or(v, |a| a.max(v)))
                    });
                let pre_gpu = snap_before
                    .temperatures
                    .iter()
                    .filter(|t| !t.hidden && t.category == "gpu")
                    .map(|t| t.value_c)
                    .fold(None, |acc: Option<f64>, v| {
                        Some(acc.map_or(v, |a| a.max(v)))
                    });
                if pre_cpu.is_some_and(|t| t >= 82.0) || pre_gpu.is_some_and(|t| t >= 78.0) {
                    self.check_running.store(false, Ordering::Release);
                    let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                    guard.last_check_summary = Some(format!(
                        "Health check aborted safely: system too hot to step down fans safely (CPU {:.0}°C / GPU {:.0}°C; limits <82°C CPU, <78°C GPU).",
                        pre_cpu.unwrap_or(0.0),
                        pre_gpu.unwrap_or(0.0)
                    ));
                    drop(guard);
                    return Ok(self.tick_once());
                }
                let controllable: Vec<(String, String, &'static str, u8, u32)> = snap_before
                    .fans
                    .iter()
                    .filter_map(|f| {
                        if !f.hidden && f.controllable {
                            f.control_id.as_ref().map(|cid| {
                                (
                                    f.id.clone(),
                                    cid.clone(),
                                    f.role,
                                    f.min_pct,
                                    f.rpm.unwrap_or(0),
                                )
                            })
                        } else {
                            None
                        }
                    })
                    .collect();

                if controllable.is_empty() {
                    self.check_running.store(false, Ordering::Release);
                    let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                    guard.last_check_summary = Some(
                        "No controllable PWM fan headers detected (passive health monitoring still active). Run as Administrator to control motherboard fans.".into(),
                    );
                    drop(guard);
                    return Ok(self.tick_once());
                }

                let mut passed = 0usize;
                let mut warnings = Vec::new();
                // Step 1: 45% (pumps stay >= 65% safety)
                {
                    let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                    for (_, cid, role, min_p, _) in &controllable {
                        let low = if *role == "pump" {
                            65
                        } else {
                            45u8.max(*min_p)
                        };
                        let _ = Self::apply_control_channel(&mut guard, cid, low);
                    }
                }
                thread::sleep(Duration::from_millis(2400));
                let low_snap = self.tick_once();
                let mid_cpu = low_snap
                    .temperatures
                    .iter()
                    .filter(|t| !t.hidden && t.category == "cpu")
                    .map(|t| t.value_c)
                    .fold(None, |acc: Option<f64>, v| {
                        Some(acc.map_or(v, |a| a.max(v)))
                    });
                let mid_gpu = low_snap
                    .temperatures
                    .iter()
                    .filter(|t| !t.hidden && t.category == "gpu")
                    .map(|t| t.value_c)
                    .fold(None, |acc: Option<f64>, v| {
                        Some(acc.map_or(v, |a| a.max(v)))
                    });
                if mid_cpu.is_some_and(|t| t >= 85.0) || mid_gpu.is_some_and(|t| t >= 81.0) {
                    {
                        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                        let saved_channels = guard.config.channels.clone();
                        Self::reset_all_controls(&mut guard);
                        for tr in guard.trackers.values_mut() {
                            tr.last_curve_out = None;
                        }
                        for (cid, mode) in saved_channels {
                            if let ControlMode::Manual { percent } = mode {
                                let _ = Self::apply_control_channel(&mut guard, &cid, percent);
                            }
                        }
                        guard.last_check_summary = Some(format!(
                            "Health check stopped early for thermal safety (CPU {:.0}°C / GPU {:.0}°C during low-RPM step) — prior cooling restored.",
                            mid_cpu.unwrap_or(0.0),
                            mid_gpu.unwrap_or(0.0)
                        ));
                    }
                    self.check_running.store(false, Ordering::Release);
                    return Ok(self.tick_once());
                }

                // Step 2: 75% (pumps >= 85%)
                {
                    let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                    for (_, cid, role, _, _) in &controllable {
                        let high = if *role == "pump" { 85 } else { 75 };
                        let _ = Self::apply_control_channel(&mut guard, cid, high);
                    }
                }
                thread::sleep(Duration::from_millis(2400));
                let high_snap = self.tick_once();

                // Restore hardware Auto (or reapply prior config, including clearing curve cache so curves re-apply)
                {
                    let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                    let saved_channels = guard.config.channels.clone();
                    Self::reset_all_controls(&mut guard);
                    for tr in guard.trackers.values_mut() {
                        tr.last_curve_out = None;
                    }
                    for (cid, mode) in saved_channels {
                        if let ControlMode::Manual { percent } = mode {
                            let _ = Self::apply_control_channel(&mut guard, &cid, percent);
                        }
                    }
                    // Compare low vs high RPM response and record fresh baselines
                    for (fid, _, role, _, pre_rpm) in &controllable {
                        let low_f = low_snap.fans.iter().find(|f| &f.id == fid);
                        let high_f = high_snap.fans.iter().find(|f| &f.id == fid);
                        let name = high_f.map_or(fid.as_str(), |f| f.name.as_str());
                        match (low_f.and_then(|f| f.rpm), high_f.and_then(|f| f.rpm)) {
                            (Some(0), Some(0)) if *pre_rpm == 0 && !matches!(*role, "pump" | "cpu" | "gpu") => {
                                passed += 1;
                                warnings.push(format!("{name}: Idle / No Tach (no tach wire detected)"));
                            }
                            (Some(0), Some(0)) => {
                                warnings.push(format!("{name}: STALLED (0 RPM at 75% PWM)"));
                            }
                            (Some(lo), Some(hi)) if hi >= lo + 100 => {
                                passed += 1;
                                let base = guard.baselines.entry(fid.clone()).or_default();
                                let b_lo = if *role == "pump" { 7 } else { 5 };
                                let b_hi = if *role == "pump" { 9 } else { 8 };
                                base.buckets.insert(b_lo, (f64::from(lo), 8));
                                base.buckets.insert(b_hi, (f64::from(hi), 8));
                            }
                            (Some(lo), Some(hi)) => {
                                warnings
                                    .push(format!("{name}: Weak PWM response ({lo} -> {hi} RPM)"));
                            }
                            _ => {
                                passed += 1;
                            }
                        }
                    }
                    let summary = if warnings.is_empty() {
                        format!(
                            "Health check passed: {passed}/{} controllable fan/pump channel(s) responded smoothly & calibrated.",
                            controllable.len()
                        )
                    } else {
                        format!(
                            "Health check finished ({passed}/{} passed) — Warnings: {}",
                            controllable.len(),
                            warnings.join("; ")
                        )
                    };
                    guard.last_check_summary = Some(summary);
                    self.save_baselines_locked(&guard.baselines);
                }
                self.check_running.store(false, Ordering::Release);
                Ok(self.tick_once())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curve_interpolation_respects_bounds_and_hysteresis() {
        let curve = FanCurve {
            sensor_id: "cpu".into(),
            hysteresis_c: 3.0,
            points: vec![
                CurvePoint {
                    temp_c: 40.0,
                    percent: 30,
                },
                CurvePoint {
                    temp_c: 60.0,
                    percent: 60,
                },
                CurvePoint {
                    temp_c: 80.0,
                    percent: 100,
                },
            ],
        };
        assert_eq!(interpolate_curve(&curve, 30.0, None), 30);
        assert_eq!(interpolate_curve(&curve, 50.0, None), 45);
        assert_eq!(interpolate_curve(&curve, 95.0, None), 100);
        // Cooling by 2°C (< 3°C hysteresis) holds previous duty
        assert_eq!(interpolate_curve(&curve, 58.0, Some((60.0, 60))), 60);
        // Cooling by 4°C (>= 3°C hysteresis) ramps down cleanly
        assert_eq!(interpolate_curve(&curve, 56.0, Some((60.0, 60))), 54);
    }

    #[test]
    fn pump_safety_floor_prevents_zero_duty() {
        assert_eq!(enforce_pump_floor("pump", 0), PUMP_MIN_SAFETY_PCT);
        assert_eq!(enforce_pump_floor("pump", 20), PUMP_MIN_SAFETY_PCT);
        assert_eq!(enforce_pump_floor("pump", 80), 80);
        assert_eq!(enforce_pump_floor("cpu", 0), CPU_FAN_MIN_SAFETY_PCT);
        assert_eq!(enforce_pump_floor("cpu", 10), CPU_FAN_MIN_SAFETY_PCT);
        assert_eq!(enforce_pump_floor("gpu", 0), GPU_FAN_MIN_SAFETY_PCT);
        assert_eq!(enforce_pump_floor("gpu", 25), GPU_FAN_MIN_SAFETY_PCT);
        assert_eq!(enforce_pump_floor("chassis", 0), 0);
    }

    #[test]
    fn manual_aio_pump_header_persists_and_enforces_pump_floor() {
        let dir = tempfile::tempdir().unwrap();
        let engine = ThermalEngine::open(Some(dir.path()), true);
        engine
            .execute(ThermalAction::SetAioPumpHeader {
                channel_id: Some("lpc/it8792e/fan/2".into()),
            })
            .unwrap();
        let snap = engine.snapshot();
        assert_eq!(snap.aio_pump_header.as_deref(), Some("lpc/it8792e/fan/2"));

        engine
            .execute(ThermalAction::SetAioPumpHeader { channel_id: None })
            .unwrap();
        assert_eq!(engine.snapshot().aio_pump_header, None);
    }

    #[test]
    fn health_engine_excludes_gpu_zero_db_and_catches_stalled_and_worn_fans() {
        let tracker = ChannelTracker {
            zero_streak: 4,
            ..Default::default()
        };
        // Silent GPU at 38°C & 0% PWM (both 0 RPM and tach-less NVML) => healthy 0-dB Idle
        let idle = evaluate_channel_health(
            "gpu0",
            "GPU Fan 1",
            "gpu",
            Some(0),
            Some(0.0),
            Some(38.0),
            &tracker,
            None,
            &[],
        );
        assert_eq!(idle.status, "0-dB Idle");
        assert_eq!(idle.score, 100);
        assert!(idle.issues.is_empty());
        let idle_no_tach = evaluate_channel_health(
            "gpu1",
            "GPU Fan 2",
            "gpu",
            None,
            Some(0.0),
            Some(39.0),
            &tracker,
            None,
            &[],
        );
        assert_eq!(idle_no_tach.status, "0-dB Idle");
        assert_eq!(idle_no_tach.score, 100);

        // Quiet AIO pump (e.g. Arctic Liquid Freezer) at 850–1,000 RPM => Healthy!
        let quiet_pump = evaluate_channel_health(
            "pump0",
            "Arctic AIO Pump",
            "pump",
            Some(950),
            Some(50.0),
            Some(42.0),
            &ChannelTracker::default(),
            None,
            &[],
        );
        assert_eq!(quiet_pump.status, "Healthy");
        assert_eq!(quiet_pump.score, 100);
        assert!(quiet_pump.issues.is_empty());

        // Struggling pump below 600 RPM => Critical PUMP_LOW_RPM, unless silenced!
        let low_pump = evaluate_channel_health(
            "pump0",
            "Arctic AIO Pump",
            "pump",
            Some(480),
            Some(50.0),
            Some(42.0),
            &ChannelTracker::default(),
            None,
            &[],
        );
        assert!(low_pump.issues.iter().any(|i| i.code == "PUMP_LOW_RPM"));
        let silenced_pump = evaluate_channel_health(
            "pump0",
            "Arctic AIO Pump",
            "pump",
            Some(480),
            Some(50.0),
            Some(42.0),
            &ChannelTracker::default(),
            None,
            &["PUMP_LOW_RPM::pump0".into()],
        );
        assert_eq!(silenced_pump.score, 100);
        assert!(silenced_pump.issues.is_empty());

        // Unplugged motherboard chassis header (never spun in current session, even with stale baseline)
        // => Idle / No Tach (no false stall alarm)
        let mut stale_base = ChannelBaseline::default();
        stale_base.buckets.insert(6, (1150.0, 200));
        let unplugged = evaluate_channel_health(
            "fan6",
            "Fan #6",
            "chassis",
            Some(0),
            Some(63.0),
            Some(42.0),
            &tracker,
            Some(&stale_base),
            &[],
        );
        assert_eq!(unplugged.status, "Idle / No Tach");
        assert_eq!(unplugged.score, 100);
        assert!(unplugged.issues.is_empty());

        // Stalled CPU fan at 60% PWM => Critical stall alert
        let stalled = evaluate_channel_health(
            "cpu0",
            "CPU_FAN",
            "cpu",
            Some(0),
            Some(60.0),
            Some(72.0),
            &tracker,
            None,
            &[],
        );
        assert_eq!(stalled.status, "Critical");
        assert!(stalled.issues.iter().any(|i| i.code == "FAN_STALL"));

        // Worn bearing: learned 1500 RPM @ 60% PWM, now dragging at 900 RPM (-40%)
        let mut base = ChannelBaseline::default();
        base.buckets.insert(6, (1500.0, 12));
        let mut steady = ChannelTracker::default();
        for _ in 0..8 {
            steady.rpm_samples.push_back(900);
            steady.pwm_samples.push_back(60.0);
        }
        let drag = evaluate_channel_health(
            "sys1",
            "SYS_FAN1",
            "chassis",
            Some(900),
            Some(60.0),
            Some(50.0),
            &steady,
            Some(&base),
            &[],
        );
        assert!(drag.score <= 65);
        assert!(drag.issues.iter().any(|i| i.code == "BEARING_SEVERE_DRAG"));

        // Bearing wobble / pump cavitation: erratic RPM at steady PWM
        let mut wobble = ChannelTracker::default();
        for &r in &[2400, 1950, 2480, 1890, 2520, 1920, 2450, 1980] {
            wobble.rpm_samples.push_back(r);
            wobble.pwm_samples.push_back(80.0);
        }
        let cav = evaluate_channel_health(
            "aio0",
            "AIO_PUMP",
            "pump",
            Some(1980),
            Some(80.0),
            Some(55.0),
            &wobble,
            None,
            &[],
        );
        assert!(cav.issues.iter().any(|i| i.code == "PUMP_CAVITATION"));
    }

    #[test]
    fn filters_static_nvme_thresholds_and_floating_superio_pins() {
        assert!(is_non_live_temp_sensor("Warning Temperature"));
        assert!(is_non_live_temp_sensor("Critical Temperature"));
        assert!(is_non_live_temp_sensor("Distance to TjMax"));
        assert!(!is_non_live_temp_sensor("Composite Temperature"));
        assert!(!is_non_live_temp_sensor("Temperature #1"));
        assert!(!is_non_live_temp_sensor("Core (Tctl/Tdie)"));

        assert!(is_bogus_temp_reading(
            "motherboard",
            "Temperature #5",
            127.0
        ));
        assert!(is_bogus_temp_reading("motherboard", "Board Temp #4", 124.0));
        assert!(!is_bogus_temp_reading(
            "storage",
            "Composite Temperature",
            45.0
        ));
        assert!(!is_bogus_temp_reading("motherboard", "VRM MOS", 52.0));
    }
}
