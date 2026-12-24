use crate::secrets;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Instant, SystemTime, UNIX_EPOCH},
};

const ALERTS_FILE: &str = "alerts.json";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlertRule {
    pub id: String,
    pub name: String,
    pub metric: String, // cpu_temp | gpu_temp | ram_pct | drive_free_pct | internet_down
    pub threshold: f64,
    pub duration_secs: u64,
    pub cooldown_secs: u64,
    pub enabled: bool,
    pub notify_toast: bool,
    pub target: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlertEvent {
    pub id: u64,
    pub timestamp_ms: u64,
    pub rule_id: String,
    pub rule_name: String,
    pub severity: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlertsStore {
    pub rules: Vec<AlertRule>,
    pub history: Vec<AlertEvent>,
    pub unread_count: usize,
    #[serde(default)]
    pub muted: bool,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AlertAction {
    SaveRule { rule: AlertRule },
    ToggleRule { id: String, enabled: bool },
    DeleteRule { id: String },
    ResetDefaults,
    ClearHistory,
    MarkRead,
    SetMuted { muted: bool },
    TestToast,
}

#[derive(Debug, Default)]
pub struct LiveTelemetryInput {
    pub cpu_temp: Option<f64>,
    pub gpu_temp: Option<f64>,
    pub ram_pct: Option<f64>,
    pub cpu_load: Option<f64>,
    pub min_drive_free_pct: Option<(String, f64)>,
    pub drives_free_pct: Vec<(String, f64)>,
    pub has_default_route: bool,
    pub gpu_power_w: Option<f64>,
    pub gpu_vram_pct: Option<f64>,
    pub min_fan_rpm: Option<(String, u32)>,
    pub nvme_max_temp: Option<f64>,
    pub net_rx_mbps: Option<f64>,
    pub net_tx_mbps: Option<f64>,
    pub disk_write_mbps: Option<f64>,
    pub writewatch_burn_gb_day: Option<f64>,
    pub process_write_mbps: Vec<(String, f64)>,
    pub app_traffic_mbps: Vec<(String, f64)>,
    pub running_processes: Vec<String>,
    pub uptime_hours: Option<f64>,
    pub battery_pct: Option<f64>,
    pub on_battery: Option<bool>,
    pub pending_reboot: bool,
    pub diagx_error_count: Option<usize>,
    pub anticheat_active: Option<String>,
    pub min_gamepad_battery_pct: Option<(String, f64)>,
    pub ping_results_ms: HashMap<String, f64>,
    pub offline_homelab_nodes: Vec<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct MetricNeeds {
    pub write_watch: bool,
    pub app_traffic: bool,
    pub processes: bool,
    pub battery: bool,
    pub gamepad_battery: bool,
    pub ping_targets: Vec<String>,
    pub homelab: bool,
    pub anticheat: bool,
    pub thermal: bool,
}

pub fn default_rules() -> Vec<AlertRule> {
    vec![
        AlertRule {
            id: "cpu-temp-high".into(),
            name: "CPU Overheating (≥ 85 °C)".into(),
            metric: "cpu_temp".into(),
            threshold: 85.0,
            duration_secs: 30,
            cooldown_secs: 300,
            enabled: true,
            notify_toast: true,
            target: None,
        },
        AlertRule {
            id: "gpu-temp-high".into(),
            name: "GPU Overheating (≥ 85 °C)".into(),
            metric: "gpu_temp".into(),
            threshold: 85.0,
            duration_secs: 30,
            cooldown_secs: 300,
            enabled: true,
            notify_toast: true,
            target: None,
        },
        AlertRule {
            id: "drive-space-low".into(),
            name: "Drive Free Space Below 10%".into(),
            metric: "drive_free_pct".into(),
            threshold: 10.0,
            duration_secs: 15,
            cooldown_secs: 1800,
            enabled: true,
            notify_toast: true,
            target: None,
        },
        AlertRule {
            id: "ram-pressure".into(),
            name: "High Memory Pressure (≥ 92%)".into(),
            metric: "ram_pct".into(),
            threshold: 92.0,
            duration_secs: 20,
            cooldown_secs: 300,
            enabled: true,
            notify_toast: true,
            target: None,
        },
        AlertRule {
            id: "network-drop".into(),
            name: "Network / Default Route Lost".into(),
            metric: "internet_down".into(),
            threshold: 1.0,
            duration_secs: 10,
            cooldown_secs: 180,
            enabled: false,
            notify_toast: true,
            target: None,
        },
    ]
}

struct RuntimeTracker {
    breached_since: HashMap<String, Instant>,
    last_fired: HashMap<String, Instant>,
    next_event_id: u64,
}

pub struct AlertsEngine {
    file: Option<PathBuf>,
    store: Mutex<AlertsStore>,
    tracker: Mutex<RuntimeTracker>,
    unread: AtomicUsize,
    has_enabled: AtomicBool,
}

impl AlertsEngine {
    pub fn open(dir: Option<&Path>) -> Self {
        let file = dir.map(|d| d.join(ALERTS_FILE));
        let store = file
            .as_ref()
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|raw| serde_json::from_str::<AlertsStore>(&raw).ok())
            .unwrap_or_else(|| AlertsStore {
                rules: default_rules(),
                history: Vec::new(),
                unread_count: 0,
                muted: false,
            });
        ensure_toast_aumid_registered();
        let initial_unread = store.unread_count;
        let initial_enabled = !store.muted && store.rules.iter().any(|r| r.enabled);
        let next_event_id = store.history.iter().map(|e| e.id).max().unwrap_or(0) + 1;
        Self {
            file,
            store: Mutex::new(store),
            tracker: Mutex::new(RuntimeTracker {
                breached_since: HashMap::new(),
                last_fired: HashMap::new(),
                next_event_id,
            }),
            unread: AtomicUsize::new(initial_unread),
            has_enabled: AtomicBool::new(initial_enabled),
        }
    }

    pub fn snapshot(&self) -> AlertsStore {
        self.store.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn unread_count(&self) -> usize {
        self.unread.load(Ordering::Acquire)
    }

    pub fn has_enabled_rules(&self) -> bool {
        self.has_enabled.load(Ordering::Acquire)
    }

    pub fn record_external_alert(&self, rule_name: &str, severity: &str, message: &str) {
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        let mut tracker = self.tracker.lock().unwrap_or_else(|e| e.into_inner());
        let id = tracker.next_event_id;
        tracker.next_event_id += 1;
        store.history.insert(
            0,
            AlertEvent {
                id,
                timestamp_ms: now_ms(),
                rule_id: "lan-mesh-peer".into(),
                rule_name: rule_name.to_owned(),
                severity: severity.to_owned(),
                message: message.to_owned(),
            },
        );
        store.history.truncate(120);
        store.unread_count = store.unread_count.saturating_add(1);
        self.unread.store(store.unread_count, Ordering::Release);
        let notify = !store.muted;
        let snapshot = store.clone();
        drop(tracker);
        drop(store);
        self.persist(&snapshot);
        if notify {
            let title = rule_name.to_owned();
            let body = message.to_owned();
            std::thread::spawn(move || send_windows_toast(&title, &body));
        }
    }

    pub fn latest_events(&self, max: usize) -> Vec<AlertEvent> {
        self.store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .history
            .iter()
            .take(max)
            .cloned()
            .collect()
    }

    pub fn active_metric_needs(&self) -> MetricNeeds {
        let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        let mut needs = MetricNeeds::default();
        if store.muted {
            return needs;
        }
        for rule in store.rules.iter().filter(|r| r.enabled) {
            match rule.metric.as_str() {
                "disk_write_mbps" | "writewatch_burn_gb_day" => needs.write_watch = true,
                "app_traffic_mbps" => needs.app_traffic = true,
                "process_running" | "process_stopped" => needs.processes = true,
                "battery_pct" | "on_battery" => needs.battery = true,
                "gamepad_battery_pct" => needs.gamepad_battery = true,
                "ping_ms" => {
                    let target = rule
                        .target
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or("1.1.1.1")
                        .to_ascii_lowercase();
                    if !needs.ping_targets.contains(&target) {
                        needs.ping_targets.push(target);
                    }
                }
                "homelab_node_down" => needs.homelab = true,
                "anticheat_active" => needs.anticheat = true,
                "fan_rpm_low" | "nvme_temp" => needs.thermal = true,
                _ => {}
            }
        }
        needs
    }

    fn persist(&self, store: &AlertsStore) {
        if let Some(path) = &self.file {
            secrets::write_json_atomic(path, store);
        }
    }

    pub fn evaluate(&self, input: &LiveTelemetryInput) -> bool {
        let now = Instant::now();
        let (rules, muted) = {
            let s = self.store.lock().unwrap_or_else(|e| e.into_inner());
            (s.rules.clone(), s.muted)
        };
        if muted {
            return false;
        }
        let mut fired: Vec<(AlertRule, String, String)> = Vec::new();
        {
            let mut tracker = self.tracker.lock().unwrap_or_else(|e| e.into_inner());
            for rule in &rules {
                if !rule.enabled {
                    tracker.breached_since.remove(&rule.id);
                    continue;
                }
                let breach = evaluate_rule(rule, input);
                if let Some((severity, msg)) = breach {
                    let since = *tracker.breached_since.entry(rule.id.clone()).or_insert(now);
                    if now.duration_since(since).as_secs() >= rule.duration_secs {
                        let cooled = tracker
                            .last_fired
                            .get(&rule.id)
                            .is_none_or(|&t| now.duration_since(t).as_secs() >= rule.cooldown_secs);
                        if cooled {
                            tracker.last_fired.insert(rule.id.clone(), now);
                            fired.push((rule.clone(), severity.to_owned(), msg));
                        }
                    }
                } else {
                    tracker.breached_since.remove(&rule.id);
                }
            }
        }
        if fired.is_empty() {
            return false;
        }
        let mut toasts = Vec::new();
        let to_persist = {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            let mut tracker = self.tracker.lock().unwrap_or_else(|e| e.into_inner());
            let ts = now_ms();
            for (rule, severity, msg) in fired {
                let id = tracker.next_event_id;
                tracker.next_event_id += 1;
                store.history.insert(
                    0,
                    AlertEvent {
                        id,
                        timestamp_ms: ts,
                        rule_id: rule.id.clone(),
                        rule_name: rule.name.clone(),
                        severity,
                        message: msg.clone(),
                    },
                );
                store.unread_count = store.unread_count.saturating_add(1);
                if rule.notify_toast {
                    toasts.push((rule.name, msg));
                }
            }
            store.history.truncate(120);
            self.unread.store(store.unread_count, Ordering::Release);
            store.clone()
        };
        self.persist(&to_persist);
        for (title, body) in toasts {
            std::thread::spawn(move || {
                send_windows_toast(&title, &body);
            });
        }
        true
    }

    pub fn execute(&self, action: AlertAction) -> Result<(AlertsStore, String), String> {
        let (snapshot, changed, message) = {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            let mut changed = true;
            let message = match action {
                AlertAction::SaveRule { mut rule } => {
                    let name = rule.name.trim().to_owned();
                    if name.is_empty() {
                        return Err("Rule name is required.".into());
                    }
                    rule.name = name;
                    rule.target = rule
                        .target
                        .take()
                        .map(|s| s.trim().to_owned())
                        .filter(|s| !s.is_empty());
                    if matches!(rule.metric.as_str(), "process_running" | "process_stopped")
                        && rule.target.is_none()
                    {
                        return Err(
                            "Target process name is required for this rule (e.g. obs64.exe)."
                                .into(),
                        );
                    }
                    if rule.id.trim().is_empty() {
                        rule.id = format!("rule-{}", now_ms());
                    }
                    rule.cooldown_secs = rule.cooldown_secs.max(15);
                    if let Some(existing) = store.rules.iter_mut().find(|r| r.id == rule.id) {
                        *existing = rule.clone();
                    } else {
                        store.rules.push(rule.clone());
                    }
                    format!("Saved alert rule '{}'.", rule.name)
                }
                AlertAction::ToggleRule { id, enabled } => {
                    let rule = store
                        .rules
                        .iter_mut()
                        .find(|r| r.id == id)
                        .ok_or("Rule not found.")?;
                    changed = rule.enabled != enabled;
                    rule.enabled = enabled;
                    format!(
                        "{} rule '{}'.",
                        if enabled { "Enabled" } else { "Paused" },
                        rule.name
                    )
                }
                AlertAction::DeleteRule { id } => {
                    let before = store.rules.len();
                    store.rules.retain(|r| r.id != id);
                    if store.rules.len() == before {
                        return Err("Rule not found.".into());
                    }
                    let mut tracker = self.tracker.lock().unwrap_or_else(|e| e.into_inner());
                    tracker.breached_since.remove(&id);
                    tracker.last_fired.remove(&id);
                    "Deleted alert rule.".into()
                }
                AlertAction::ResetDefaults => {
                    store.rules = default_rules();
                    let mut tracker = self.tracker.lock().unwrap_or_else(|e| e.into_inner());
                    tracker.breached_since.clear();
                    tracker.last_fired.clear();
                    "Restored default watchdog rules.".into()
                }
                AlertAction::ClearHistory => {
                    changed = !store.history.is_empty() || store.unread_count != 0;
                    store.history.clear();
                    store.unread_count = 0;
                    "Cleared alert history.".into()
                }
                AlertAction::MarkRead => {
                    changed = store.unread_count != 0;
                    store.unread_count = 0;
                    "Marked alerts as read.".into()
                }
                AlertAction::SetMuted { muted } => {
                    changed = store.muted != muted;
                    store.muted = muted;
                    if muted {
                        "Smart Alerts globally muted.".into()
                    } else {
                        "Smart Alerts resumed.".into()
                    }
                }
                AlertAction::TestToast => {
                    let mut tracker = self.tracker.lock().unwrap_or_else(|e| e.into_inner());
                    let id = tracker.next_event_id;
                    tracker.next_event_id += 1;
                    store.history.insert(
                        0,
                        AlertEvent {
                            id,
                            timestamp_ms: now_ms(),
                            rule_id: "test".into(),
                            rule_name: "CoreWatch Test Alert".into(),
                            severity: "info".into(),
                            message: "Smart Alerts & Watchdog pipeline is active.".into(),
                        },
                    );
                    store.history.truncate(120);
                    std::thread::spawn(|| {
                        send_windows_toast(
                            "RustCoreWatch Alert Test",
                            "Smart Alerts & Watchdog notifications are working.",
                        );
                    });
                    "Sent Windows test notification.".into()
                }
            };
            self.unread.store(store.unread_count, Ordering::Release);
            self.has_enabled.store(
                !store.muted && store.rules.iter().any(|r| r.enabled),
                Ordering::Release,
            );
            (store.clone(), changed, message)
        };
        if changed {
            self.persist(&snapshot);
        }
        Ok((snapshot, message))
    }
}

fn normalize_proc_name(s: &str) -> String {
    let low = s.trim().to_ascii_lowercase();
    low.strip_suffix(".exe").unwrap_or(&low).to_owned()
}

fn matches_proc(candidate: &str, target: &str) -> bool {
    let t = normalize_proc_name(target);
    !t.is_empty() && normalize_proc_name(candidate) == t
}

fn matches_drive(mount: &str, target: &str) -> bool {
    let m = mount
        .trim()
        .trim_end_matches(['\\', '/', ':'])
        .to_ascii_uppercase();
    let t = target
        .trim()
        .trim_end_matches(['\\', '/', ':'])
        .to_ascii_uppercase();
    !t.is_empty() && m == t
}

fn evaluate_rule(rule: &AlertRule, input: &LiveTelemetryInput) -> Option<(&'static str, String)> {
    let target = rule
        .target
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    match rule.metric.as_str() {
        "cpu_temp" => input.cpu_temp.filter(|&v| v >= rule.threshold).map(|v| {
            (
                "critical",
                format!("CPU reached {v:.0} °C (limit {:.0} °C)", rule.threshold),
            )
        }),
        "gpu_temp" => input.gpu_temp.filter(|&v| v >= rule.threshold).map(|v| {
            (
                "critical",
                format!("GPU reached {v:.0} °C (limit {:.0} °C)", rule.threshold),
            )
        }),
        "cpu_load" => input.cpu_load.filter(|&v| v >= rule.threshold).map(|v| {
            (
                "warning",
                format!("CPU load at {v:.0}% (limit {:.0}%)", rule.threshold),
            )
        }),
        "ram_pct" => input.ram_pct.filter(|&v| v >= rule.threshold).map(|v| {
            (
                "warning",
                format!("RAM usage at {v:.1}% (limit {:.0}%)", rule.threshold),
            )
        }),
        "gpu_power_w" => input.gpu_power_w.filter(|&v| v >= rule.threshold).map(|v| {
            (
                "warning",
                format!("GPU power draw at {v:.0} W (limit {:.0} W)", rule.threshold),
            )
        }),
        "gpu_vram_pct" => input
            .gpu_vram_pct
            .filter(|&v| v >= rule.threshold)
            .map(|v| {
                (
                    "warning",
                    format!("GPU VRAM usage at {v:.1}% (limit {:.0}%)", rule.threshold),
                )
            }),
        "fan_rpm_low" => input
            .min_fan_rpm
            .as_ref()
            .filter(|(_, rpm)| (*rpm as f64) <= rule.threshold)
            .map(|(name, rpm)| {
                (
                    "critical",
                    format!(
                        "Cooling fan/pump '{name}' dropped to {rpm} RPM (min {:.0} RPM)",
                        rule.threshold
                    ),
                )
            }),
        "nvme_temp" => input
            .nvme_max_temp
            .filter(|&v| v >= rule.threshold)
            .map(|v| {
                (
                    "critical",
                    format!(
                        "Storage drive reached {v:.0} °C (limit {:.0} °C)",
                        rule.threshold
                    ),
                )
            }),
        "drive_free_pct" => {
            let matched = if let Some(drv) = target {
                input
                    .drives_free_pct
                    .iter()
                    .find(|(m, _)| matches_drive(m, drv))
                    .or_else(|| {
                        input
                            .min_drive_free_pct
                            .as_ref()
                            .filter(|(m, _)| matches_drive(m, drv))
                    })
            } else {
                input.min_drive_free_pct.as_ref()
            };
            matched
                .filter(|(_, free)| *free <= rule.threshold)
                .map(|(drive, free)| {
                    (
                        "warning",
                        format!(
                            "Drive {drive} has only {free:.1}% free (limit {:.0}%)",
                            rule.threshold
                        ),
                    )
                })
        }
        "disk_write_mbps" => {
            if let Some(proc_target) = target {
                input
                    .process_write_mbps
                    .iter()
                    .filter(|(name, _)| matches_proc(name, proc_target))
                    .max_by(|a, b| a.1.total_cmp(&b.1))
                    .filter(|(_, mbps)| *mbps >= rule.threshold)
                    .map(|(name, mbps)| {
                        (
                            "warning",
                            format!(
                                "{name} writing at {mbps:.1} MB/s (limit {:.1} MB/s)",
                                rule.threshold
                            ),
                        )
                    })
            } else {
                input
                    .disk_write_mbps
                    .filter(|&v| v >= rule.threshold)
                    .map(|v| {
                        (
                            "warning",
                            format!(
                                "System disk write rate at {v:.1} MB/s (limit {:.1} MB/s)",
                                rule.threshold
                            ),
                        )
                    })
            }
        }
        "writewatch_burn_gb_day" => input
            .writewatch_burn_gb_day
            .filter(|&v| v >= rule.threshold)
            .map(|v| {
                (
                    "warning",
                    format!(
                        "Projected SSD write burn at {v:.0} GB/day (limit {:.0} GB/day)",
                        rule.threshold
                    ),
                )
            }),
        "internet_down" => (!input.has_default_route).then(|| {
            (
                "critical",
                "Default IPv4 network route is unavailable.".to_owned(),
            )
        }),
        "net_rx_mbps" => input.net_rx_mbps.filter(|&v| v >= rule.threshold).map(|v| {
            (
                "warning",
                format!(
                    "Download traffic at {v:.1} Mbps (limit {:.1} Mbps)",
                    rule.threshold
                ),
            )
        }),
        "net_tx_mbps" => input.net_tx_mbps.filter(|&v| v >= rule.threshold).map(|v| {
            (
                "warning",
                format!(
                    "Upload traffic at {v:.1} Mbps (limit {:.1} Mbps)",
                    rule.threshold
                ),
            )
        }),
        "app_traffic_mbps" => {
            let best = if let Some(proc_target) = target {
                input
                    .app_traffic_mbps
                    .iter()
                    .filter(|(name, _)| matches_proc(name, proc_target))
                    .max_by(|a, b| a.1.total_cmp(&b.1))
            } else {
                input
                    .app_traffic_mbps
                    .iter()
                    .max_by(|a, b| a.1.total_cmp(&b.1))
            };
            best.filter(|(_, mbps)| *mbps >= rule.threshold)
                .map(|(name, mbps)| {
                    (
                        "warning",
                        format!(
                            "App '{name}' network traffic at {mbps:.1} Mbps (limit {:.1} Mbps)",
                            rule.threshold
                        ),
                    )
                })
        }
        "ping_ms" => {
            let key = target.unwrap_or("1.1.1.1").to_ascii_lowercase();
            input
                .ping_results_ms
                .get(&key)
                .copied()
                .filter(|&ms| ms >= rule.threshold)
                .map(|ms| {
                    (
                        "warning",
                        format!(
                            "High latency to {key}: {ms:.0} ms (limit {:.0} ms)",
                            rule.threshold
                        ),
                    )
                })
        }
        "homelab_node_down" => {
            if let Some(node_target) = target {
                let low = node_target.to_ascii_lowercase();
                input
                    .offline_homelab_nodes
                    .iter()
                    .find(|n| n.to_ascii_lowercase() == low)
                    .map(|name| ("critical", format!("Homelab node '{name}' is offline.")))
            } else if !input.offline_homelab_nodes.is_empty() {
                Some((
                    "critical",
                    format!(
                        "Homelab node(s) offline: {}",
                        input.offline_homelab_nodes.join(", ")
                    ),
                ))
            } else {
                None
            }
        }
        "process_running" => {
            let proc_target = target?;
            input
                .running_processes
                .iter()
                .find(|p| matches_proc(p, proc_target))
                .map(|name| ("info", format!("Process '{name}' is running.")))
        }
        "process_stopped" => {
            let proc_target = target?;
            (!input.running_processes.is_empty()
                && !input
                    .running_processes
                    .iter()
                    .any(|p| matches_proc(p, proc_target)))
            .then(|| {
                (
                    "critical",
                    format!("Process '{proc_target}' is not running."),
                )
            })
        }
        "uptime_hours" => input
            .uptime_hours
            .filter(|&v| v >= rule.threshold)
            .map(|v| {
                (
                    "info",
                    format!(
                        "System uptime reached {v:.1} hours ({:.1} days) — consider a reboot.",
                        v / 24.0
                    ),
                )
            }),
        "battery_pct" => input.battery_pct.filter(|&v| v <= rule.threshold).map(|v| {
            (
                if v <= 10.0 { "critical" } else { "warning" },
                format!("Battery level at {v:.0}% (min {:.0}%)", rule.threshold),
            )
        }),
        "on_battery" => (input.on_battery == Some(true)).then(|| {
            (
                "warning",
                "System switched to battery power (AC disconnected).".to_owned(),
            )
        }),
        "pending_reboot" => input.pending_reboot.then(|| {
            (
                "info",
                "Windows has a pending reboot from recent updates or driver changes.".to_owned(),
            )
        }),
        "diagx_errors" => input
            .diagx_error_count
            .filter(|&cnt| (cnt as f64) >= rule.threshold)
            .map(|cnt| {
                (
                    "warning",
                    format!(
                        "UltimaDiagX detected {cnt} Critical/Error event(s) (limit {:.0})",
                        rule.threshold
                    ),
                )
            }),
        "anticheat_active" => input.anticheat_active.as_ref().map(|ac| {
            (
                "info",
                format!("Anti-Cheat Safe Mode active ({ac} detected)."),
            )
        }),
        "gamepad_battery_pct" => input
            .min_gamepad_battery_pct
            .as_ref()
            .filter(|(_, pct)| *pct <= rule.threshold)
            .map(|(name, pct)| {
                (
                    "warning",
                    format!(
                        "Controller '{name}' battery low at {pct:.0}% (min {:.0}%)",
                        rule.threshold
                    ),
                )
            }),
        _ => None,
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn escape_xml(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn ensure_toast_aumid_registered() {
    static REGISTERED: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    REGISTERED.get_or_init(|| {
        let icon_path = std::env::var_os("LOCALAPPDATA")
            .map(std::path::PathBuf::from)
            .map(|p| p.join("CoreWatch").join("toast-icon.png"));
        let icon_uri = icon_path.and_then(|path| {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            const ICON_BYTES: &[u8] = include_bytes!("../ui/icon-64.png");
            let needs_write = std::fs::metadata(&path)
                .map(|m| m.len() != ICON_BYTES.len() as u64)
                .unwrap_or(true);
            if needs_write {
                let _ = std::fs::write(&path, ICON_BYTES);
            }
            path.is_file().then(|| path.to_string_lossy().into_owned())
        });
        if let Ok((key, _)) = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
            .create_subkey(r"Software\Classes\AppUserModelId\com.corewatch.rust.dashboard")
        {
            let _ = key.set_value("DisplayName", &"RustCoreWatch");
            let _ = key.set_value("IconBackgroundColor", &"0");
            if let Some(uri) = icon_uri {
                let _ = key.set_value("IconUri", &uri);
            }
        }
    });
}

fn spawn_windows_toast(title: &str, body: &str, audio_src: Option<&str>) {
    ensure_toast_aumid_registered();
    let Ok(sysdir) = crate::network::system_directory() else {
        return;
    };
    let ps = sysdir.join(r"WindowsPowerShell\v1.0\powershell.exe");
    let t = escape_xml(title).replace('\'', "''");
    let b = escape_xml(body).replace('\'', "''");
    let audio_xml = audio_src
        .map(|src| format!("<audio src=\"{}\"/>", escape_xml(src).replace('\'', "''")))
        .unwrap_or_default();
    let script = format!(
        "[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null; \
         [Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime] | Out-Null; \
         $xml = New-Object Windows.Data.Xml.Dom.XmlDocument; \
         $xml.LoadXml('<toast><visual><binding template=\"ToastGeneric\"><text>{t}</text><text>{b}</text></binding></visual>{audio_xml}</toast>'); \
         $toast = [Windows.UI.Notifications.ToastNotification]::new($xml); \
         [Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('com.corewatch.rust.dashboard').Show($toast)"
    );
    let _ = std::thread::Builder::new()
        .name("cw-toast".into())
        .spawn(move || {
            let _ = Command::new(ps)
                .args(["-NoProfile", "-NonInteractive", "-Command", &script])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
        });
}

fn send_windows_toast(title: &str, body: &str) {
    static LAST_TOAST: std::sync::OnceLock<Mutex<Option<std::time::Instant>>> =
        std::sync::OnceLock::new();
    let gate = LAST_TOAST.get_or_init(|| Mutex::new(None));
    {
        let mut last = gate.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(5)) {
            return;
        }
        *last = Some(std::time::Instant::now());
    }
    spawn_windows_toast(title, body, None);
}

pub fn send_windows_chat_toast(title: &str, body: &str) {
    static LAST_CHAT_TOAST: std::sync::OnceLock<Mutex<Option<std::time::Instant>>> =
        std::sync::OnceLock::new();
    let gate = LAST_CHAT_TOAST.get_or_init(|| Mutex::new(None));
    {
        let mut last = gate.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(1)) {
            return;
        }
        *last = Some(std::time::Instant::now());
    }
    spawn_windows_toast(title, body, Some("ms-winsoundevent:Notification.IM"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_and_records_rule_triggers() {
        let dir = tempfile::tempdir().unwrap();
        let engine = AlertsEngine::open(Some(dir.path()));
        engine
            .execute(AlertAction::SaveRule {
                rule: AlertRule {
                    id: "instant-ram".into(),
                    name: "Instant RAM".into(),
                    metric: "ram_pct".into(),
                    threshold: 80.0,
                    duration_secs: 0,
                    cooldown_secs: 60,
                    enabled: true,
                    notify_toast: false,
                    target: None,
                },
            })
            .unwrap();
        engine.evaluate(&LiveTelemetryInput {
            cpu_temp: Some(50.0),
            gpu_temp: Some(45.0),
            ram_pct: Some(90.0),
            cpu_load: Some(20.0),
            min_drive_free_pct: Some(("C:".into(), 45.0)),
            has_default_route: true,
            ..Default::default()
        });
        let snap = engine.snapshot();
        assert_eq!(snap.unread_count, 1);
        assert_eq!(snap.history[0].rule_id, "instant-ram");
    }

    #[test]
    fn evaluates_expanded_watchdog_metrics_and_needs() {
        let dir = tempfile::tempdir().unwrap();
        let engine = AlertsEngine::open(Some(dir.path()));

        // Process rules must require a target process name
        let missing_target = engine.execute(AlertAction::SaveRule {
            rule: AlertRule {
                id: "bad-proc".into(),
                name: "Missing Target".into(),
                metric: "process_stopped".into(),
                threshold: 1.0,
                duration_secs: 0,
                cooldown_secs: 60,
                enabled: true,
                notify_toast: false,
                target: Some("   ".into()),
            },
        });
        assert!(missing_target.is_err());

        let rules = vec![
            (
                "ww-rate",
                "WriteWatch",
                "disk_write_mbps",
                50.0,
                Some("obs64.exe"),
            ),
            ("ww-burn", "Burn", "writewatch_burn_gb_day", 200.0, None),
            (
                "app-net",
                "App Net",
                "app_traffic_mbps",
                10.0,
                Some("steam"),
            ),
            (
                "proc-stop",
                "OBS Down",
                "process_stopped",
                1.0,
                Some("obs64.exe"),
            ),
            (
                "proc-run",
                "Updater",
                "process_running",
                1.0,
                Some("setup.exe"),
            ),
            ("uptime", "Uptime", "uptime_hours", 168.0, None),
            ("drv-d", "D Free", "drive_free_pct", 15.0, Some("D:")),
            ("bat", "Battery", "battery_pct", 20.0, None),
            ("ac", "AntiCheat", "anticheat_active", 1.0, None),
            ("ping", "Ping", "ping_ms", 100.0, Some("1.1.1.1")),
            ("hl", "Homelab", "homelab_node_down", 1.0, Some("pve1")),
            ("fan", "Pump", "fan_rpm_low", 500.0, None),
        ];
        for (id, name, metric, threshold, target) in rules {
            engine
                .execute(AlertAction::SaveRule {
                    rule: AlertRule {
                        id: id.into(),
                        name: name.into(),
                        metric: metric.into(),
                        threshold,
                        duration_secs: 0,
                        cooldown_secs: 60,
                        enabled: true,
                        notify_toast: false,
                        target: target.map(str::to_owned),
                    },
                })
                .unwrap();
        }

        let needs = engine.active_metric_needs();
        assert!(needs.write_watch);
        assert!(needs.app_traffic);
        assert!(needs.processes);
        assert!(needs.battery);
        assert!(needs.anticheat);
        assert!(needs.homelab);
        assert!(needs.thermal);
        assert_eq!(needs.ping_targets, vec!["1.1.1.1"]);

        let mut pings = HashMap::new();
        pings.insert("1.1.1.1".into(), 142.0);
        let fired = engine.evaluate(&LiveTelemetryInput {
            has_default_route: true,
            drives_free_pct: vec![("C:".into(), 60.0), ("D:".into(), 12.0)],
            process_write_mbps: vec![("obs64.exe".into(), 64.5)],
            writewatch_burn_gb_day: Some(250.0),
            app_traffic_mbps: vec![("steam.exe".into(), 25.0)],
            running_processes: vec!["setup.exe".into()],
            uptime_hours: Some(170.0),
            battery_pct: Some(18.0),
            anticheat_active: Some("Riot Vanguard".into()),
            ping_results_ms: pings,
            offline_homelab_nodes: vec!["pve1".into()],
            min_fan_rpm: Some(("AIO Pump".into(), 0)),
            ..Default::default()
        });
        assert!(fired);

        let snap = engine.snapshot();
        let fired_ids: Vec<&str> = snap.history.iter().map(|e| e.rule_id.as_str()).collect();
        for expected in [
            "ww-rate",
            "ww-burn",
            "app-net",
            "proc-stop",
            "proc-run",
            "uptime",
            "drv-d",
            "bat",
            "ac",
            "ping",
            "hl",
            "fan",
        ] {
            assert!(
                fired_ids.contains(&expected),
                "Expected rule '{expected}' to fire, got {fired_ids:?}"
            );
        }

        engine
            .execute(AlertAction::SetMuted { muted: true })
            .unwrap();
        assert_eq!(engine.active_metric_needs(), MetricNeeds::default());
    }
}
