//! Native HUD-Only FPS Counter (Zero DLL Injection, Anti-Cheat Safe, Zero Idle Cost)
//!
//! Only runs while the Micro-HUD is visible AND the user has enabled the `fps` HUD tile.
//! - Primary (Administrator): Windows ETW `Microsoft-Windows-DXGI` Present_Start events
//!   for real per-game DirectX/Vulkan/OpenGL FPS, frame time (ms), and 1% Low FPS.
//! - Automatic Fallback (Standard User / idle desktop): `DwmGetCompositionTimingInfo`
//!   live Windows compositor presentation cadence (`DWM`), zero privileges required.

use std::{
    collections::{HashMap, VecDeque},
    mem, ptr,
    sync::{
        Condvar, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::ERROR_SUCCESS,
        Graphics::Dwm::{DWM_TIMING_INFO, DwmGetCompositionTimingInfo},
        System::{
            Diagnostics::Etw::{
                CONTROLTRACE_HANDLE, CloseTrace, ControlTraceW, EVENT_CONTROL_CODE_ENABLE_PROVIDER,
                EVENT_RECORD, EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_LOGFILEW,
                EVENT_TRACE_PROPERTIES, EVENT_TRACE_REAL_TIME_MODE, EnableTraceEx2, OpenTraceW,
                PROCESS_TRACE_MODE_EVENT_RECORD, PROCESS_TRACE_MODE_REAL_TIME, ProcessTrace,
                StartTraceW, TRACE_LEVEL_INFORMATION, WNODE_FLAG_TRACED_GUID,
            },
            Performance::QueryPerformanceFrequency,
        },
    },
    core::GUID,
};

#[link(name = "user32")]
unsafe extern "system" {
    fn GetForegroundWindow() -> *mut core::ffi::c_void;
    fn GetWindowThreadProcessId(hwnd: *mut core::ffi::c_void, process_id: *mut u32) -> u32;
}

const SESSION_NAME: &str = "RustCoreWatchHudFps";
const INVALID_PROCESSTRACE_HANDLE: u64 = u64::MAX;

// Microsoft-Windows-DXGI provider: {CA11C036-0102-4A2D-A6AD-F03CFED5D3C9}
const DXGI_PROVIDER_GUID: GUID = GUID::from_u128(0xca11c036_0102_4a2d_a6ad_f03cfed5d3c9);
const DXGI_PRESENT_START: u16 = 42;
const DXGI_PRESENT_MPO_START: u16 = 54;

#[derive(Debug, Clone, Copy, Default)]
pub struct FpsSnapshot {
    pub fps: Option<f64>,
    pub frame_ms: Option<f64>,
    pub one_pct_low: Option<f64>,
    pub point_one_pct_low: Option<f64>,
    pub stutter_count: u32,
    pub max_frame_ms: Option<f64>,
    pub source: &'static str,
}

#[derive(Default)]
struct EtwBuffer {
    /// Recent QPC timestamps per PID (rolling ~1.2s window, capped per PID).
    by_pid: HashMap<u32, VecDeque<i64>>,
    /// Monotonic cursor per PID so Game Performance Capture consumes each QPC present timestamp once.
    blackbox_last_ts: HashMap<u32, i64>,
    last_event: Option<Instant>,
}

static ACTIVE: AtomicBool = AtomicBool::new(false);
static HUD_ACTIVE: AtomicBool = AtomicBool::new(false);
static BLACKBOX_ACTIVE: AtomicBool = AtomicBool::new(false);
static RUNNING: AtomicBool = AtomicBool::new(false);
static ETW_ACTIVE: AtomicBool = AtomicBool::new(false);
static SELF_PID: AtomicU32 = AtomicU32::new(0);
static CACHED_FG_PID: AtomicU32 = AtomicU32::new(0);

static LATEST: OnceLock<Mutex<FpsSnapshot>> = OnceLock::new();
static ETW_BUF: OnceLock<Mutex<EtwBuffer>> = OnceLock::new();
static ETW_SESSION_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static SAMPLER_WAKE: OnceLock<(Mutex<bool>, Condvar)> = OnceLock::new();

fn sampler_wake() -> &'static (Mutex<bool>, Condvar) {
    SAMPLER_WAKE.get_or_init(|| (Mutex::new(false), Condvar::new()))
}

fn notify_sampler() {
    let (lock, cvar) = sampler_wake();
    let mut flag = lock.lock().unwrap_or_else(|e| e.into_inner());
    *flag = true;
    cvar.notify_all();
}

#[allow(dead_code)]
pub fn is_idle() -> bool {
    !ACTIVE.load(Ordering::Acquire) && !RUNNING.load(Ordering::Acquire)
}

fn etw_session_lock() -> &'static Mutex<()> {
    ETW_SESSION_LOCK.get_or_init(|| Mutex::new(()))
}

/// Cleans up any orphaned real-time ETW trace session left behind by a crashed run.
pub fn cleanup_orphan_session() {
    let _guard = etw_session_lock().lock().unwrap_or_else(|e| e.into_inner());
    stop_etw_session_locked();
}

fn latest_lock() -> &'static Mutex<FpsSnapshot> {
    LATEST.get_or_init(|| Mutex::new(FpsSnapshot::default()))
}

fn etw_buf_lock() -> &'static Mutex<EtwBuffer> {
    ETW_BUF.get_or_init(|| Mutex::new(EtwBuffer::default()))
}

pub fn latest() -> FpsSnapshot {
    if !ACTIVE.load(Ordering::Acquire) {
        return FpsSnapshot::default();
    }
    *latest_lock().lock().unwrap_or_else(|e| e.into_inner())
}

fn sync_active() {
    let enabled = HUD_ACTIVE.load(Ordering::Acquire) || BLACKBOX_ACTIVE.load(Ordering::Acquire);
    if enabled {
        SELF_PID.store(std::process::id(), Ordering::Release);
        ACTIVE.store(true, Ordering::Release);
        if RUNNING
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            thread::spawn(sampler_main);
        }
    } else {
        ACTIVE.store(false, Ordering::Release);
        notify_sampler();
        stop_etw_session();
        *latest_lock().lock().unwrap_or_else(|e| e.into_inner()) = FpsSnapshot::default();
        if let Ok(mut b) = etw_buf_lock().lock() {
            b.by_pid.clear();
            b.blackbox_last_ts.clear();
            b.last_event = None;
        }
    }
}

pub fn set_active(enabled: bool) {
    HUD_ACTIVE.store(enabled, Ordering::Release);
    sync_active();
}

pub fn set_blackbox_active(enabled: bool) {
    BLACKBOX_ACTIVE.store(enabled, Ordering::Release);
    if !enabled && let Ok(mut b) = etw_buf_lock().lock() {
        b.blackbox_last_ts.clear();
    }
    sync_active();
}

/// Drains unseen monotonic DXGI QPC frame deltas (ms) once per tick for Game Performance Capture.
pub fn drain_blackbox_frame_deltas(preferred_pid: u32) -> (u32, Vec<f32>, &'static str) {
    if !ACTIVE.load(Ordering::Acquire) {
        return (0, Vec::new(), "None");
    }
    if !ETW_ACTIVE.load(Ordering::Acquire) {
        let src = latest().source;
        return (0, Vec::new(), if src.is_empty() { "None" } else { src });
    }
    let qpc_freq = qpc_frequency();
    let mut buf = etw_buf_lock().lock().unwrap_or_else(|e| e.into_inner());
    let Some(last_ev) = buf.last_event else {
        let src = latest().source;
        return (0, Vec::new(), if src.is_empty() { "None" } else { src });
    };
    if last_ev.elapsed() > Duration::from_millis(1600) {
        buf.by_pid.clear();
        buf.blackbox_last_ts.clear();
        return (0, Vec::new(), "DWM");
    }
    let fg = if preferred_pid != 0 {
        preferred_pid
    } else {
        foreground_pid()
    };
    let target_pid = if fg != 0 && buf.by_pid.get(&fg).is_some_and(|q| !q.is_empty()) {
        fg
    } else {
        match buf
            .by_pid
            .iter()
            .filter(|&(_, q)| !q.is_empty())
            .max_by_key(|(_, q)| q.len())
        {
            Some((&pid, _)) => pid,
            None => return (0, Vec::new(), "DWM"),
        }
    };

    let Some(timestamps) = buf.by_pid.get(&target_pid).cloned() else {
        return (0, Vec::new(), "DWM");
    };
    let mut prev_ts = buf.blackbox_last_ts.get(&target_pid).copied().unwrap_or(0);
    let mut deltas = Vec::new();
    for ts in timestamps {
        if ts <= prev_ts {
            continue;
        }
        if prev_ts > 0 {
            let dt_ms = ((ts - prev_ts) as f64 / qpc_freq) * 1000.0;
            if dt_ms.is_finite() && dt_ms > 0.05 && dt_ms < 2000.0 {
                deltas.push(dt_ms as f32);
            }
        }
        prev_ts = ts;
        if deltas.len() >= 500 {
            break;
        }
    }
    if prev_ts > 0 {
        buf.blackbox_last_ts.insert(target_pid, prev_ts);
    }
    (target_pid, deltas, "DXGI")
}

pub fn stop() {
    HUD_ACTIVE.store(false, Ordering::Release);
    BLACKBOX_ACTIVE.store(false, Ordering::Release);
    sync_active();
}

fn qpc_frequency() -> f64 {
    let mut freq = 0i64;
    unsafe {
        let _ = QueryPerformanceFrequency(&mut freq);
    }
    if freq > 0 { freq as f64 } else { 10_000_000.0 }
}

fn foreground_pid() -> u32 {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return 0;
        }
        let mut pid = 0u32;
        let _ = GetWindowThreadProcessId(hwnd, &mut pid);
        pid
    }
}

/// Detailed frame-pacing metrics computed from frame delta durations in milliseconds.
#[derive(Debug, Clone, Copy, Default)]
pub struct DetailedFrameMetrics {
    pub avg_fps: f64,
    pub avg_frame_ms: f64,
    pub one_pct_low: Option<f64>,
    pub point_one_pct_low: Option<f64>,
    pub stutter_count: u32,
    pub max_frame_ms: f64,
}

/// Computes `(avg_fps, avg_frame_ms, one_pct_low_fps)` plus 0.1% low & stutter count (>2x median).
pub fn compute_detailed_frame_stats(deltas_ms: &[f64]) -> Option<DetailedFrameMetrics> {
    let valid: Vec<f64> = deltas_ms
        .iter()
        .copied()
        .filter(|d| d.is_finite() && *d > 0.05 && *d < 2000.0)
        .collect();
    if valid.is_empty() {
        return None;
    }
    let sum: f64 = valid.iter().sum();
    let avg_ms = sum / valid.len() as f64;
    if avg_ms <= 0.0 {
        return None;
    }
    let fps = (1000.0 / avg_ms).clamp(0.0, 9999.0);
    let mut sorted = valid;
    sorted.sort_by(|a, b| a.total_cmp(b));
    let median_ms = sorted[sorted.len() / 2];
    let max_frame_ms = *sorted.last().unwrap_or(&avg_ms);
    let stutter_threshold = (median_ms * 2.0).max(16.7);
    let stutter_count = sorted.iter().filter(|&&d| d > stutter_threshold).count() as u32;
    let one_pct_low = if sorted.len() >= 12 {
        let idx = ((sorted.len() as f64) * 0.99).floor() as usize;
        let p99_ms = sorted[idx.min(sorted.len() - 1)];
        if p99_ms > 0.05 {
            Some((1000.0 / p99_ms).clamp(0.0, fps))
        } else {
            None
        }
    } else {
        None
    };
    let point_one_pct_low = if sorted.len() >= 30 {
        let idx = ((sorted.len() as f64) * 0.999).floor() as usize;
        let p999_ms = sorted[idx.min(sorted.len() - 1)];
        if p999_ms > 0.05 {
            Some((1000.0 / p999_ms).clamp(0.0, one_pct_low.unwrap_or(fps)))
        } else {
            None
        }
    } else {
        None
    };
    Some(DetailedFrameMetrics {
        avg_fps: fps,
        avg_frame_ms: avg_ms,
        one_pct_low,
        point_one_pct_low,
        stutter_count,
        max_frame_ms,
    })
}

fn compute_etw_snapshot(qpc_freq: f64) -> Option<FpsSnapshot> {
    let mut buf = etw_buf_lock().lock().unwrap_or_else(|e| e.into_inner());
    let last = buf.last_event?;
    if last.elapsed() > Duration::from_millis(1600) {
        buf.by_pid.clear();
        return None;
    }
    let fg = foreground_pid();
    // Prefer foreground window's DXGI stream; if empty (e.g. borderless helper/launcher),
    // fall back to the PID with the most recent DXGI presents in the active window.
    let target_pid = if fg != 0 && buf.by_pid.get(&fg).is_some_and(|q| q.len() >= 2) {
        fg
    } else {
        buf.by_pid
            .iter()
            .filter(|&(_, q)| q.len() >= 2)
            .max_by_key(|(_, q)| q.len())
            .map(|(&pid, _)| pid)?
    };

    let q = buf.by_pid.get(&target_pid)?;
    if q.len() < 2 {
        return None;
    }
    let newest = *q.back()?;
    let window_ticks = (qpc_freq * 1.1) as i64;
    let mut deltas = Vec::with_capacity(q.len());
    let mut prev = None;
    for &ts in q.iter() {
        if newest.saturating_sub(ts) <= window_ticks {
            if let Some(p) = prev {
                let dt_ticks = ts.saturating_sub(p);
                if dt_ticks > 0 {
                    deltas.push((dt_ticks as f64 / qpc_freq) * 1000.0);
                }
            }
            prev = Some(ts);
        }
    }
    let stats = compute_detailed_frame_stats(&deltas)?;
    Some(FpsSnapshot {
        fps: Some(stats.avg_fps),
        frame_ms: Some(stats.avg_frame_ms),
        one_pct_low: stats.one_pct_low,
        point_one_pct_low: stats.point_one_pct_low,
        stutter_count: stats.stutter_count,
        max_frame_ms: Some(stats.max_frame_ms),
        source: "DXGI",
    })
}

fn build_trace_properties() -> (Vec<u8>, Vec<u16>) {
    let wide_name = crate::native::wide(SESSION_NAME);
    let props_size = mem::size_of::<EVENT_TRACE_PROPERTIES>();
    let name_bytes = wide_name.len() * mem::size_of::<u16>();
    let total_size = props_size + name_bytes + 64;
    let mut buf = vec![0u8; total_size];
    unsafe {
        let props = buf.as_mut_ptr().cast::<EVENT_TRACE_PROPERTIES>();
        (*props).Wnode.BufferSize = total_size as u32;
        (*props).Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        (*props).Wnode.ClientContext = 1; // QPC high-res clock
        (*props).BufferSize = 64;
        (*props).MinimumBuffers = 2;
        (*props).MaximumBuffers = 8;
        (*props).LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
        (*props).FlushTimer = 1;
        (*props).LoggerNameOffset = props_size as u32;
    }
    (buf, wide_name)
}

fn stop_etw_session_locked() {
    let (mut buf, wide_name) = build_trace_properties();
    unsafe {
        let _ = ControlTraceW(
            CONTROLTRACE_HANDLE { Value: 0 },
            wide_name.as_ptr(),
            buf.as_mut_ptr().cast::<EVENT_TRACE_PROPERTIES>(),
            EVENT_TRACE_CONTROL_STOP,
        );
    }
    ETW_ACTIVE.store(false, Ordering::Release);
}

fn stop_etw_session() {
    let _guard = etw_session_lock().lock().unwrap_or_else(|e| e.into_inner());
    stop_etw_session_locked();
}

unsafe extern "system" fn etw_event_callback(record: *mut EVENT_RECORD) {
    if record.is_null() || !ACTIVE.load(Ordering::Relaxed) {
        return;
    }
    let hdr = unsafe { &(*record).EventHeader };
    let id = hdr.EventDescriptor.Id;
    if id != DXGI_PRESENT_START && id != DXGI_PRESENT_MPO_START {
        return;
    }
    let pid = hdr.ProcessId;
    if pid == 0 || pid == SELF_PID.load(Ordering::Relaxed) {
        return;
    }
    let ts = hdr.TimeStamp;
    if let Ok(mut buf) = etw_buf_lock().try_lock() {
        let q = buf
            .by_pid
            .entry(pid)
            .or_insert_with(|| VecDeque::with_capacity(256));
        if q.len() >= 600 {
            q.pop_front();
        }
        q.push_back(ts);
        if buf.by_pid.len() > 24 {
            let fg = CACHED_FG_PID.load(Ordering::Relaxed);
            buf.by_pid
                .retain(|&k, v| k == fg || k == pid || v.len() > 4);
        }
        buf.last_event = Some(Instant::now());
    }
}

fn try_start_etw_thread() -> bool {
    let _guard = etw_session_lock().lock().unwrap_or_else(|e| e.into_inner());
    stop_etw_session_locked();
    let (mut buf, wide_name) = build_trace_properties();
    let mut session = CONTROLTRACE_HANDLE { Value: 0 };
    let start_rc = unsafe {
        StartTraceW(
            &mut session,
            wide_name.as_ptr(),
            buf.as_mut_ptr().cast::<EVENT_TRACE_PROPERTIES>(),
        )
    };
    if start_rc != ERROR_SUCCESS {
        return false;
    }
    let enable_rc = unsafe {
        EnableTraceEx2(
            session,
            &DXGI_PROVIDER_GUID,
            EVENT_CONTROL_CODE_ENABLE_PROVIDER,
            TRACE_LEVEL_INFORMATION as u8,
            0xFFFF_FFFF_FFFF_FFFF,
            0,
            0,
            ptr::null(),
        )
    };
    if enable_rc != ERROR_SUCCESS {
        stop_etw_session_locked();
        return false;
    }
    ETW_ACTIVE.store(true, Ordering::Release);
    thread::spawn(move || {
        let mut name_copy = crate::native::wide(SESSION_NAME);
        let mut logfile: EVENT_TRACE_LOGFILEW = unsafe { mem::zeroed() };
        logfile.LoggerName = name_copy.as_mut_ptr();
        logfile.Anonymous1.ProcessTraceMode =
            PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
        logfile.Anonymous2.EventRecordCallback = Some(etw_event_callback);
        let handle = unsafe { OpenTraceW(&mut logfile) };
        if handle.Value != INVALID_PROCESSTRACE_HANDLE {
            let mut handles = [handle];
            unsafe {
                let _ = ProcessTrace(handles.as_mut_ptr(), 1, ptr::null(), ptr::null());
                let _ = CloseTrace(handle);
            }
        }
        ETW_ACTIVE.store(false, Ordering::Release);
    });
    true
}

fn read_dwm_timing() -> Option<(u64, f64)> {
    let mut info: DWM_TIMING_INFO = unsafe { mem::zeroed() };
    info.cbSize = mem::size_of::<DWM_TIMING_INFO>() as u32;
    let hr = unsafe { DwmGetCompositionTimingInfo(ptr::null_mut(), &mut info) };
    if hr < 0 {
        return None;
    }
    let frames = if info.cFrameDisplayed > 0 {
        info.cFrameDisplayed
    } else {
        info.cFrame
    };
    let max_hz = if info.rateRefresh.uiDenominator > 0 {
        (info.rateRefresh.uiNumerator as f64 / info.rateRefresh.uiDenominator as f64)
            .clamp(30.0, 540.0)
    } else {
        240.0
    };
    Some((frames, max_hz))
}

fn sampler_main() {
    let qpc_freq = qpc_frequency();
    let _etw_started = try_start_etw_thread();

    let mut prev_dwm: Option<(u64, Instant)> = read_dwm_timing().map(|(f, _)| (f, Instant::now()));
    let mut smooth_dwm_fps: Option<f64> = None;

    while ACTIVE.load(Ordering::Acquire) {
        {
            let (lock, cvar) = sampler_wake();
            let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            if !*guard && ACTIVE.load(Ordering::Acquire) {
                let (next_guard, _) = cvar
                    .wait_timeout(guard, Duration::from_millis(350))
                    .unwrap_or_else(|e| e.into_inner());
                guard = next_guard;
            }
            *guard = false;
        }
        if !ACTIVE.load(Ordering::Acquire) {
            break;
        }
        // Cache foreground PID off-callback so ETW Present callbacks avoid GetForegroundWindow() lock contention.
        CACHED_FG_PID.store(foreground_pid(), Ordering::Relaxed);

        // 1. Prefer real per-game DXGI ETW Present telemetry whenever active.
        if ETW_ACTIVE.load(Ordering::Acquire)
            && let Some(etw_snap) = compute_etw_snapshot(qpc_freq)
        {
            *latest_lock().lock().unwrap_or_else(|e| e.into_inner()) = etw_snap;
            continue;
        }

        // 2. Fallback: live Windows DWM compositor presentation cadence (works as Standard User).
        if let Some((frames, max_hz)) = read_dwm_timing() {
            let now = Instant::now();
            if let Some((prev_frames, prev_at)) = prev_dwm {
                let dt = now.duration_since(prev_at).as_secs_f64();
                if dt >= 0.25 && frames >= prev_frames {
                    let df = (frames - prev_frames) as f64;
                    let raw_fps = (df / dt).clamp(0.0, max_hz * 1.15);
                    let blended = match smooth_dwm_fps {
                        Some(old) => old * 0.45 + raw_fps * 0.55,
                        None => raw_fps,
                    };
                    smooth_dwm_fps = Some(blended);
                    let frame_ms = if blended >= 1.0 {
                        Some(1000.0 / blended)
                    } else {
                        None
                    };
                    *latest_lock().lock().unwrap_or_else(|e| e.into_inner()) = FpsSnapshot {
                        fps: Some(blended),
                        frame_ms,
                        one_pct_low: None,
                        point_one_pct_low: None,
                        stutter_count: 0,
                        max_frame_ms: frame_ms,
                        source: "DWM",
                    };
                    prev_dwm = Some((frames, now));
                }
            } else {
                prev_dwm = Some((frames, now));
            }
        }
    }

    stop_etw_session();
    RUNNING.store(false, Ordering::Release);
    // Guard against a concurrent set_active(true) right before RUNNING became false.
    if ACTIVE.load(Ordering::Acquire)
        && RUNNING
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    {
        thread::spawn(sampler_main);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_fps_and_one_percent_low_from_frame_deltas() {
        let mut steady_144 = vec![1000.0 / 144.0; 100];
        let stats = compute_detailed_frame_stats(&steady_144).unwrap();
        assert!((stats.avg_fps - 144.0).abs() < 0.2);
        assert!((stats.avg_frame_ms - 6.944).abs() < 0.05);
        assert!((stats.one_pct_low.unwrap() - 144.0).abs() < 0.2);
        assert_eq!(stats.stutter_count, 0);

        // Inject a 25ms hitch (40 FPS 1% low) into 100 frames
        steady_144[99] = 25.0;
        let stats2 = compute_detailed_frame_stats(&steady_144).unwrap();
        assert!(stats2.avg_fps > 130.0);
        assert!(stats2.one_pct_low.unwrap() < 45.0);
        assert_eq!(stats2.stutter_count, 1);
    }

    #[test]
    fn dwm_timing_query_does_not_crash() {
        let _ = read_dwm_timing();
    }

    #[test]
    fn fps_sampler_starts_strictly_idle() {
        assert!(is_idle());
    }
}
