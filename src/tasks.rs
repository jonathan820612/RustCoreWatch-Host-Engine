use crate::{
    native,
    system_controls::{Service, require_admin},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    mem,
    net::{Ipv4Addr, Ipv6Addr},
    path::{Path, PathBuf},
    ptr,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};
use sysinfo::{ProcessesToUpdate, System};
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, ERROR_INSUFFICIENT_BUFFER, ERROR_MORE_DATA, FILETIME, GetLastError, HANDLE,
    },
    NetworkManagement::IpHelper::*,
    Networking::WinSock::{AF_INET, AF_INET6},
    System::{Services::*, Threading::*},
};
use wmi::WMIConnection;

#[derive(Serialize)]
pub struct ProcessTelemetry {
    cpu_pct: f32,
    per_core_cpu: Vec<f32>,
    ram_used: u64,
    ram_total: u64,
    gpu_pct: Option<f32>,
    uptime_secs: u64,
    total_processes: usize,
    total_threads: u32,
    total_handles: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessRule {
    pub priority: Option<String>,
    pub affinity: Option<String>,
}

#[derive(Serialize)]
pub struct Snapshot {
    processes: Vec<Process>,
    services: Vec<ServiceRow>,
    sockets: Vec<Socket>,
    telemetry: ProcessTelemetry,
    rules: HashMap<String, ProcessRule>,
    elevated: bool,
    errors: Vec<String>,
}

#[derive(Serialize)]
struct Process {
    pid: u32,
    parent_pid: Option<u32>,
    name: String,
    status: String,
    priority: &'static str,
    affinity: String,
    has_rule: bool,
    cpu: f32,
    ram: u64,
    handles: Option<u32>,
    threads: Option<u32>,
    start_time: u64,
    disk_read: u64,
    disk_written: u64,
    path: Option<PathBuf>,
    cmd_line: Option<String>,
    token: Option<String>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Counts {
    process_id: u32,
    parent_process_id: Option<u32>,
    name: Option<String>,
    handle_count: u32,
    thread_count: u32,
    working_set_size: Option<u64>,
    executable_path: Option<String>,
    command_line: Option<String>,
}

#[derive(Clone, Serialize)]
pub struct ServiceRow {
    pub name: String,
    pub display_name: String,
    pub state: String,
    pub start_mode: String,
    pub start_name: Option<String>,
    pub delayed_auto_start: Option<bool>,
    pub process_id: Option<u32>,
    pub binary_path: Option<String>,
}

unsafe fn ptr_wide_to_string(ptr: *const u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    unsafe {
        while *ptr.add(len) != 0 && len < 4096 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len))
    }
}

fn scm_state_str(code: u32) -> &'static str {
    match code {
        SERVICE_RUNNING => "Running",
        SERVICE_STOPPED => "Stopped",
        SERVICE_PAUSED => "Paused",
        SERVICE_START_PENDING => "Start Pending",
        SERVICE_STOP_PENDING => "Stop Pending",
        SERVICE_CONTINUE_PENDING => "Continue Pending",
        SERVICE_PAUSE_PENDING => "Pause Pending",
        _ => "Unknown",
    }
}

fn scm_start_mode(code: u32) -> &'static str {
    match code {
        SERVICE_AUTO_START => "Auto",
        SERVICE_DEMAND_START => "Manual",
        SERVICE_DISABLED => "Disabled",
        SERVICE_BOOT_START => "Boot",
        SERVICE_SYSTEM_START => "System",
        _ => "Unknown",
    }
}

/// Fast native Win32 SCM enumeration (zero WMI latency; ~15ms for all Windows services).
pub fn enum_services_native() -> Result<Vec<ServiceRow>, String> {
    let scm = unsafe { OpenSCManagerW(ptr::null(), ptr::null(), SC_MANAGER_ENUMERATE_SERVICE) };
    if scm.is_null() {
        return Err(std::io::Error::last_os_error().to_string());
    }
    struct ScGuard(SC_HANDLE);
    impl Drop for ScGuard {
        fn drop(&mut self) {
            unsafe {
                CloseServiceHandle(self.0);
            }
        }
    }
    let _scm_guard = ScGuard(scm);

    let mut needed = 0u32;
    let mut returned = 0u32;
    let mut resume = 0u32;
    let mut buf = vec![0u8; 65_536];
    let mut rows = Vec::with_capacity(280);

    loop {
        let ok = unsafe {
            EnumServicesStatusExW(
                scm,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_STATE_ALL,
                buf.as_mut_ptr(),
                buf.len() as u32,
                &mut needed,
                &mut returned,
                &mut resume,
                ptr::null(),
            )
        };
        let err = if ok == 0 {
            unsafe { GetLastError() }
        } else {
            0
        };
        if ok == 0 && err != ERROR_MORE_DATA {
            if err == ERROR_INSUFFICIENT_BUFFER && needed as usize > buf.len() {
                buf.resize(needed as usize + 4096, 0);
                continue;
            }
            return Err(std::io::Error::from_raw_os_error(err as i32).to_string());
        }

        let entries = unsafe {
            std::slice::from_raw_parts(
                buf.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(),
                returned as usize,
            )
        };
        let mut cfg_buf = vec![0u8; 8192];
        for entry in entries {
            let name = unsafe { ptr_wide_to_string(entry.lpServiceName) };
            let display_name = unsafe { ptr_wide_to_string(entry.lpDisplayName) };
            let state = scm_state_str(entry.ServiceStatusProcess.dwCurrentState).to_owned();
            let pid = entry.ServiceStatusProcess.dwProcessId;
            let process_id = (pid > 0).then_some(pid);

            let mut start_mode = "Manual".to_owned();
            let mut start_name = None;
            let mut binary_path = None;
            let mut delayed_auto_start = None;

            let svc = unsafe { OpenServiceW(scm, entry.lpServiceName, SERVICE_QUERY_CONFIG) };
            if !svc.is_null() {
                let _svc_guard = ScGuard(svc);
                let mut bytes_needed = 0u32;
                let mut queried = unsafe {
                    QueryServiceConfigW(
                        svc,
                        cfg_buf.as_mut_ptr().cast(),
                        cfg_buf.len() as u32,
                        &mut bytes_needed,
                    )
                };
                if queried == 0
                    && unsafe { GetLastError() } == ERROR_INSUFFICIENT_BUFFER
                    && bytes_needed as usize > cfg_buf.len()
                    && bytes_needed <= 65_536
                {
                    cfg_buf.resize(bytes_needed as usize, 0);
                    queried = unsafe {
                        QueryServiceConfigW(
                            svc,
                            cfg_buf.as_mut_ptr().cast(),
                            cfg_buf.len() as u32,
                            &mut bytes_needed,
                        )
                    };
                }
                if queried != 0 {
                    let cfg = unsafe { &*cfg_buf.as_ptr().cast::<QUERY_SERVICE_CONFIGW>() };
                    start_mode = scm_start_mode(cfg.dwStartType).to_owned();
                    let acct = unsafe { ptr_wide_to_string(cfg.lpServiceStartName) };
                    if !acct.is_empty() {
                        start_name = Some(acct);
                    }
                    let bin = unsafe { ptr_wide_to_string(cfg.lpBinaryPathName) };
                    if !bin.is_empty() {
                        binary_path = Some(bin);
                    }
                    if cfg.dwStartType == SERVICE_AUTO_START {
                        let mut delayed = SERVICE_DELAYED_AUTO_START_INFO {
                            fDelayedAutostart: 0,
                        };
                        let mut d_needed = 0u32;
                        if unsafe {
                            QueryServiceConfig2W(
                                svc,
                                SERVICE_CONFIG_DELAYED_AUTO_START_INFO,
                                (&mut delayed as *mut SERVICE_DELAYED_AUTO_START_INFO).cast(),
                                mem::size_of::<SERVICE_DELAYED_AUTO_START_INFO>() as u32,
                                &mut d_needed,
                            )
                        } != 0
                        {
                            delayed_auto_start = Some(delayed.fDelayedAutostart != 0);
                        }
                    }
                }
            }

            rows.push(ServiceRow {
                name,
                display_name,
                state,
                start_mode,
                start_name,
                delayed_auto_start,
                process_id,
                binary_path,
            });
        }

        if ok != 0 {
            break;
        }
        if needed as usize > buf.len() {
            buf.resize(needed as usize + 4096, 0);
        }
    }
    Ok(rows)
}

fn cached_wmi_counts() -> HashMap<u32, Counts> {
    const COUNTS_CACHE_TTL: Duration = Duration::from_secs(10);
    type CountsCache = Option<(Instant, HashMap<u32, Counts>)>;
    static CACHE: OnceLock<Mutex<CountsCache>> = OnceLock::new();
    let lock = CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = lock.lock()
        && let Some((ts, map)) = guard.as_ref()
        && ts.elapsed() < COUNTS_CACHE_TTL
    {
        return map.clone();
    }
    let fresh = WMIConnection::new()
        .ok()
        .and_then(|wmi| {
            wmi.raw_query::<Counts>("SELECT ProcessId,ParentProcessId,Name,HandleCount,ThreadCount,WorkingSetSize,ExecutablePath,CommandLine FROM Win32_Process")
                .ok()
        })
        .unwrap_or_default()
        .into_iter()
        .map(|row| (row.process_id, row))
        .collect::<HashMap<_, _>>();
    if !fresh.is_empty()
        && let Ok(mut guard) = lock.lock()
    {
        *guard = Some((Instant::now(), fresh.clone()));
    }
    fresh
}

pub fn snapshot(gpu_pct: Option<f32>, rules_dir: Option<&Path>) -> Snapshot {
    let rules = load_rules(rules_dir);
    let mut system = System::new();
    system.refresh_cpu_usage();
    system.refresh_memory();
    system.refresh_processes(ProcessesToUpdate::All, true);
    let start = Instant::now();

    // Collect handle/thread counts, native SCM services, and TCP/UDP sockets concurrently
    // while waiting for sysinfo's CPU sampling interval!
    let (counts, svc_res, (sockets, socket_errors)) = std::thread::scope(|s| {
        let h_counts = s.spawn(cached_wmi_counts);
        let h_svc = s.spawn(enum_services_native);
        let h_sock = s.spawn(sockets);
        (
            h_counts.join().unwrap_or_default(),
            h_svc
                .join()
                .unwrap_or_else(|_| Err("SCM worker panicked".into())),
            h_sock.join().unwrap_or_else(|_| (Vec::new(), Vec::new())),
        )
    });

    std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL.saturating_sub(start.elapsed()));
    system.refresh_cpu_usage();
    system.refresh_memory();
    system.refresh_processes(ProcessesToUpdate::All, true);
    let cpus = std::thread::available_parallelism().map_or(1, |cpus| cpus.get()) as f32;
    let mut seen_pids = std::collections::HashSet::with_capacity(system.processes().len() + 16);
    let mut total_threads: u32 = 0;
    let mut total_handles: u32 = 0;
    let mut processes: Vec<Process> = system
        .processes()
        .values()
        .filter_map(|process| {
            let pid = process.pid().as_u32();
            if pid == 0 {
                return None;
            }
            seen_pids.insert(pid);
            let name = process.name().to_string_lossy().into_owned();
            let info = counts.get(&pid);
            let (token, mut priority, mut affinity) = inspect_process_win32(process);
            let rule_key = name.to_ascii_lowercase();
            let matched_rule = rules.get(&rule_key);
            let has_rule = matched_rule.is_some();
            if let (Some(tok), Some(rule)) = (token.as_deref(), matched_rule) {
                if let Some(ref p_lvl) = rule.priority
                    && let Ok(desired_class) = parse_priority_class(p_lvl)
                    && priority != priority_class_label(desired_class)
                    && set_priority(pid, tok, p_lvl).is_ok()
                {
                    priority = priority_class_label(desired_class);
                }
                if let Some(ref a_preset) = rule.affinity
                    && set_affinity(pid, tok, a_preset).is_ok()
                    && let Ok(m) = affinity_preset_mask(a_preset, cpus as usize)
                {
                    affinity = format_affinity_mask(m);
                }
            }
            let disk = process.disk_usage();
            let handles = info.map(|row| row.handle_count);
            let threads = info.map(|row| row.thread_count);
            if let Some(h) = handles {
                total_handles = total_handles.saturating_add(h);
            }
            if let Some(t) = threads {
                total_threads = total_threads.saturating_add(t);
            }
            let cmd = info
                .and_then(|row| row.command_line.clone())
                .filter(|s| !s.trim().is_empty())
                .or_else(|| {
                    let parts: Vec<String> = process
                        .cmd()
                        .iter()
                        .map(|s| s.to_string_lossy().into_owned())
                        .collect();
                    (!parts.is_empty()).then(|| parts.join(" "))
                });
            let path = process
                .exe()
                .filter(|path| path.is_absolute())
                .map(PathBuf::from)
                .or_else(|| {
                    info.and_then(|row| row.executable_path.as_deref())
                        .filter(|p| !p.trim().is_empty())
                        .map(PathBuf::from)
                });
            Some(Process {
                pid,
                parent_pid: info
                    .and_then(|row| row.parent_process_id)
                    .or_else(|| process.parent().map(|p| p.as_u32())),
                name,
                status: format!("{:?}", process.status()),
                priority,
                affinity,
                has_rule,
                cpu: (process.cpu_usage() / cpus).clamp(0.0, 100.0),
                ram: process.memory(),
                path,
                cmd_line: cmd,
                handles,
                threads,
                start_time: process.start_time(),
                disk_read: disk.total_read_bytes,
                disk_written: disk.total_written_bytes,
                token,
            })
        })
        .collect();
    // Merge any processes reported by Win32_Process that sysinfo could not open/enumerate
    // (e.g. protected/elevated/AppContainer processes).
    for (pid, info) in &counts {
        if *pid == 0 || seen_pids.contains(pid) {
            continue;
        }
        let Some(name) = info.name.as_deref().filter(|n| !n.trim().is_empty()) else {
            continue;
        };
        total_handles = total_handles.saturating_add(info.handle_count);
        total_threads = total_threads.saturating_add(info.thread_count);
        processes.push(Process {
            pid: *pid,
            parent_pid: info.parent_process_id,
            name: name.to_owned(),
            status: "Run".into(),
            priority: "—",
            affinity: "—".into(),
            has_rule: false,
            cpu: 0.0,
            ram: info.working_set_size.unwrap_or(0),
            handles: Some(info.handle_count),
            threads: Some(info.thread_count),
            start_time: 0,
            disk_read: 0,
            disk_written: 0,
            path: info
                .executable_path
                .as_deref()
                .filter(|p| !p.trim().is_empty())
                .map(PathBuf::from),
            cmd_line: info
                .command_line
                .as_deref()
                .filter(|c| !c.trim().is_empty())
                .map(str::to_owned),
            token: None,
        });
    }
    let telemetry = ProcessTelemetry {
        cpu_pct: system.global_cpu_usage().clamp(0.0, 100.0),
        per_core_cpu: system
            .cpus()
            .iter()
            .map(|c| c.cpu_usage().clamp(0.0, 100.0))
            .collect(),
        ram_used: system.used_memory(),
        ram_total: system.total_memory(),
        gpu_pct,
        uptime_secs: System::uptime(),
        total_processes: processes.len(),
        total_threads,
        total_handles,
    };
    let mut errors = Vec::new();
    if counts.is_empty() {
        errors.push("Windows process handle and thread counts are unavailable.".into());
    }
    let services = svc_res.unwrap_or_else(|error| {
        errors.push(format!("Windows services: {error}"));
        Vec::new()
    });
    errors.extend(socket_errors);
    Snapshot {
        processes,
        services,
        sockets,
        telemetry,
        rules,
        elevated: native::elevated(),
        errors,
    }
}

struct ProcessHandle(HANDLE);
impl ProcessHandle {
    fn open(pid: u32, flags: u32) -> Result<Self, String> {
        let handle = unsafe { OpenProcess(flags, 0, pid) };
        if handle.is_null() {
            Err(std::io::Error::last_os_error().to_string())
        } else {
            Ok(Self(handle))
        }
    }
}
impl Drop for ProcessHandle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

fn identity(handle: &ProcessHandle) -> Option<u64> {
    let [mut creation, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
    (unsafe { GetProcessTimes(handle.0, &mut creation, &mut exit, &mut kernel, &mut user) } != 0)
        .then(|| (u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime))
}

fn priority_class_label(class: u32) -> &'static str {
    match class {
        IDLE_PRIORITY_CLASS => "Idle",
        BELOW_NORMAL_PRIORITY_CLASS => "Below Normal",
        NORMAL_PRIORITY_CLASS => "Normal",
        ABOVE_NORMAL_PRIORITY_CLASS => "Above Normal",
        HIGH_PRIORITY_CLASS => "High",
        REALTIME_PRIORITY_CLASS => "Realtime",
        _ => "—",
    }
}

fn parse_priority_class(level: &str) -> Result<u32, String> {
    match level.trim().to_ascii_lowercase().as_str() {
        "idle" => Ok(IDLE_PRIORITY_CLASS),
        "below_normal" => Ok(BELOW_NORMAL_PRIORITY_CLASS),
        "normal" => Ok(NORMAL_PRIORITY_CLASS),
        "above_normal" => Ok(ABOVE_NORMAL_PRIORITY_CLASS),
        "high" => Ok(HIGH_PRIORITY_CLASS),
        "realtime" => Err("Refusing to set Realtime priority to prevent system lockups.".into()),
        other => Err(format!("Unsupported priority level '{other}'.")),
    }
}

fn format_affinity_mask(mask: usize) -> String {
    if mask == 0 {
        return "—".into();
    }
    let bits = usize::BITS as usize;
    let mut ranges = Vec::new();
    let mut i = 0;
    while i < bits {
        if (mask & (1usize << i)) != 0 {
            let start = i;
            while i + 1 < bits && (mask & (1usize << (i + 1))) != 0 {
                i += 1;
            }
            if start == i {
                ranges.push(start.to_string());
            } else {
                ranges.push(format!("{start}-{i}"));
            }
        }
        i += 1;
    }
    if ranges.is_empty() {
        "—".into()
    } else {
        ranges.join(",")
    }
}

fn affinity_preset_mask(preset: &str, logical_cores: usize) -> Result<usize, String> {
    let n = logical_cores.clamp(1, usize::BITS as usize - 1);
    let all_mask = (1usize << n) - 1;
    match preset.trim().to_ascii_lowercase().as_str() {
        "all" => Ok(all_mask),
        "first_half" => {
            let half = (n / 2).max(1);
            Ok((1usize << half) - 1)
        }
        "second_half" => {
            if n < 2 {
                return Ok(1);
            }
            let half = n / 2;
            Ok(all_mask & !((1usize << half) - 1))
        }
        "even" => {
            let mut m = 0usize;
            for i in (0..n).step_by(2) {
                m |= 1usize << i;
            }
            Ok(m.max(1))
        }
        other => Err(format!("Unsupported CPU affinity preset '{other}'.")),
    }
}

fn inspect_process_win32(process: &sysinfo::Process) -> (Option<String>, &'static str, String) {
    let pid = process.pid().as_u32();
    let name = process.name().to_string_lossy();
    let Ok(handle) = ProcessHandle::open(pid, PROCESS_QUERY_LIMITED_INFORMATION) else {
        return (None, "—", "—".into());
    };
    let class = unsafe { GetPriorityClass(handle.0) };
    let priority = priority_class_label(class);
    let mut proc_mask = 0usize;
    let mut sys_mask = 0usize;
    let affinity =
        if unsafe { GetProcessAffinityMask(handle.0, &mut proc_mask, &mut sys_mask) } != 0 {
            format_affinity_mask(proc_mask)
        } else {
            "—".into()
        };
    let token = if protected(pid, &name) {
        None
    } else {
        identity(&handle)
            .filter(|&created| {
                (created.saturating_sub(116_444_736_000_000_000) / 10_000_000)
                    == process.start_time()
            })
            .map(|value| value.to_string())
    };
    (token, priority, affinity)
}

pub(crate) fn process_token(process: &sysinfo::Process) -> Option<String> {
    inspect_process_win32(process).0
}

fn protected(pid: u32, name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let stem = lower.strip_suffix(".exe").unwrap_or(&lower);
    pid <= 4
        || pid == std::process::id()
        || matches!(
            stem,
            "csrss"
                | "lsass"
                | "wininit"
                | "winlogon"
                | "smss"
                | "services"
                | "svchost"
                | "dwm"
                | "explorer"
                | "pwsh"
                | "powershell"
                | "system"
                | "registry"
                | "vgc"
                | "vgtray"
                | "easyanticheat"
                | "easyanticheat_eos"
                | "beservice"
                | "eaanticheat.gameservice"
                | "eaanticheat.gameservicelauncher"
                | "faceitclient"
                | "faceitservice"
                | "ace-service64"
                | "sguard64"
                | "sguardsvc64"
                | "ricochet"
        )
}

fn is_protected_service(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "rpcss"
            | "dcomlaunch"
            | "rpceptmapper"
            | "plugplay"
            | "power"
            | "samss"
            | "lsm"
            | "windefend"
            | "securityhealthservice"
            | "bfe"
            | "mpssvc"
            | "eventlog"
            | "cryptsvc"
            | "dhcp"
            | "dnscache"
            | "nsi"
            | "brokerinfrastructure"
            | "systemeventsbroker"
            | "gpsvc"
            | "profsvc"
            | "vgc"
            | "vgk"
            | "easyanticheat"
            | "easyanticheat_eos"
            | "beservice"
            | "bedaisy"
            | "eaanticheatservice"
            | "faceit"
            | "faceitservice"
            | "ace-game"
            | "ace-base"
    )
}

pub fn terminate(pid: u32, token: &str) -> Result<(), String> {
    let handle = ProcessHandle::open(pid, PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE)?;
    if !identity(&handle).is_some_and(|creation| token.parse::<u64>() == Ok(creation)) {
        return Err(
            "That process has exited or the PID has been reused. Refresh the snapshot.".into(),
        );
    }
    let (mut critical, mut size) = (0, 32768);
    let mut path = vec![0u16; size as usize];
    if unsafe { IsProcessCritical(handle.0, &mut critical) } == 0
        || critical != 0
        || unsafe { QueryFullProcessImageNameW(handle.0, 0, path.as_mut_ptr(), &mut size) } == 0
    {
        return Err("Windows protects this process or its identity could not be verified.".into());
    }
    let path = String::from_utf16_lossy(&path[..size as usize]);
    if protected(pid, path.rsplit('\\').next().unwrap_or(&path)) {
        return Err("This Windows or CoreWatch process is protected.".into());
    }
    if unsafe { TerminateProcess(handle.0, 1) } == 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(())
}

pub fn set_priority(pid: u32, token: &str, level: &str) -> Result<(), String> {
    let class = parse_priority_class(level)?;
    let handle = ProcessHandle::open(
        pid,
        PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_INFORMATION,
    )?;
    if !identity(&handle).is_some_and(|creation| token.parse::<u64>() == Ok(creation)) {
        return Err(
            "That process has exited or the PID has been reused. Refresh the snapshot.".into(),
        );
    }
    let (mut critical, mut size) = (0, 32768);
    let mut path = vec![0u16; size as usize];
    if unsafe { IsProcessCritical(handle.0, &mut critical) } == 0
        || critical != 0
        || unsafe { QueryFullProcessImageNameW(handle.0, 0, path.as_mut_ptr(), &mut size) } == 0
    {
        return Err("Windows protects this process or its identity could not be verified.".into());
    }
    let path = String::from_utf16_lossy(&path[..size as usize]);
    if protected(pid, path.rsplit('\\').next().unwrap_or(&path)) {
        return Err("This Windows, CoreWatch, or anti-cheat process is protected.".into());
    }
    if unsafe { SetPriorityClass(handle.0, class) } == 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(())
}

pub fn set_affinity(pid: u32, token: &str, preset: &str) -> Result<(), String> {
    let logical_cores = std::thread::available_parallelism().map_or(1, |c| c.get());
    let desired = affinity_preset_mask(preset, logical_cores)?;
    let handle = ProcessHandle::open(
        pid,
        PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_INFORMATION,
    )?;
    if !identity(&handle).is_some_and(|creation| token.parse::<u64>() == Ok(creation)) {
        return Err(
            "That process has exited or the PID has been reused. Refresh the snapshot.".into(),
        );
    }
    let (mut critical, mut size) = (0, 32768);
    let mut path = vec![0u16; size as usize];
    if unsafe { IsProcessCritical(handle.0, &mut critical) } == 0
        || critical != 0
        || unsafe { QueryFullProcessImageNameW(handle.0, 0, path.as_mut_ptr(), &mut size) } == 0
    {
        return Err("Windows protects this process or its identity could not be verified.".into());
    }
    let path = String::from_utf16_lossy(&path[..size as usize]);
    if protected(pid, path.rsplit('\\').next().unwrap_or(&path)) {
        return Err("This Windows, CoreWatch, or anti-cheat process is protected.".into());
    }
    let mut proc_mask = 0usize;
    let mut sys_mask = 0usize;
    if unsafe { GetProcessAffinityMask(handle.0, &mut proc_mask, &mut sys_mask) } == 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    let effective = desired & sys_mask;
    if effective == 0 {
        return Err("Selected affinity preset has no active cores in system mask.".into());
    }
    if unsafe { SetProcessAffinityMask(handle.0, effective) } == 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(())
}

const PROCESS_RULES_FILE: &str = "process-rules.json";

pub fn load_rules(dir: Option<&Path>) -> HashMap<String, ProcessRule> {
    let Some(path) = dir.map(|d| d.join(PROCESS_RULES_FILE)) else {
        return HashMap::new();
    };
    let Ok(raw) = std::fs::read_to_string(path) else {
        return HashMap::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_rule(
    dir: Option<&Path>,
    exe_name: &str,
    priority: Option<String>,
    affinity: Option<String>,
) -> Result<(), String> {
    let clean_name = exe_name.trim().to_ascii_lowercase();
    if clean_name.is_empty() {
        return Err("Process name is required for a persistent rule.".into());
    }
    if protected(9999, &clean_name) {
        return Err("Refusing to create a persistent rule for a protected OS, CoreWatch, or anti-cheat process.".into());
    }
    if let Some(ref p) = priority {
        parse_priority_class(p)?;
    }
    if let Some(ref a) = affinity {
        affinity_preset_mask(a, 8)?;
    }
    let path = dir
        .map(|d| d.join(PROCESS_RULES_FILE))
        .ok_or("Preferences directory unavailable for saving process rules.")?;
    let mut rules = load_rules(dir);
    if priority.is_none() && affinity.is_none() {
        rules.remove(&clean_name);
    } else {
        rules.insert(clean_name, ProcessRule { priority, affinity });
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let json = serde_json::to_string_pretty(&rules).map_err(|e| e.to_string())?;
    std::fs::write(path, json).map_err(|e| format!("Failed saving process rules: {e}"))?;
    Ok(())
}

pub fn process_folder(pid: u32) -> Result<(), String> {
    let handle = ProcessHandle::open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    let mut size = 32768;
    let mut buffer = vec![0; size as usize];
    if unsafe { QueryFullProcessImageNameW(handle.0, 0, buffer.as_mut_ptr(), &mut size) } == 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    let path = PathBuf::from(String::from_utf16_lossy(&buffer[..size as usize]));
    crate::dashboard_actions::reveal_in_explorer(&path)
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceAction {
    Start,
    Stop,
    Restart,
    Automatic,
    Manual,
    Disabled,
}

pub fn control_service(name: &str, action: ServiceAction) -> Result<(), String> {
    require_admin()?;
    if name.is_empty() || name.contains('\0') {
        return Err("A Windows service name is required.".into());
    }
    if is_protected_service(name)
        && matches!(
            action,
            ServiceAction::Stop
                | ServiceAction::Restart
                | ServiceAction::Disabled
                | ServiceAction::Manual
        )
    {
        return Err(format!(
            "Refusing to stop or disable protected Windows core/security service '{name}'."
        ));
    }
    let manager = Service::manager()?;
    use ServiceAction::*;
    let rights = match action {
        Start => SERVICE_START,
        Stop => SERVICE_STOP | SERVICE_QUERY_STATUS,
        Restart => SERVICE_STOP | SERVICE_START | SERVICE_QUERY_STATUS,
        _ => SERVICE_CHANGE_CONFIG,
    };
    let service = manager.open(name, rights)?;
    if let Some(mode) = match action {
        Automatic => Some(SERVICE_AUTO_START),
        Manual => Some(SERVICE_DEMAND_START),
        Disabled => Some(SERVICE_DISABLED),
        _ => None,
    } {
        return service.set_startup(mode);
    }
    if matches!(action, Stop | Restart) {
        service.stop()?;
        let limit = Instant::now() + Duration::from_secs(15);
        while service.status()? != SERVICE_STOPPED {
            if Instant::now() >= limit {
                return Err(
                    "The service is still stopping. Refresh its status before starting it again."
                        .into(),
                );
            }
            std::thread::sleep(Duration::from_millis(150));
        }
    }
    if matches!(action, Start | Restart) {
        service.start()?;
    }
    Ok(())
}

#[derive(Serialize, Clone)]
pub(crate) struct Socket {
    pub protocol: &'static str,
    pub address: String,
    pub port: u16,
    pub service: &'static str,
    pub remote: Option<String>,
    pub state: &'static str,
    pub pid: u32,
}

fn table<T: Copy>(load: impl Fn(*mut std::ffi::c_void, *mut u32) -> u32) -> Result<Vec<T>, u32> {
    let mut size = 0;
    let status = load(ptr::null_mut(), &mut size);
    if status != ERROR_INSUFFICIENT_BUFFER {
        return Err(status);
    }
    for _ in 0..4 {
        if size < 4 {
            return Err(windows_sys::Win32::Foundation::ERROR_INVALID_DATA);
        }
        let mut buffer = vec![0u32; (size as usize).div_ceil(4)];
        let status = load(buffer.as_mut_ptr().cast(), &mut size);
        if status == ERROR_INSUFFICIENT_BUFFER {
            continue;
        }
        if status != 0 {
            return Err(status);
        }
        let count = buffer[0] as usize;
        if count > (buffer.len() * 4 - 4) / mem::size_of::<T>() {
            return Err(13);
        }
        return Ok((0..count)
            .map(|index| unsafe {
                buffer
                    .as_ptr()
                    .add(1)
                    .cast::<T>()
                    .add(index)
                    .read_unaligned()
            })
            .collect());
    }
    Err(ERROR_INSUFFICIENT_BUFFER)
}

fn tcp_state(state: u32) -> &'static str {
    match state {
        1 => "Closed",
        2 => "Listen",
        3 => "SYN sent",
        4 => "SYN received",
        5 => "Established",
        6 => "FIN wait 1",
        7 => "FIN wait 2",
        8 => "Close wait",
        9 => "Closing",
        10 => "Last ACK",
        11 => "Time wait",
        12 => "Delete TCB",
        _ => "Unknown",
    }
}

fn v6(address: [u8; 16], scope: u32) -> String {
    let address = Ipv6Addr::from(address);
    if scope == 0 {
        address.to_string()
    } else {
        format!("{address}%{scope}")
    }
}

pub(crate) fn sockets() -> (Vec<Socket>, Vec<String>) {
    let mut rows = Vec::new();
    let mut errors = Vec::new();
    let port = |value| u16::from_be(value as u16);
    let tcp = |af, data, size| unsafe {
        GetExtendedTcpTable(data, size, 0, u32::from(af), TCP_TABLE_OWNER_PID_ALL, 0)
    };
    let udp = |af, data, size| unsafe {
        GetExtendedUdpTable(data, size, 0, u32::from(af), UDP_TABLE_OWNER_PID, 0)
    };
    macro_rules! append {
        ($ty:ty, $description:literal, $func:ident, $af:ident, $convert:expr) => {
            match table::<$ty>(|data, size| $func($af, data, size)) {
                Ok(entries) => rows.extend(entries.into_iter().map($convert)),
                Err(code) => errors.push(format!(
                    "{} sockets could not be read (Windows error {code}).",
                    $description
                )),
            }
        };
    }
    append!(MIB_TCPROW_OWNER_PID, "IPv4 TCP", tcp, AF_INET, |row| {
        let p = port(row.dwLocalPort);
        Socket {
            protocol: "TCP",
            address: Ipv4Addr::from(row.dwLocalAddr.to_ne_bytes()).to_string(),
            port: p,
            service: crate::network::port_service_hint(p),
            remote: (row.dwState != 2).then(|| {
                format!(
                    "{}:{}",
                    Ipv4Addr::from(row.dwRemoteAddr.to_ne_bytes()),
                    port(row.dwRemotePort)
                )
            }),
            state: tcp_state(row.dwState),
            pid: row.dwOwningPid,
        }
    });
    append!(MIB_TCP6ROW_OWNER_PID, "IPv6 TCP", tcp, AF_INET6, |row| {
        let p = port(row.dwLocalPort);
        Socket {
            protocol: "TCP",
            address: v6(row.ucLocalAddr, row.dwLocalScopeId),
            port: p,
            service: crate::network::port_service_hint(p),
            remote: (row.dwState != 2).then(|| {
                format!(
                    "[{}]:{}",
                    v6(row.ucRemoteAddr, row.dwRemoteScopeId),
                    port(row.dwRemotePort)
                )
            }),
            state: tcp_state(row.dwState),
            pid: row.dwOwningPid,
        }
    });
    append!(MIB_UDPROW_OWNER_PID, "IPv4 UDP", udp, AF_INET, |row| {
        let p = port(row.dwLocalPort);
        Socket {
            protocol: "UDP",
            address: Ipv4Addr::from(row.dwLocalAddr.to_ne_bytes()).to_string(),
            port: p,
            service: crate::network::port_service_hint(p),
            remote: None,
            state: "Bound",
            pid: row.dwOwningPid,
        }
    });
    append!(MIB_UDP6ROW_OWNER_PID, "IPv6 UDP", udp, AF_INET6, |row| {
        let p = port(row.dwLocalPort);
        Socket {
            protocol: "UDP",
            address: v6(row.ucLocalAddr, row.dwLocalScopeId),
            port: p,
            service: crate::network::port_service_hint(p),
            remote: None,
            state: "Bound",
            pid: row.dwOwningPid,
        }
    });
    (rows, errors)
}

#[cfg(test)]
mod tests {
    use super::{enum_services_native, sockets};
    use std::net::{TcpListener, UdpSocket};

    #[test]
    fn loopback_sockets_are_attributed_to_current_process() {
        let tcp = TcpListener::bind("127.0.0.1:0").unwrap();
        let udp = UdpSocket::bind("127.0.0.1:0").unwrap();
        let (rows, errors) = sockets();
        for (protocol, state, port) in [
            ("TCP", "Listen", tcp.local_addr().unwrap().port()),
            ("UDP", "Bound", udp.local_addr().unwrap().port()),
        ] {
            assert!(
                rows.iter().any(|row| row.protocol == protocol
                    && row.state == state
                    && row.port == port
                    && row.pid == std::process::id()
                    && row.address == "127.0.0.1"),
                "{protocol} {port} missing: {errors:?}"
            );
        }
        let svcs = enum_services_native().unwrap();
        assert!(
            !svcs.is_empty(),
            "native SCM should enumerate Windows services"
        );
    }

    #[test]
    fn blocks_critical_windows_services_and_uses_exact_exe_suffix() {
        assert!(super::is_protected_service("RpcSs"));
        assert!(super::is_protected_service("WinDefend"));
        assert!(super::is_protected_service("mpssvc"));
        assert!(!super::is_protected_service("Spooler"));

        assert!(super::protected(9999, "services.exe"));
        assert!(super::protected(9999, "svchost.exe"));
        assert!(!super::protected(9999, "myservice.exe"));
    }

    #[test]
    fn priority_labels_and_parsing_reject_realtime() {
        use super::{parse_priority_class, priority_class_label};
        use windows_sys::Win32::System::Threading::{
            ABOVE_NORMAL_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, HIGH_PRIORITY_CLASS,
            IDLE_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, REALTIME_PRIORITY_CLASS,
        };

        assert_eq!(priority_class_label(IDLE_PRIORITY_CLASS), "Idle");
        assert_eq!(
            priority_class_label(BELOW_NORMAL_PRIORITY_CLASS),
            "Below Normal"
        );
        assert_eq!(priority_class_label(NORMAL_PRIORITY_CLASS), "Normal");
        assert_eq!(
            priority_class_label(ABOVE_NORMAL_PRIORITY_CLASS),
            "Above Normal"
        );
        assert_eq!(priority_class_label(HIGH_PRIORITY_CLASS), "High");
        assert_eq!(priority_class_label(REALTIME_PRIORITY_CLASS), "Realtime");
        assert_eq!(priority_class_label(0), "—");

        assert_eq!(parse_priority_class("idle").unwrap(), IDLE_PRIORITY_CLASS);
        assert_eq!(
            parse_priority_class("below_normal").unwrap(),
            BELOW_NORMAL_PRIORITY_CLASS
        );
        assert_eq!(
            parse_priority_class("normal").unwrap(),
            NORMAL_PRIORITY_CLASS
        );
        assert_eq!(
            parse_priority_class("above_normal").unwrap(),
            ABOVE_NORMAL_PRIORITY_CLASS
        );
        assert_eq!(parse_priority_class("high").unwrap(), HIGH_PRIORITY_CLASS);
        assert!(parse_priority_class("realtime").is_err());
        assert!(parse_priority_class("bogus").is_err());
    }

    #[test]
    fn affinity_masks_and_persistent_rules_respect_protection() {
        use super::{affinity_preset_mask, format_affinity_mask, load_rules, save_rule};

        assert_eq!(format_affinity_mask(0b1111_1111), "0-7");
        assert_eq!(format_affinity_mask(0b0101_0101), "0,2,4,6");
        assert_eq!(format_affinity_mask(0), "—");

        assert_eq!(affinity_preset_mask("all", 8).unwrap(), 0b1111_1111);
        assert_eq!(affinity_preset_mask("first_half", 8).unwrap(), 0b0000_1111);
        assert_eq!(affinity_preset_mask("second_half", 8).unwrap(), 0b1111_0000);
        assert_eq!(affinity_preset_mask("even", 8).unwrap(), 0b0101_0101);
        assert!(affinity_preset_mask("invalid", 8).is_err());

        let tmp = tempfile::tempdir().unwrap();
        assert!(save_rule(Some(tmp.path()), "vgc.exe", Some("idle".into()), None).is_err());
        assert!(save_rule(Some(tmp.path()), "lsass.exe", Some("idle".into()), None).is_err());

        save_rule(
            Some(tmp.path()),
            "MyApp.exe",
            Some("below_normal".into()),
            Some("even".into()),
        )
        .unwrap();
        let rules = load_rules(Some(tmp.path()));
        let r = rules.get("myapp.exe").unwrap();
        assert_eq!(r.priority.as_deref(), Some("below_normal"));
        assert_eq!(r.affinity.as_deref(), Some("even"));

        save_rule(Some(tmp.path()), "MyApp.exe", None, None).unwrap();
        assert!(load_rules(Some(tmp.path())).is_empty());
    }
}
