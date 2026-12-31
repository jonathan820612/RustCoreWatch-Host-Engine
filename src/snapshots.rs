use crate::{devices_tree, secrets, startup, system_controls, tasks};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    sync::{Condvar, Mutex, OnceLock},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use winreg::{
    RegKey,
    enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ},
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemSnapshot {
    pub id: String,
    pub label: String,
    pub created_ms: u64,
    pub apps: BTreeMap<String, String>,
    pub startup: BTreeMap<String, String>,
    pub services: BTreeMap<String, String>,
    pub hosts: Vec<String>,
    pub network: BTreeMap<String, String>,
    #[serde(default)]
    pub drivers: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotSummary {
    pub id: String,
    pub label: String,
    pub created_ms: u64,
    pub app_count: usize,
    pub startup_count: usize,
    pub service_count: usize,
    pub hosts_count: usize,
    pub driver_count: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffEntry {
    pub key: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryDiff {
    pub added: Vec<DiffEntry>,
    pub removed: Vec<DiffEntry>,
    pub changed: Vec<DiffEntry>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotDiff {
    pub before_label: String,
    pub after_label: String,
    pub apps: CategoryDiff,
    pub startup: CategoryDiff,
    pub services: CategoryDiff,
    pub hosts: CategoryDiff,
    pub network: CategoryDiff,
    pub drivers: CategoryDiff,
    pub total_changes: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AutoSnapshotConfig {
    pub enabled: bool,
    pub interval_hours: u32,
    pub max_keep: usize,
    pub last_auto_ms: Option<u64>,
}

impl Default for AutoSnapshotConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            interval_hours: 24,
            max_keep: 10,
            last_auto_ms: None,
        }
    }
}

fn auto_config_path(base: Option<&Path>) -> PathBuf {
    snapshots_dir(base).join("auto-snapshot.json")
}

pub fn load_auto_config(base: Option<&Path>) -> AutoSnapshotConfig {
    let path = auto_config_path(base);
    fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<AutoSnapshotConfig>(&raw).ok())
        .map(|mut c| {
            c.interval_hours = c.interval_hours.clamp(1, 720);
            c.max_keep = c.max_keep.clamp(1, 50);
            c
        })
        .unwrap_or_default()
}

static AUTO_SNAP_WAKE: OnceLock<(Mutex<u64>, Condvar)> = OnceLock::new();

fn auto_snap_wake() -> &'static (Mutex<u64>, Condvar) {
    AUTO_SNAP_WAKE.get_or_init(|| (Mutex::new(0), Condvar::new()))
}

pub fn notify_auto_snapshot_config_changed() {
    let (lock, cvar) = auto_snap_wake();
    let mut seq = lock.lock().unwrap_or_else(|e| e.into_inner());
    *seq = seq.wrapping_add(1);
    cvar.notify_all();
}

/// Returns `None` when auto-snapshots are disabled (strict zero-idle park),
/// or `Some(wait_secs)` indicating how long to sleep until the next due snapshot.
pub fn next_auto_snapshot_wait_secs(cfg: &AutoSnapshotConfig, now_ms: u64) -> Option<u64> {
    if !cfg.enabled {
        return None;
    }
    let interval_ms = u64::from(cfg.interval_hours.clamp(1, 720)) * 3_600_000;
    let remaining_ms = match cfg.last_auto_ms {
        Some(last) => interval_ms.saturating_sub(now_ms.saturating_sub(last)),
        None => 60_000,
    };
    Some((remaining_ms / 1000).clamp(1, 3600))
}

/// Parks indefinitely (0 wakeups/sec) when auto-snapshots are disabled; otherwise
/// waits until the next scheduled snapshot or until config changes.
pub fn wait_for_auto_snapshot_turn(base: Option<&Path>) {
    let (lock, cvar) = auto_snap_wake();
    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let start_gen = *guard;
    let cfg = load_auto_config(base);
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    match next_auto_snapshot_wait_secs(&cfg, now_ms) {
        None => {
            while *guard == start_gen {
                guard = cvar.wait(guard).unwrap_or_else(|e| e.into_inner());
            }
        }
        Some(secs) => {
            let _ = cvar.wait_timeout(guard, Duration::from_secs(secs));
        }
    }
}

pub fn save_auto_config(
    base: Option<&Path>,
    mut cfg: AutoSnapshotConfig,
) -> Result<AutoSnapshotConfig, String> {
    cfg.interval_hours = cfg.interval_hours.clamp(1, 720);
    cfg.max_keep = cfg.max_keep.clamp(1, 50);
    if cfg.last_auto_ms.is_none() {
        cfg.last_auto_ms = load_auto_config(base).last_auto_ms;
    }
    let dir = snapshots_dir(base);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    secrets::write_json_atomic(&auto_config_path(base), &cfg);
    notify_auto_snapshot_config_changed();
    Ok(cfg)
}

pub fn maybe_run_auto_snapshot(
    base: Option<&Path>,
) -> Result<Option<(SnapshotSummary, AutoSnapshotConfig)>, String> {
    let mut cfg = load_auto_config(base);
    if !cfg.enabled {
        return Ok(None);
    }
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let interval_ms = u64::from(cfg.interval_hours) * 3_600_000;
    if let Some(last) = cfg.last_auto_ms
        && now_ms.saturating_sub(last) < interval_ms
    {
        return Ok(None);
    }
    let label = format!("Auto-Snapshot {}", format_date_ms(now_ms));
    let (summary, _) = save_snapshot(base, label, false)?;
    cfg.last_auto_ms = Some(now_ms);
    let dir = snapshots_dir(base);
    let _ = fs::create_dir_all(&dir);
    secrets::write_json_atomic(&auto_config_path(base), &cfg);

    let mut autos: Vec<SnapshotSummary> = list_snapshots(base)
        .into_iter()
        .filter(|s| s.label.starts_with("Auto-Snapshot "))
        .collect();
    autos.sort_by_key(|s| s.created_ms);
    while autos.len() > cfg.max_keep {
        let oldest = autos.remove(0);
        let _ = delete_snapshot(base, &oldest.id);
    }
    Ok(Some((summary, cfg)))
}

fn snapshots_dir(base: Option<&Path>) -> PathBuf {
    let root = base
        .map(Path::to_path_buf)
        .unwrap_or_else(|| std::env::temp_dir().join("CoreWatch-Rust"));
    root.join("snapshots")
}

fn collect_installed_apps_map() -> BTreeMap<String, String> {
    let mut apps = BTreeMap::new();
    let targets = [
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            HKEY_CURRENT_USER,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
    ];
    for (hive, path) in targets {
        let Ok(root) = RegKey::predef(hive).open_subkey_with_flags(path, KEY_READ) else {
            continue;
        };
        for sub in root.enum_keys().flatten() {
            let Ok(item) = root.open_subkey_with_flags(&sub, KEY_READ) else {
                continue;
            };
            let Ok(name) = item.get_value::<String, _>("DisplayName") else {
                continue;
            };
            let name = name.trim();
            if name.is_empty() {
                continue;
            }
            let version = item
                .get_value::<String, _>("DisplayVersion")
                .unwrap_or_else(|_| "unknown".into());
            apps.insert(name.to_owned(), version);
        }
    }
    apps
}

fn collect_services_map() -> BTreeMap<String, String> {
    // Capture both live running state AND startup mode via fast native SCM!
    if let Ok(rows) = tasks::enum_services_native() {
        return rows
            .into_iter()
            .map(|s| (s.name, format!("{} | {}", s.state, s.start_mode)))
            .collect();
    }
    BTreeMap::new()
}

fn collect_drivers_map() -> BTreeMap<String, String> {
    devices_tree::scan()
        .devices
        .into_iter()
        .map(|d| (d.name, format!("{} ({})", d.driver_version, d.driver_date)))
        .collect()
}

fn collect_hosts() -> Vec<String> {
    let Ok(sysdir) = crate::network::system_directory() else {
        return Vec::new();
    };
    let path = sysdir.join(r"drivers\etc\hosts");
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(str::to_owned)
        .collect()
}

fn collect_network_map() -> BTreeMap<String, String> {
    let mut net = BTreeMap::new();
    let mut cfgs = crate::native::all_network_configs();
    for nic in crate::native::adapters().unwrap_or_default() {
        let cfg = cfgs.remove(&nic.index);
        let summary = match cfg {
            Some(c) => format!(
                "{} | {} | DNS: {}",
                if nic.online { "Up" } else { "Down" },
                c.ipv4
                    .map(|ip| ip.to_string())
                    .unwrap_or_else(|| "No IPv4".into()),
                if c.dns.is_empty() {
                    "Auto".into()
                } else {
                    c.dns
                        .iter()
                        .map(|ip| ip.to_string())
                        .collect::<Vec<_>>()
                        .join(", ")
                }
            ),
            None => if nic.online { "Up" } else { "Down" }.into(),
        };
        net.insert(nic.name, summary);
    }
    net
}

pub fn capture_live(label: String) -> SystemSnapshot {
    let created_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let (apps, startup_map, services, hosts, network, drivers) = std::thread::scope(|s| {
        let h_apps = s.spawn(collect_installed_apps_map);
        let h_start = s.spawn(|| {
            startup::list()
                .entries
                .into_iter()
                .map(|e| {
                    (
                        format!("{} ({})", e.name, e.scope),
                        format!(
                            "{} | {}",
                            if e.enabled { "Enabled" } else { "Disabled" },
                            e.command
                        ),
                    )
                })
                .collect::<BTreeMap<_, _>>()
        });
        let h_svc = s.spawn(collect_services_map);
        let h_hosts = s.spawn(collect_hosts);
        let h_net = s.spawn(collect_network_map);
        let h_drv = s.spawn(collect_drivers_map);
        (
            h_apps.join().unwrap_or_default(),
            h_start.join().unwrap_or_default(),
            h_svc.join().unwrap_or_default(),
            h_hosts.join().unwrap_or_default(),
            h_net.join().unwrap_or_default(),
            h_drv.join().unwrap_or_default(),
        )
    });
    SystemSnapshot {
        id: format!("snap-{created_ms}"),
        label: if label.trim().is_empty() {
            format!("Snapshot {created_ms}")
        } else {
            label.trim().to_owned()
        },
        created_ms,
        apps,
        startup: startup_map,
        services,
        hosts,
        network,
        drivers,
    }
}

pub fn save_snapshot(
    base: Option<&Path>,
    label: String,
    create_restore_point: bool,
) -> Result<(SnapshotSummary, String), String> {
    let mut note = String::new();
    if create_restore_point {
        system_controls::require_admin()?;
        let ps = crate::network::system_directory()?.join(r"WindowsPowerShell\v1.0\powershell.exe");
        let clean = label
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_'))
            .take(48)
            .collect::<String>();
        let desc = if clean.trim().is_empty() {
            "CoreWatch Snapshot".into()
        } else {
            format!("CoreWatch: {clean}")
        };
        let out = Command::new(ps)
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                &format!("Checkpoint-Computer -Description '{desc}' -RestorePointType MODIFY_SETTINGS -ErrorAction Stop"),
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Restore point failed: {e}"))?;
        if out.status.success() {
            note = " + Windows Restore Point created".into();
        } else {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
            note = format!(" (Restore Point skipped: {err})");
        }
    }
    let snap = capture_live(label);
    let dir = snapshots_dir(base);
    let file = dir.join(format!("{}.json", snap.id));
    secrets::write_json_atomic(&file, &snap);
    let summary = summarize(&snap);
    Ok((
        summary,
        format!("Captured snapshot '{}'{note}.", snap.label),
    ))
}

fn summarize(s: &SystemSnapshot) -> SnapshotSummary {
    SnapshotSummary {
        id: s.id.clone(),
        label: s.label.clone(),
        created_ms: s.created_ms,
        app_count: s.apps.len(),
        startup_count: s.startup.len(),
        service_count: s.services.len(),
        hosts_count: s.hosts.len(),
        driver_count: s.drivers.len(),
    }
}

pub fn list_snapshots(base: Option<&Path>) -> Vec<SnapshotSummary> {
    let dir = snapshots_dir(base);
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        if let Ok(raw) = fs::read_to_string(&path)
            && let Ok(snap) = serde_json::from_str::<SystemSnapshot>(&raw)
        {
            out.push(summarize(&snap));
        }
    }
    out.sort_by_key(|a| std::cmp::Reverse(a.created_ms));
    out
}

pub fn load_snapshot(base: Option<&Path>, id: &str) -> Result<SystemSnapshot, String> {
    if !id
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        return Err("Invalid snapshot identifier.".into());
    }
    let file = snapshots_dir(base).join(format!("{id}.json"));
    let raw = fs::read_to_string(&file).map_err(|_| "Snapshot not found.".to_owned())?;
    serde_json::from_str(&raw).map_err(|e| e.to_string())
}

pub fn delete_snapshot(base: Option<&Path>, id: &str) -> Result<(), String> {
    if !id
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        return Err("Invalid snapshot identifier.".into());
    }
    let file = snapshots_dir(base).join(format!("{id}.json"));
    fs::remove_file(&file).map_err(|e| e.to_string())
}

fn diff_maps(before: &BTreeMap<String, String>, after: &BTreeMap<String, String>) -> CategoryDiff {
    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut changed = Vec::new();
    for (k, v_after) in after {
        match before.get(k) {
            None => added.push(DiffEntry {
                key: k.clone(),
                before: None,
                after: Some(v_after.clone()),
            }),
            Some(v_before) if v_before != v_after => changed.push(DiffEntry {
                key: k.clone(),
                before: Some(v_before.clone()),
                after: Some(v_after.clone()),
            }),
            _ => {}
        }
    }
    for (k, v_before) in before {
        if !after.contains_key(k) {
            removed.push(DiffEntry {
                key: k.clone(),
                before: Some(v_before.clone()),
                after: None,
            });
        }
    }
    CategoryDiff {
        added,
        removed,
        changed,
    }
}

fn diff_sets(before: &[String], after: &[String]) -> CategoryDiff {
    let b: BTreeSet<&String> = before.iter().collect();
    let a: BTreeSet<&String> = after.iter().collect();
    let added = a
        .difference(&b)
        .map(|s| DiffEntry {
            key: (*s).clone(),
            before: None,
            after: Some("Present".into()),
        })
        .collect();
    let removed = b
        .difference(&a)
        .map(|s| DiffEntry {
            key: (*s).clone(),
            before: Some("Present".into()),
            after: None,
        })
        .collect();
    CategoryDiff {
        added,
        removed,
        changed: Vec::new(),
    }
}

pub fn diff(before: &SystemSnapshot, after: &SystemSnapshot) -> SnapshotDiff {
    let apps = diff_maps(&before.apps, &after.apps);
    let startup = diff_maps(&before.startup, &after.startup);
    let services = diff_maps(&before.services, &after.services);
    let hosts = diff_sets(&before.hosts, &after.hosts);
    let network = diff_maps(&before.network, &after.network);
    let drivers = diff_maps(&before.drivers, &after.drivers);
    let count = |c: &CategoryDiff| c.added.len() + c.removed.len() + c.changed.len();
    let total_changes = count(&apps)
        + count(&startup)
        + count(&services)
        + count(&hosts)
        + count(&network)
        + count(&drivers);
    SnapshotDiff {
        before_label: before.label.clone(),
        after_label: after.label.clone(),
        apps,
        startup,
        services,
        hosts,
        network,
        drivers,
        total_changes,
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineEvent {
    pub id: String,
    pub timestamp_ms: u64,
    pub date_label: String,
    pub category: &'static str, // "update" | "driver" | "app" | "snapshot" | "crash" | "capture"
    pub severity: &'static str, // "info" | "warn" | "crit"
    pub title: String,
    pub detail: String,
    pub correlated_with: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeTimeline {
    pub generated_at_ms: u64,
    pub days: u32,
    pub events: Vec<TimelineEvent>,
    pub correlation_summary: String,
}

fn days_from_civil(y: i64, m: u32, d: u32) -> Option<i64> {
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let y = y - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400) as u64;
    let m_u = u64::from(m);
    let d_u = u64::from(d);
    let doy = (153 * (if m_u > 2 { m_u - 3 } else { m_u + 9 }) + 2) / 5 + d_u - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe as i64 - 719_468)
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (y + i64::from(m <= 2), m as u32, d as u32)
}

pub fn format_date_ms(ms: u64) -> String {
    let secs = (ms / 1000) as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    let hh = rem / 3600;
    let mm = (rem % 3600) / 60;
    format!("{y:04}-{m:02}-{d:02} {hh:02}:{mm:02} UTC")
}

/// Parses common Windows registry / WMI / INF date formats:
/// - `YYYYMMDD` (Uninstall `InstallDate`)
/// - `YYYY-MM-DD` (ISO)
/// - `MM/DD/YYYY` (`Win32_QuickFixEngineering.InstalledOn` & INF `DriverDate`)
pub fn parse_windows_date_ms(raw: &str) -> Option<u64> {
    let s = raw.split_whitespace().next().unwrap_or("").trim();
    if s.is_empty() {
        return None;
    }
    let (y, m, d) = if s.len() == 8 && s.bytes().all(|b| b.is_ascii_digit()) {
        (
            s[0..4].parse::<i64>().ok()?,
            s[4..6].parse::<u32>().ok()?,
            s[6..8].parse::<u32>().ok()?,
        )
    } else if s.contains('-') {
        let parts: Vec<&str> = s.split('-').collect();
        if parts.len() != 3 {
            return None;
        }
        (
            parts[0].parse::<i64>().ok()?,
            parts[1].parse::<u32>().ok()?,
            parts[2].parse::<u32>().ok()?,
        )
    } else if s.contains('/') {
        let parts: Vec<&str> = s.split('/').collect();
        if parts.len() != 3 {
            return None;
        }
        let a = parts[0].parse::<u32>().ok()?;
        let b = parts[1].parse::<u32>().ok()?;
        let c = parts[2].parse::<i64>().ok()?;
        if c >= 1970 {
            (c, a, b)
        } else {
            return None;
        }
    } else {
        return None;
    };
    let days = days_from_civil(y, m, d)?;
    if days < 0 {
        return None;
    }
    Some((days as u64) * 86_400_000 + 43_200_000)
}

pub fn correlate_timeline_events(events: &mut [TimelineEvent]) -> String {
    events.sort_by_key(|e| std::cmp::Reverse(e.timestamp_ms));
    let changes: Vec<(u64, String, &'static str)> = events
        .iter()
        .filter(|e| matches!(e.category, "driver" | "update" | "app" | "snapshot"))
        .map(|e| (e.timestamp_ms, e.title.clone(), e.category))
        .collect();

    let mut correlated_hits = 0usize;
    let window_ms = 72 * 3_600_000u64;
    for ev in events.iter_mut() {
        if !matches!(ev.category, "crash" | "capture") {
            continue;
        }
        if let Some((chg_ts, chg_title, _cat)) = changes
            .iter()
            .filter(|(ts, _, _)| *ts <= ev.timestamp_ms && ev.timestamp_ms - *ts <= window_ms)
            .max_by_key(|(ts, _, _)| *ts)
        {
            let hrs = (ev.timestamp_ms - *chg_ts) / 3_600_000;
            ev.correlated_with = Some(if hrs == 0 {
                format!("Occurred shortly after: {chg_title}")
            } else {
                format!("Occurred ~{hrs}h after: {chg_title}")
            });
            correlated_hits += 1;
        }
    }

    let change_count = changes.len();
    let issue_count = events
        .iter()
        .filter(|e| matches!(e.category, "crash" | "capture"))
        .count();
    if events.is_empty() {
        "No recent updates, driver changes, app installs, crashes, or captures found in this window."
            .into()
    } else if correlated_hits > 0 {
        format!(
            "{} total events ({change_count} changes, {issue_count} crashes/captures) — {correlated_hits} issue(s) occurred within 72h after a system change (supporting timing evidence).",
            events.len()
        )
    } else {
        format!(
            "{} total events ({change_count} system changes, {issue_count} crashes/captures) — no crashes/captures matched within 72h after a recorded change.",
            events.len()
        )
    }
}

fn collect_recent_kb_updates(since_ms: u64) -> Vec<TimelineEvent> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct QuickFixRow {
        #[serde(rename = "HotFixID")]
        hot_fix_id: Option<String>,
        description: Option<String>,
        installed_on: Option<String>,
    }
    let Ok(conn) = wmi::WMIConnection::new() else {
        return Vec::new();
    };
    let Ok(rows) = conn.raw_query::<QuickFixRow>(
        "SELECT HotFixID, Description, InstalledOn FROM Win32_QuickFixEngineering",
    ) else {
        return Vec::new();
    };
    rows.into_iter()
        .filter_map(|r| {
            let kb = r.hot_fix_id?.trim().to_owned();
            if kb.is_empty() {
                return None;
            }
            let raw_date = r.installed_on.unwrap_or_default();
            let ts = parse_windows_date_ms(&raw_date)?;
            if ts < since_ms {
                return None;
            }
            let desc = r.description.unwrap_or_else(|| "Windows Update".into());
            Some(TimelineEvent {
                id: format!("kb-{kb}-{ts}"),
                timestamp_ms: ts,
                date_label: format_date_ms(ts),
                category: "update",
                severity: "info",
                title: format!("Windows Update {kb}"),
                detail: format!("{desc} (InstalledOn: {raw_date})"),
                correlated_with: None,
            })
        })
        .collect()
}

fn collect_recent_app_installs(since_ms: u64) -> Vec<TimelineEvent> {
    let targets = [
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            HKEY_CURRENT_USER,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
    ];
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for (hive, path) in targets {
        let Ok(root) = RegKey::predef(hive).open_subkey_with_flags(path, KEY_READ) else {
            continue;
        };
        for sub in root.enum_keys().flatten() {
            let Ok(item) = root.open_subkey_with_flags(&sub, KEY_READ) else {
                continue;
            };
            let Ok(name) = item.get_value::<String, _>("DisplayName") else {
                continue;
            };
            let name = name.trim();
            if name.is_empty() {
                continue;
            }
            let Ok(install_date) = item.get_value::<String, _>("InstallDate") else {
                continue;
            };
            let Some(ts) = parse_windows_date_ms(&install_date) else {
                continue;
            };
            if ts < since_ms || !seen.insert((name.to_ascii_lowercase(), install_date.clone())) {
                continue;
            }
            let ver = item
                .get_value::<String, _>("DisplayVersion")
                .unwrap_or_else(|_| "unknown".into());
            out.push(TimelineEvent {
                id: format!("app-{}-{ts}", out.len()),
                timestamp_ms: ts,
                date_label: format_date_ms(ts),
                category: "app",
                severity: "info",
                title: format!("App Installed/Updated: {name}"),
                detail: format!("Version {ver} (InstallDate: {install_date})"),
                correlated_with: None,
            });
        }
    }
    out.sort_by_key(|e| std::cmp::Reverse(e.timestamp_ms));
    out.truncate(40);
    out
}

pub fn build_timeline(
    base: Option<&Path>,
    days: u32,
    capture_events: Vec<TimelineEvent>,
) -> ChangeTimeline {
    let days = days.clamp(1, 90);
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let since_ms = now_ms.saturating_sub(u64::from(days) * 86_400_000);

    let mut events = Vec::new();

    // 1. Windows Update KBs
    events.extend(collect_recent_kb_updates(since_ms));

    // 2. Signed driver updates/installs
    let mut seen_drivers = BTreeSet::new();
    let mut driver_events = Vec::new();
    for d in devices_tree::scan().devices {
        if let Some(ts) = parse_windows_date_ms(&d.driver_date)
            && ts >= since_ms
            && seen_drivers.insert((d.name.clone(), d.driver_version.clone()))
        {
            driver_events.push(TimelineEvent {
                id: format!("drv-{}-{ts}", driver_events.len()),
                timestamp_ms: ts,
                date_label: format_date_ms(ts),
                category: "driver",
                severity: "info",
                title: format!("Driver Package: {}", d.name),
                detail: format!(
                    "v{} ({}) · {}",
                    d.driver_version, d.driver_date, d.manufacturer
                ),
                correlated_with: None,
            });
        }
    }
    driver_events.sort_by_key(|e| std::cmp::Reverse(e.timestamp_ms));
    driver_events.truncate(30);
    events.extend(driver_events);

    // 3. App installs/updates from Registry InstallDate
    events.extend(collect_recent_app_installs(since_ms));

    // 4. Saved snapshot diffs
    let summaries = list_snapshots(base);
    let mut loaded_snaps = Vec::new();
    for s in summaries.into_iter().take(12) {
        if let Ok(full) = load_snapshot(base, &s.id) {
            loaded_snaps.push(full);
        }
    }
    for pair in loaded_snaps.windows(2) {
        let after = &pair[0];
        let before = &pair[1];
        if after.created_ms < since_ms {
            continue;
        }
        let d = diff(before, after);
        if d.total_changes > 0 {
            let parts = [
                (
                    "Apps",
                    d.apps.added.len() + d.apps.removed.len() + d.apps.changed.len(),
                ),
                (
                    "Drivers",
                    d.drivers.added.len() + d.drivers.removed.len() + d.drivers.changed.len(),
                ),
                (
                    "Startup",
                    d.startup.added.len() + d.startup.removed.len() + d.startup.changed.len(),
                ),
                (
                    "Services",
                    d.services.added.len() + d.services.removed.len() + d.services.changed.len(),
                ),
            ]
            .into_iter()
            .filter(|(_, n)| *n > 0)
            .map(|(k, n)| format!("{k}: {n}"))
            .collect::<Vec<_>>()
            .join(", ");
            events.push(TimelineEvent {
                id: format!("snapdiff-{}-{}", before.id, after.id),
                timestamp_ms: after.created_ms,
                date_label: format_date_ms(after.created_ms),
                category: "snapshot",
                severity: "info",
                title: format!("Snapshot Diff: '{}' → '{}'", before.label, after.label),
                detail: format!("{} total change(s) ({parts})", d.total_changes),
                correlated_with: None,
            });
        }
    }

    // 5. Recent UltimaDiagX critical/error events
    if let Ok(rep) = crate::diagnostics::scan(crate::diagnostics::Options {
        hours: (days.min(30)) * 24,
        warnings: false,
    }) {
        let mut crash_events = Vec::new();
        for ev in rep.events {
            let ts = ev.record.key.time_ms;
            if ts < since_ms || ev.record.level > 2 {
                continue;
            }
            let sev = if ev.record.level <= 1 || ev.record.crash_tag().is_some() {
                "crit"
            } else {
                "warn"
            };
            crash_events.push(TimelineEvent {
                id: format!("diagx-{}-{ts}", ev.record.key.record),
                timestamp_ms: ts,
                date_label: format_date_ms(ts),
                category: "crash",
                severity: sev,
                title: format!("{} (Event {})", ev.record.provider, ev.record.event_id),
                detail: ev.summary.to_owned(),
                correlated_with: None,
            });
        }
        crash_events.sort_by_key(|e| std::cmp::Reverse(e.timestamp_ms));
        crash_events.truncate(25);
        events.extend(crash_events);
    }

    // 6. Gaming Capture & Compare events
    for mut ce in capture_events {
        if ce.timestamp_ms >= since_ms {
            if ce.date_label.is_empty() {
                ce.date_label = format_date_ms(ce.timestamp_ms);
            }
            events.push(ce);
        }
    }

    let correlation_summary = correlate_timeline_events(&mut events);
    events.truncate(150);

    ChangeTimeline {
        generated_at_ms: now_ms,
        days,
        events,
        correlation_summary,
    }
}

pub fn format_timeline_markdown(tl: &ChangeTimeline) -> String {
    let mut out = format!(
        "# RustCoreWatch System Change Timeline (Last {} Days)\n{}\n\n",
        tl.days, tl.correlation_summary
    );
    for ev in &tl.events {
        out.push_str(&format!(
            "- **{}** `[{}]` **{}** — {}",
            ev.date_label,
            ev.category.to_uppercase(),
            ev.title,
            ev.detail
        ));
        if let Some(corr) = &ev.correlated_with {
            out.push_str(&format!(" *(Correlation: {corr})*"));
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diffs_added_removed_and_changed_entries() {
        let mut a_apps = BTreeMap::new();
        a_apps.insert("AppA".into(), "1.0".into());
        a_apps.insert("AppB".into(), "2.0".into());
        let mut b_apps = BTreeMap::new();
        b_apps.insert("AppB".into(), "2.1".into());
        b_apps.insert("AppC".into(), "1.0".into());
        let s1 = SystemSnapshot {
            id: "1".into(),
            label: "Before".into(),
            created_ms: 1,
            apps: a_apps,
            startup: BTreeMap::new(),
            services: BTreeMap::new(),
            hosts: vec!["127.0.0.1 local".into()],
            network: BTreeMap::new(),
            drivers: BTreeMap::from([("GPU".into(), "555.0".into())]),
        };
        let s2 = SystemSnapshot {
            id: "2".into(),
            label: "After".into(),
            created_ms: 2,
            apps: b_apps,
            startup: BTreeMap::new(),
            services: BTreeMap::new(),
            hosts: vec!["127.0.0.1 local".into(), "10.0.0.2 nas".into()],
            network: BTreeMap::new(),
            drivers: BTreeMap::from([("GPU".into(), "560.0".into())]),
        };
        let d = diff(&s1, &s2);
        assert_eq!(d.apps.added.len(), 1);
        assert_eq!(d.apps.removed.len(), 1);
        assert_eq!(d.apps.changed.len(), 1);
        assert_eq!(d.hosts.added.len(), 1);
        assert_eq!(d.drivers.changed.len(), 1);
        assert_eq!(d.total_changes, 5);
    }

    #[test]
    fn parses_windows_date_formats_cleanly() {
        let iso = parse_windows_date_ms("2026-12-08").unwrap();
        let compact = parse_windows_date_ms("20261208").unwrap();
        let us = parse_windows_date_ms("12/08/2026").unwrap();
        assert_eq!(iso, compact);
        assert_eq!(iso, us);
        assert!(format_date_ms(iso).starts_with("2026-12-08"));
        assert!(parse_windows_date_ms("").is_none());
    }

    #[test]
    fn correlates_crash_after_driver_update_within_72h() {
        let base = parse_windows_date_ms("2026-12-01").unwrap();
        let mut events = vec![
            TimelineEvent {
                id: "drv1".into(),
                timestamp_ms: base,
                date_label: format_date_ms(base),
                category: "driver",
                severity: "info",
                title: "NVIDIA Driver 566.14".into(),
                detail: "GPU driver".into(),
                correlated_with: None,
            },
            TimelineEvent {
                id: "cr1".into(),
                timestamp_ms: base + 5 * 3_600_000,
                date_label: format_date_ms(base + 5 * 3_600_000),
                category: "crash",
                severity: "crit",
                title: "Display dwm.exe crash".into(),
                detail: "Kernel crash".into(),
                correlated_with: None,
            },
        ];
        let summary = correlate_timeline_events(&mut events);
        assert_eq!(events[0].id, "cr1");
        assert!(
            events[0]
                .correlated_with
                .as_deref()
                .is_some_and(|c| c.contains("~5h after: NVIDIA Driver 566.14"))
        );
        assert!(summary.contains("1 issue(s) occurred within 72h"));
    }

    #[test]
    fn auto_snapshot_config_roundtrips_and_clamps() {
        let dir = tempfile::tempdir().unwrap();
        let saved = save_auto_config(
            Some(dir.path()),
            AutoSnapshotConfig {
                enabled: true,
                interval_hours: 0,
                max_keep: 999,
                last_auto_ms: Some(1_700_000_000_000),
            },
        )
        .unwrap();
        assert!(saved.enabled);
        assert_eq!(saved.interval_hours, 1);
        assert_eq!(saved.max_keep, 50);
        let loaded = load_auto_config(Some(dir.path()));
        assert_eq!(loaded.interval_hours, 1);
        assert_eq!(loaded.max_keep, 50);
        assert_eq!(loaded.last_auto_ms, Some(1_700_000_000_000));
    }

    #[test]
    fn auto_snapshot_wait_parks_indefinitely_when_disabled() {
        let disabled = AutoSnapshotConfig {
            enabled: false,
            interval_hours: 24,
            max_keep: 5,
            last_auto_ms: None,
        };
        assert_eq!(next_auto_snapshot_wait_secs(&disabled, 1_000_000), None);

        let enabled_recent = AutoSnapshotConfig {
            enabled: true,
            interval_hours: 1,
            max_keep: 5,
            last_auto_ms: Some(1_000_000),
        };
        assert_eq!(
            next_auto_snapshot_wait_secs(&enabled_recent, 1_000_000 + 600_000),
            Some(3000)
        );
        assert_eq!(
            next_auto_snapshot_wait_secs(&enabled_recent, 1_000_000 + 7_200_000),
            Some(1)
        );
    }
}
