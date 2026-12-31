use crate::{
    dashboard_actions,
    details::{number, rows, text},
    devices::ComApartment,
};
use serde::{Deserialize, Serialize};
use std::{os::windows::process::CommandExt, path::PathBuf, process::Command};
use wmi::WMIConnection;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatteryInfo {
    pub name: String,
    pub status: String,
    pub charge_percent: Option<u64>,
    pub estimated_minutes: Option<u64>,
    pub design_capacity_mwh: Option<u64>,
    pub full_charge_capacity_mwh: Option<u64>,
    pub health_percent: Option<f64>,
    pub wear_percent: Option<f64>,
    pub cycle_count: Option<u64>,
    pub voltage_mv: Option<u64>,
    pub charge_rate_mw: Option<u64>,
    pub discharge_rate_mw: Option<u64>,
    pub ac_online: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PeripheralBattery {
    pub name: String,
    pub category: String,
    pub battery_percent: u8,
    pub instance_id: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatterySnapshot {
    pub has_battery: bool,
    pub batteries: Vec<BatteryInfo>,
    pub peripherals: Vec<PeripheralBattery>,
    pub power_plan: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BatteryAction {
    BatteryReport,
    NativeBatteryReport,
    SetTimeouts {
        ac_display_min: u32,
        dc_display_min: u32,
        ac_sleep_min: u32,
        dc_sleep_min: u32,
    },
    SleepStudy,
    OpenPowerSettings,
    OpenBluetoothSettings,
}

fn status_label(code: Option<u64>) -> &'static str {
    match code {
        Some(1) => "Discharging",
        Some(2) => "AC Connected",
        Some(3) => "Fully Charged",
        Some(4) => "Low",
        Some(5) => "Critical",
        Some(6) => "Charging",
        Some(7) => "Charging & High",
        Some(8) => "Charging & Low",
        Some(9) => "Charging & Critical",
        _ => "Unknown",
    }
}

pub fn snapshot() -> BatterySnapshot {
    let _com = ComApartment::enter();
    let cimv2 = WMIConnection::new().ok();
    let root_wmi = WMIConnection::with_namespace_path(r"ROOT\WMI").ok();

    let static_data = rows(
        root_wmi.as_ref(),
        "SELECT DesignedCapacity FROM BatteryStaticData",
    );
    let full_data = rows(
        root_wmi.as_ref(),
        "SELECT FullChargedCapacity FROM BatteryFullChargedCapacity",
    );
    let cycle_data = rows(
        root_wmi.as_ref(),
        "SELECT CycleCount FROM BatteryCycleCount",
    );
    let live_data = rows(
        root_wmi.as_ref(),
        "SELECT PowerOnline, Voltage, ChargeRate, DischargeRate FROM BatteryStatus",
    );

    let win32_bats = rows(
        cimv2.as_ref(),
        "SELECT Name, BatteryStatus, EstimatedChargeRemaining, EstimatedRunTime, DesignVoltage FROM Win32_Battery",
    );

    let mut batteries = Vec::new();
    for (idx, row) in win32_bats.iter().enumerate() {
        let design = static_data
            .get(idx)
            .and_then(|r| number(r, "DesignedCapacity"))
            .filter(|&v| v > 0);
        let full = full_data
            .get(idx)
            .and_then(|r| number(r, "FullChargedCapacity"))
            .filter(|&v| v > 0);
        let (health_percent, wear_percent) = match (design, full) {
            (Some(d), Some(f)) => {
                let h = ((f as f64 / d as f64) * 100.0).clamp(0.0, 100.0);
                let h_r = (h * 10.0).round() / 10.0;
                (Some(h_r), Some(((100.0 - h_r) * 10.0).round() / 10.0))
            }
            _ => (None, None),
        };
        let cycle_count = cycle_data
            .get(idx)
            .and_then(|r| number(r, "CycleCount"))
            .filter(|&v| v > 0);
        let live = live_data.get(idx);
        let ac_online = live.and_then(|r| match r.get("PowerOnline") {
            Some(wmi::Variant::Bool(b)) => Some(*b),
            _ => None,
        });
        let voltage_mv = live
            .and_then(|r| number(r, "Voltage"))
            .or_else(|| number(row, "DesignVoltage"))
            .filter(|&v| v > 0);
        let charge_rate_mw = live
            .and_then(|r| number(r, "ChargeRate"))
            .filter(|&v| v > 0 && v < 500_000);
        let discharge_rate_mw = live
            .and_then(|r| number(r, "DischargeRate"))
            .filter(|&v| v > 0 && v < 500_000);
        let estimated_minutes = number(row, "EstimatedRunTime").filter(|&m| m > 0 && m < 10_000);

        batteries.push(BatteryInfo {
            name: text(row, "Name").unwrap_or("Internal Battery").to_owned(),
            status: status_label(number(row, "BatteryStatus")).to_owned(),
            charge_percent: number(row, "EstimatedChargeRemaining"),
            estimated_minutes,
            design_capacity_mwh: design,
            full_charge_capacity_mwh: full,
            health_percent,
            wear_percent,
            cycle_count,
            voltage_mv,
            charge_rate_mw,
            discharge_rate_mw,
            ac_online,
        });
    }

    BatterySnapshot {
        has_battery: !batteries.is_empty(),
        batteries,
        peripherals: Vec::new(),
        power_plan: crate::native::power_plan(),
    }
}

pub fn normalize_bt_name(raw: &str) -> String {
    let mut s = raw.trim().to_ascii_lowercase();
    for prefix in ["headset (", "headphones (", "speakers ("] {
        if let Some(rest) = s.strip_prefix(prefix) {
            s = rest.trim_end_matches(')').trim().to_owned();
        }
    }
    loop {
        let mut changed = false;
        for suffix in [
            " hands-free ag audio",
            " hands-free ag",
            " hands-free",
            " avrcp transport",
            " stereo",
            " audio",
            " le",
        ] {
            if let Some(stripped) = s.strip_suffix(suffix) {
                s = stripped.trim().to_owned();
                changed = true;
                break;
            }
        }
        if !changed {
            break;
        }
    }
    s
}

pub fn extract_bt_mac_from_instance(instance_id: &str) -> Option<String> {
    let upper = instance_id.to_ascii_uppercase();
    for part in upper.split(['\\', '&', '_']) {
        if part.len() == 12 && part.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Some(part.to_owned());
        }
    }
    None
}

type BtCache = std::sync::Mutex<Option<(std::time::Instant, Vec<PeripheralBattery>)>>;

fn bt_cache() -> &'static BtCache {
    use std::sync::OnceLock;
    static CACHE: OnceLock<BtCache> = OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(None))
}

pub fn bluetooth_peripherals_cached() -> Vec<PeripheralBattery> {
    bluetooth_peripherals_inner(false)
}

pub fn bluetooth_peripherals_fresh() -> Vec<PeripheralBattery> {
    let fresh = scan_bluetooth_peripherals();
    if let Ok(mut guard) = bt_cache().lock() {
        *guard = Some((std::time::Instant::now(), fresh.clone()));
    }
    fresh
}

fn bluetooth_peripherals_inner(sync_if_cold: bool) -> Vec<PeripheralBattery> {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    static REFRESHING: AtomicBool = AtomicBool::new(false);

    let lock = bt_cache();
    let (cached, is_cold, stale) = if let Ok(guard) = lock.lock() {
        match *guard {
            Some((ts, ref list)) => (list.clone(), false, ts.elapsed() >= Duration::from_secs(20)),
            None => (Vec::new(), true, true),
        }
    } else {
        (Vec::new(), false, false)
    };
    if is_cold && sync_if_cold {
        let fresh = scan_bluetooth_peripherals();
        if let Ok(mut guard) = lock.lock() {
            *guard = Some((Instant::now(), fresh.clone()));
        }
        return fresh;
    }
    if stale && !REFRESHING.swap(true, Ordering::AcqRel) {
        std::thread::spawn(move || {
            let fresh = scan_bluetooth_peripherals();
            if let Ok(mut guard) = bt_cache().lock() {
                *guard = Some((Instant::now(), fresh));
            }
            REFRESHING.store(false, Ordering::Release);
        });
    }
    cached
}

fn scan_bluetooth_peripherals() -> Vec<PeripheralBattery> {
    let Ok(sysdir) = crate::network::system_directory() else {
        return Vec::new();
    };
    let ps = sysdir.join(r"WindowsPowerShell\v1.0\powershell.exe");
    let script = r#"
$ErrorActionPreference = 'SilentlyContinue'
$devs = Get-PnpDevice -PresentOnly | Where-Object { $_.InstanceId -match '^(BTHENUM|BTHLE|HID\\\{00001124|HID\\BTHLE)' }
$out = @()
foreach ($d in $devs) {
    $prop = Get-PnpDeviceProperty -InstanceId $d.InstanceId -KeyName '{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2'
    if ($prop -and $null -ne $prop.Data) {
        $lvl = [int]$prop.Data
        if ($lvl -ge 0 -and $lvl -le 100) {
            $out += [pscustomobject]@{
                name = [string]$d.FriendlyName
                category = 'Bluetooth'
                batteryPercent = $lvl
                instanceId = [string]$d.InstanceId
            }
        }
    }
}
if ($out.Count -gt 0) { $out | ConvertTo-Json -Compress } else { '[]' }
"#;
    let Ok(output) = Command::new(ps)
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    else {
        return Vec::new();
    };
    let raw = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if raw.is_empty() || raw == "[]" {
        return Vec::new();
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct RawPerip {
        name: String,
        category: String,
        battery_percent: u8,
        instance_id: String,
    }
    let items: Vec<RawPerip> = if raw.starts_with('[') {
        serde_json::from_str(&raw).unwrap_or_default()
    } else {
        serde_json::from_str::<RawPerip>(&raw)
            .map(|x| vec![x])
            .unwrap_or_default()
    };
    items
        .into_iter()
        .map(|p| PeripheralBattery {
            name: p.name,
            category: p.category,
            battery_percent: p.battery_percent,
            instance_id: p.instance_id,
        })
        .collect()
}

pub fn execute(action: BatteryAction, exports_root: &str) -> Result<String, String> {
    match action {
        BatteryAction::BatteryReport | BatteryAction::SleepStudy => {
            let is_sleep = matches!(action, BatteryAction::SleepStudy);
            let dir = if !exports_root.trim().is_empty() {
                PathBuf::from(exports_root)
            } else {
                std::env::temp_dir()
            };
            let _ = std::fs::create_dir_all(&dir);
            let filename = if is_sleep {
                "corewatch-sleepstudy.html"
            } else {
                "corewatch-battery-report.html"
            };
            let out_path = dir.join(filename);
            let flag = if is_sleep {
                "/sleepstudy"
            } else {
                "/batteryreport"
            };
            let powercfg = crate::network::system_directory()?.join("powercfg.exe");
            let output = Command::new(powercfg)
                .args([flag, "/output", &out_path.to_string_lossy()])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map_err(|e| format!("Failed to run powercfg: {e}"))?;
            if !output.status.success() {
                let err = String::from_utf8_lossy(&output.stderr).trim().to_owned();
                let out = String::from_utf8_lossy(&output.stdout).trim().to_owned();
                return Err(format!(
                    "powercfg {flag} failed: {}",
                    if !err.is_empty() { err } else { out }
                ));
            }
            dashboard_actions::shell_open(&out_path.to_string_lossy(), None, false)?;
            Ok(format!("Generated and opened {}", out_path.display()))
        }
        BatteryAction::OpenPowerSettings => {
            dashboard_actions::shell_open("ms-settings:powersleep", None, false)?;
            Ok("Opened Windows Power & Battery Settings.".into())
        }
        BatteryAction::OpenBluetoothSettings => {
            dashboard_actions::shell_open("ms-settings:bluetooth", None, false)?;
            Ok("Opened Windows Bluetooth & Devices Settings.".into())
        }
        BatteryAction::NativeBatteryReport => {
            use std::os::windows::process::CommandExt;
            let xml_path = std::env::temp_dir().join("corewatch-battery-report.xml");
            let out = std::process::Command::new("powercfg")
                .args(["/batteryreport", "/xml", "/output"])
                .arg(&xml_path)
                .creation_flags(0x0800_0000)
                .output()
                .map_err(|e| format!("Failed to run powercfg: {e}"))?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                let msg = String::from_utf8_lossy(&out.stdout).trim().to_string();
                return Err(format!(
                    "powercfg /batteryreport failed: {}",
                    if !err.is_empty() { err } else { msg }
                ));
            }
            let xml = std::fs::read_to_string(&xml_path)
                .map_err(|e| format!("Failed to read {}: {e}", xml_path.display()))?;
            let _ = std::fs::remove_file(&xml_path);
            Ok(summarize_battery_report_xml(&xml))
        }
        BatteryAction::SetTimeouts {
            ac_display_min,
            dc_display_min,
            ac_sleep_min,
            dc_sleep_min,
        } => {
            use std::os::windows::process::CommandExt;
            let pairs = [
                ("monitor-timeout-ac", ac_display_min),
                ("monitor-timeout-dc", dc_display_min),
                ("standby-timeout-ac", ac_sleep_min),
                ("standby-timeout-dc", dc_sleep_min),
            ];
            for (setting, mins) in pairs {
                let mins_str = mins.to_string();
                let out = std::process::Command::new("powercfg")
                    .args(["/change", setting, &mins_str])
                    .creation_flags(0x0800_0000)
                    .output()
                    .map_err(|e| format!("Failed to run powercfg /change {setting}: {e}"))?;
                if !out.status.success() {
                    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                    return Err(format!(
                        "powercfg /change {setting} {mins_str} failed: {err}"
                    ));
                }
            }
            Ok(format!(
                "Applied Windows power timeouts — AC Display: {ac_display_min}m, AC Sleep: {ac_sleep_min}m, Battery Display: {dc_display_min}m, Battery Sleep: {dc_sleep_min}m."
            ))
        }
    }
}

fn extract_xml_tag<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = start + xml[start..].find(&close)?;
    Some(xml[start..end].trim())
}

fn summarize_battery_report_xml(xml: &str) -> String {
    let mut lines = vec!["CoreWatch Native Battery Health Report".to_string()];
    if let Some(sys) = extract_xml_tag(xml, "SystemProductName") {
        lines.push(format!("System: {sys}"));
    }
    if let Some(os) = extract_xml_tag(xml, "OSBuild") {
        lines.push(format!("OS Build: {os}"));
    }
    let mut idx = 0usize;
    let mut search_from = 0usize;
    while let Some(rel) = xml[search_from..].find("<Battery>") {
        let abs_start = search_from + rel;
        let Some(rel_end) = xml[abs_start..].find("</Battery>") else {
            break;
        };
        let block = &xml[abs_start..abs_start + rel_end];
        idx += 1;
        let name = extract_xml_tag(block, "Name").unwrap_or("Unknown Battery");
        let mfg = extract_xml_tag(block, "Manufacturer").unwrap_or("Unknown");
        let chem = extract_xml_tag(block, "Chemistry").unwrap_or("—");
        let design = extract_xml_tag(block, "DesignCapacity").and_then(|s| s.parse::<f64>().ok());
        let full = extract_xml_tag(block, "FullChargeCapacity").and_then(|s| s.parse::<f64>().ok());
        let cycles = extract_xml_tag(block, "CycleCount").unwrap_or("—");
        let health = match (design, full) {
            (Some(d), Some(f)) if d > 0.0 => {
                format!("{:.1}% ({:.0} / {:.0} mWh)", (f / d) * 100.0, f, d)
            }
            _ => "N/A".to_string(),
        };
        lines.push(format!(
            "Battery #{idx}: {name} ({mfg}, {chem}) | Health: {health} | Cycles: {cycles}"
        ));
        search_from = abs_start + rel_end + "</Battery>".len();
    }
    if idx == 0 {
        lines.push("No battery cells reported in XML (desktop or AC-only system).".to_string());
    }
    lines.join("\n")
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SleepSession {
    pub entered_ms: u64,
    pub exited_ms: u64,
    pub duration_min: u32,
    pub mode: String,
    pub wake_source: String,
    pub drain_percent: Option<i32>,
    pub drain_pct_per_hr: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PowerRequest {
    pub category: String,
    pub caller: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SleepAnalysis {
    pub sessions: Vec<SleepSession>,
    pub last_wake_summary: String,
    pub wake_armed_devices: Vec<String>,
    pub active_power_requests: Vec<PowerRequest>,
    pub sleep_count_7d: usize,
    pub avg_drain_pct_per_hr: Option<f64>,
    pub is_admin: bool,
    pub warnings: Vec<String>,
}

fn extract_wake_source(msg: &str) -> Option<String> {
    for line in msg.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed
            .strip_prefix("Wake Source:")
            .or_else(|| trimmed.strip_prefix("Wake Source :"))
        {
            let clean = rest.trim();
            if !clean.is_empty() {
                return Some(clean.to_owned());
            }
        }
    }
    None
}

fn extract_battery_pct(msg: &str) -> Option<i32> {
    for line in msg.lines() {
        let low = line.to_ascii_lowercase();
        if !(low.contains("battery") || low.contains("charge") || low.contains("remaining")) {
            continue;
        }
        for tok in line.split_whitespace() {
            let trimmed = tok.trim_end_matches([',', '.', ';', ')']);
            if let Some(num) = trimmed.strip_suffix('%')
                && let Ok(v) = num.trim_start_matches('(').parse::<i32>()
                && (0..=100).contains(&v)
            {
                return Some(v);
            }
        }
    }
    None
}

pub fn pair_sleep_sessions(records: &[crate::event_log::Record]) -> Vec<SleepSession> {
    let mut sorted: Vec<&crate::event_log::Record> = records.iter().collect();
    sorted.sort_by_key(|r| r.key.time_ms);

    let mut wake_events: Vec<(u64, String)> = Vec::new();
    for r in &sorted {
        if r.provider == "Microsoft-Windows-Power-Troubleshooter" && r.event_id == 1 {
            let src = r
                .message
                .as_deref()
                .and_then(extract_wake_source)
                .unwrap_or_else(|| "System wake event".into());
            wake_events.push((r.key.time_ms, src));
        }
    }

    let mut sessions = Vec::new();
    let mut open_s3: Option<(u64, Option<i32>)> = None;
    let mut open_cs: Option<(u64, Option<i32>)> = None;

    for r in &sorted {
        if r.provider != "Microsoft-Windows-Kernel-Power" {
            continue;
        }
        let msg = r.message.as_deref().unwrap_or("");
        let bat = extract_battery_pct(msg);
        match r.event_id {
            42 => {
                open_s3 = Some((r.key.time_ms, bat));
            }
            107 => {
                if let Some((entered_ms, enter_bat)) = open_s3.take()
                    && r.key.time_ms >= entered_ms
                {
                    let dur_ms = r.key.time_ms - entered_ms;
                    let duration_min = (dur_ms / 60_000) as u32;
                    let wake_source = wake_events
                        .iter()
                        .find(|(ts, _)| ts.abs_diff(r.key.time_ms) <= 300_000)
                        .map(|(_, s)| s.clone())
                        .unwrap_or_else(|| "Unknown".into());
                    let (drain_percent, drain_pct_per_hr) = match (enter_bat, bat) {
                        (Some(a), Some(b)) if dur_ms >= 60_000 => {
                            let d = (a - b).max(0);
                            let rate = (d as f64) / (dur_ms as f64 / 3_600_000.0);
                            (Some(d), Some((rate * 10.0).round() / 10.0))
                        }
                        _ => (None, None),
                    };
                    sessions.push(SleepSession {
                        entered_ms,
                        exited_ms: r.key.time_ms,
                        duration_min,
                        mode: "Sleep (S3)".into(),
                        wake_source,
                        drain_percent,
                        drain_pct_per_hr,
                    });
                }
            }
            506 => {
                open_cs = Some((r.key.time_ms, bat));
            }
            507 => {
                if let Some((entered_ms, enter_bat)) = open_cs.take()
                    && r.key.time_ms >= entered_ms
                {
                    let dur_ms = r.key.time_ms - entered_ms;
                    let duration_min = (dur_ms / 60_000) as u32;
                    let (drain_percent, drain_pct_per_hr) = match (enter_bat, bat) {
                        (Some(a), Some(b)) if dur_ms >= 60_000 => {
                            let d = (a - b).max(0);
                            let rate = (d as f64) / (dur_ms as f64 / 3_600_000.0);
                            (Some(d), Some((rate * 10.0).round() / 10.0))
                        }
                        _ => (None, None),
                    };
                    sessions.push(SleepSession {
                        entered_ms,
                        exited_ms: r.key.time_ms,
                        duration_min,
                        mode: "Modern Standby (S0ix)".into(),
                        wake_source: "Standby Exit".into(),
                        drain_percent,
                        drain_pct_per_hr,
                    });
                }
            }
            _ => {}
        }
    }

    sessions.sort_by_key(|s| std::cmp::Reverse(s.exited_ms));
    sessions.truncate(25);
    sessions
}

pub fn parse_last_wake(output: &str) -> String {
    let mut friendly = None;
    let mut wake_type = None;
    let mut instance = None;
    for raw in output.lines() {
        let line = raw.trim();
        if let Some(v) = line.strip_prefix("Friendly Name:") {
            let clean = v.trim();
            if !clean.is_empty() {
                friendly = Some(clean.to_owned());
            }
        } else if let Some(v) = line.strip_prefix("Type:") {
            let clean = v.trim();
            if !clean.is_empty() {
                wake_type = Some(clean.to_owned());
            }
        } else if let Some(v) = line.strip_prefix("Instance Path:") {
            let clean = v.trim();
            if !clean.is_empty() {
                instance = Some(clean.to_owned());
            }
        }
    }
    if let Some(f) = friendly {
        if let Some(t) = wake_type {
            format!("{f} ({t})")
        } else {
            f
        }
    } else if let Some(i) = instance {
        i
    } else if let Some(t) = wake_type {
        t
    } else if output.to_ascii_lowercase().contains("wake history count - 0") {
        "No recent wake history".into()
    } else {
        "Unavailable".into()
    }
}

pub fn parse_wake_armed(output: &str) -> Vec<String> {
    let mut devices = Vec::new();
    for raw in output.lines() {
        let line = raw.trim();
        if line.is_empty() || line.eq_ignore_ascii_case("NONE") {
            continue;
        }
        devices.push(line.to_owned());
    }
    devices
}

pub fn parse_power_requests(output: &str) -> Vec<PowerRequest> {
    let mut requests = Vec::new();
    let mut current_cat = String::new();
    let mut pending_caller: Option<String> = None;

    for raw in output.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if matches!(
            line,
            "DISPLAY:" | "SYSTEM:" | "AWAYMODE:" | "EXECUTION:" | "PERFBOOST:" | "ACTIVELOCKSCREEN:"
        ) {
            if let Some(caller) = pending_caller.take() {
                requests.push(PowerRequest {
                    category: current_cat.clone(),
                    caller,
                    reason: String::new(),
                });
            }
            current_cat = line.trim_end_matches(':').to_owned();
            continue;
        }
        if current_cat.is_empty() || line.eq_ignore_ascii_case("None.") {
            continue;
        }
        if line.starts_with('[') {
            if let Some(caller) = pending_caller.take() {
                requests.push(PowerRequest {
                    category: current_cat.clone(),
                    caller,
                    reason: String::new(),
                });
            }
            pending_caller = Some(line.to_owned());
        } else if let Some(caller) = pending_caller.take() {
            requests.push(PowerRequest {
                category: current_cat.clone(),
                caller,
                reason: line.to_owned(),
            });
        }
    }
    if let Some(caller) = pending_caller.take() {
        requests.push(PowerRequest {
            category: current_cat,
            caller,
            reason: String::new(),
        });
    }
    requests
}

fn run_powercfg(args: &[&str]) -> Result<String, String> {
    let powercfg = crate::network::system_directory()?.join("powercfg.exe");
    let out = Command::new(powercfg)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Failed to run powercfg: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        return Err(if !err.is_empty() { err } else { stdout });
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

pub fn analyze_sleep() -> SleepAnalysis {
    let is_admin = crate::native::elevated();
    let mut warnings = Vec::new();

    // 1. Native Windows Event Log sleep/standby session history (last 7 days)
    let filter = "*[System[((Provider[@Name='Microsoft-Windows-Kernel-Power'] and (EventID=42 or EventID=107 or EventID=506 or EventID=507)) or (Provider[@Name='Microsoft-Windows-Power-Troubleshooter'] and EventID=1)) and TimeCreated[timediff(@SystemTime) <= 604800000]]]";
    let mut records = Vec::new();
    match (
        crate::event_log::Query::open("System", filter),
        crate::event_log::Reader::open(),
    ) {
        (Ok(mut query), Ok(mut reader)) => {
            while records.len() < 200 {
                match query.next(&mut reader) {
                    Ok(Some(rec)) => records.push(rec),
                    Ok(None) => break,
                    Err(_) => break,
                }
            }
        }
        (Err(code), _) | (_, Err(code)) => {
            warnings.push(format!("Could not query System sleep events (error {code})."));
        }
    }
    let sessions = pair_sleep_sessions(&records);
    let sleep_count_7d = sessions.len();
    let drain_rates: Vec<f64> = sessions.iter().filter_map(|s| s.drain_pct_per_hr).collect();
    let avg_drain_pct_per_hr = if drain_rates.is_empty() {
        None
    } else {
        let avg = drain_rates.iter().sum::<f64>() / drain_rates.len() as f64;
        Some((avg * 10.0).round() / 10.0)
    };

    // 2. Last wake source
    let last_wake_summary = match run_powercfg(&["/lastwake"]) {
        Ok(out) => parse_last_wake(&out),
        Err(e) => {
            warnings.push(format!("powercfg /lastwake: {e}"));
            "Unavailable".into()
        }
    };

    // 3. Wake-armed hardware devices
    let wake_armed_devices = match run_powercfg(&["/devicequery", "wake_armed"]) {
        Ok(out) => parse_wake_armed(&out),
        Err(_) => Vec::new(),
    };

    // 4. Active sleep blockers (requires Administrator)
    let active_power_requests = if is_admin {
        match run_powercfg(&["/requests"]) {
            Ok(out) => parse_power_requests(&out),
            Err(e) => {
                warnings.push(format!("powercfg /requests: {e}"));
                Vec::new()
            }
        }
    } else {
        warnings.push("Restart CoreWatch as Administrator to inspect active sleep blockers (powercfg /requests).".into());
        Vec::new()
    };

    SleepAnalysis {
        sessions,
        last_wake_summary,
        wake_armed_devices,
        active_power_requests,
        sleep_count_7d,
        avg_drain_pct_per_hr,
        is_admin,
        warnings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_bt_names_and_extracts_macs() {
        assert_eq!(
            normalize_bt_name("JBL Vibe Beam 2 Hands-Free AG"),
            "jbl vibe beam 2"
        );
        assert_eq!(
            normalize_bt_name("Headphones (JBL Vibe Beam 2)"),
            "jbl vibe beam 2"
        );
        assert_eq!(
            extract_bt_mac_from_instance(
                r"BTHENUM\{0000111E-0000-1000-8000-00805F9B34FB}_VID&00010094_PID&0123\8&123456&0&AABBCCDDEEFF_C00000000"
            )
            .as_deref(),
            Some("AABBCCDDEEFF")
        );
    }

    #[test]
    fn parses_powercfg_lastwake_wake_armed_and_requests() {
        let lw = "\
Wake History Count - 1
Wake History [0]
  Wake Source Count - 1
  Wake Source [0]
    Type: Device
    Instance Path: PCI\\VEN_10EC
    Friendly Name: Realtek PCIe GbE Family Controller
";
        assert!(parse_last_wake(lw).contains("Realtek PCIe GbE Family Controller"));

        let armed = "HID Keyboard Device\nRealtek PCIe GbE Family Controller\n\n";
        assert_eq!(
            parse_wake_armed(armed),
            vec![
                "HID Keyboard Device".to_string(),
                "Realtek PCIe GbE Family Controller".to_string()
            ]
        );

        let reqs = "\
DISPLAY:
None.

SYSTEM:
[PROCESS] \\Device\\HarddiskVolume3\\app.exe
Active audio stream

AWAYMODE:
None.
";
        let parsed = parse_power_requests(reqs);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].category, "SYSTEM");
        assert!(parsed[0].caller.contains("app.exe"));
        assert_eq!(parsed[0].reason, "Active audio stream");
    }

    #[test]
    fn pairs_sleep_enter_exit_and_wake_source_events() {
        use crate::event_log::{Key, Record};
        let recs = vec![
            Record {
                key: Key { channel: "System".into(), record: 1, time_ms: 1_000_000, solved_at_ms: None },
                provider: "Microsoft-Windows-Kernel-Power".into(),
                event_id: 42,
                level: 4,
                message: Some("The system is entering sleep.".into()),
            },
            Record {
                key: Key { channel: "System".into(), record: 2, time_ms: 1_000_000 + 3_600_000, solved_at_ms: None },
                provider: "Microsoft-Windows-Kernel-Power".into(),
                event_id: 107,
                level: 4,
                message: Some("The system has resumed from sleep.".into()),
            },
            Record {
                key: Key { channel: "System".into(), record: 3, time_ms: 1_000_000 + 3_602_000, solved_at_ms: None },
                provider: "Microsoft-Windows-Power-Troubleshooter".into(),
                event_id: 1,
                level: 4,
                message: Some("The system has returned from a low power state.\nWake Source: Device -USB Root Hub".into()),
            },
        ];
        let sessions = pair_sleep_sessions(&recs);
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].mode, "Sleep (S3)");
        assert_eq!(sessions[0].duration_min, 60);
        assert_eq!(sessions[0].wake_source, "Device -USB Root Hub");
    }
}
