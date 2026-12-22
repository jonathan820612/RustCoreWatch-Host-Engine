use crate::{homelab::ServerConnection, secrets};
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TrueNasAction {
    Overview {
        id: String,
    },
    PoolScrub {
        id: String,
        pool_id: u64,
        action: String, // START | STOP
    },
    ListDatasets {
        id: String,
    },
    ListSnapshots {
        id: String,
        dataset_filter: Option<String>,
    },
    CreateSnapshot {
        id: String,
        dataset: String,
        name: String,
        #[serde(default)]
        recursive: bool,
    },
    RollbackSnapshot {
        id: String,
        snapshot_id: String,
        #[serde(default)]
        force: bool,
    },
    DeleteSnapshot {
        id: String,
        snapshot_id: String,
    },
    AppControl {
        id: String,
        app_name: String,
        command: String, // start | stop | redeploy | upgrade
    },
    ServiceControl {
        id: String,
        service: String,
        command: String, // start | stop | restart
    },
    DismissAlert {
        id: String,
        uuid: String,
        #[serde(default = "default_true")]
        dismiss: bool,
    },
    ListJobs {
        id: String,
    },
    RunReplication {
        id: String,
        task_id: u64,
    },
    RunCloudSync {
        id: String,
        task_id: u64,
    },
    SystemPower {
        id: String,
        command: String, // reboot | shutdown
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrueNasResponse {
    pub ok: bool,
    pub message: String,
    pub data: serde_json::Value,
}

fn default_true() -> bool {
    true
}

impl TrueNasAction {
    pub fn node_id(&self) -> &str {
        match self {
            Self::Overview { id }
            | Self::PoolScrub { id, .. }
            | Self::ListDatasets { id }
            | Self::ListSnapshots { id, .. }
            | Self::CreateSnapshot { id, .. }
            | Self::RollbackSnapshot { id, .. }
            | Self::DeleteSnapshot { id, .. }
            | Self::AppControl { id, .. }
            | Self::ServiceControl { id, .. }
            | Self::DismissAlert { id, .. }
            | Self::ListJobs { id }
            | Self::RunReplication { id, .. }
            | Self::RunCloudSync { id, .. }
            | Self::SystemPower { id, .. } => id.as_str(),
        }
    }
}

pub fn execute(c: &ServerConnection, action: TrueNasAction) -> Result<TrueNasResponse, String> {
    match action {
        TrueNasAction::Overview { .. } => {
            let sys = tn_get(c, "/system/info", 6000, 128 * 1024)?;
            let pools_raw = tn_get(c, "/pool", 6000, 512 * 1024).unwrap_or(serde_json::json!([]));
            let alerts_raw =
                tn_get(c, "/alert/list", 5000, 256 * 1024).unwrap_or(serde_json::json!([]));
            let disks_raw = tn_get(c, "/disk", 6000, 512 * 1024).unwrap_or(serde_json::json!([]));
            let smb_raw =
                tn_get(c, "/sharing/smb", 4000, 256 * 1024).unwrap_or(serde_json::json!([]));
            let nfs_raw =
                tn_get(c, "/sharing/nfs", 4000, 256 * 1024).unwrap_or(serde_json::json!([]));
            let services_raw =
                tn_get(c, "/service", 4000, 256 * 1024).unwrap_or(serde_json::json!([]));

            // SCALE 24.10+ uses /app; older SCALE uses /chart/release; CORE returns 404.
            let (apps_backend, apps_raw) = match tn_get(c, "/app", 5000, 512 * 1024) {
                Ok(v) if v.is_array() => ("docker", v),
                _ => match tn_get(c, "/chart/release", 5000, 512 * 1024) {
                    Ok(v) if v.is_array() => ("chart", v),
                    _ => ("none", serde_json::json!([])),
                },
            };

            let pools = parse_pools(&pools_raw);
            let alerts = parse_alerts(&alerts_raw);
            let disks = parse_disks(&disks_raw);
            let shares = parse_shares(&smb_raw, &nfs_raw);
            let apps = parse_apps(&apps_raw, apps_backend);
            let services = parse_services(&services_raw);

            let active_alerts = alerts
                .iter()
                .filter(|a| !a["dismissed"].as_bool().unwrap_or(false))
                .count();
            let healthy_pools = pools
                .iter()
                .filter(|p| p["healthy"].as_bool().unwrap_or(false))
                .count();
            let running_apps = apps
                .iter()
                .filter(|a| a["state"].as_str() == Some("RUNNING"))
                .count();

            let hostname = sys
                .get("hostname")
                .and_then(|v| v.as_str())
                .unwrap_or(&c.name);
            let version = sys.get("version").and_then(|v| v.as_str()).unwrap_or("");
            let msg = format!(
                "{hostname}: {healthy_pools}/{} ZFS pool(s) healthy · {} disk(s) · {running_apps}/{} app(s) · {active_alerts} alert(s)",
                pools.len(),
                disks.len(),
                apps.len()
            );

            Ok(TrueNasResponse {
                ok: true,
                message: msg,
                data: serde_json::json!({
                    "serverName": c.name,
                    "host": c.host,
                    "port": c.port,
                    "system": {
                        "hostname": hostname,
                        "version": version,
                        "model": sys.get("model").and_then(|v| v.as_str()).unwrap_or(""),
                        "cores": sys.get("cores").and_then(|v| v.as_u64()).unwrap_or(0),
                        "physmem": sys.get("physmem").and_then(|v| v.as_u64()).unwrap_or(0),
                        "uptimeSec": sys.get("uptime_seconds").and_then(|v| v.as_f64()).unwrap_or(0.0) as u64,
                        "loadavg": sys.get("loadavg").cloned().unwrap_or_else(|| serde_json::json!([])),
                    },
                    "pools": pools,
                    "alerts": alerts,
                    "disks": disks,
                    "shares": shares,
                    "appsBackend": apps_backend,
                    "apps": apps,
                    "services": services,
                }),
            })
        }
        TrueNasAction::PoolScrub {
            pool_id, action, ..
        } => {
            let act = match action.trim().to_ascii_uppercase().as_str() {
                "START" => "START",
                "STOP" => "STOP",
                _ => return Err("Pool scrub action must be START or STOP.".into()),
            };
            let res = tn_post_json(
                c,
                &format!("/pool/id/{pool_id}/scrub"),
                &serde_json::json!({ "action": act }),
                10000,
            )?;
            Ok(TrueNasResponse {
                ok: true,
                message: format!("Sent ZFS scrub {act} to pool #{pool_id}."),
                data: res,
            })
        }
        TrueNasAction::ListDatasets { .. } => {
            let raw = tn_get(c, "/pool/dataset", 7000, 1024 * 1024)?;
            let list: Vec<serde_json::Value> = raw
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .map(|d| {
                            serde_json::json!({
                                "id": d.get("id").and_then(|v| v.as_str()).unwrap_or(""),
                                "name": d.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                                "pool": d.get("pool").and_then(|v| v.as_str()).unwrap_or(""),
                                "type": d.get("type").and_then(|v| v.as_str()).unwrap_or("FILESYSTEM"),
                                "mountpoint": d.get("mountpoint").and_then(|v| v.as_str()).unwrap_or(""),
                                "used": prop_raw(d, "used"),
                                "usedStr": prop_value(d, "used"),
                                "available": prop_raw(d, "available"),
                                "availableStr": prop_value(d, "available"),
                                "compression": prop_value(d, "compression"),
                                "readonly": prop_value(d, "readonly"),
                                "comments": prop_value(d, "comments"),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            Ok(TrueNasResponse {
                ok: true,
                message: format!("Loaded {} ZFS dataset(s).", list.len()),
                data: serde_json::json!({ "datasets": list }),
            })
        }
        TrueNasAction::ListSnapshots { dataset_filter, .. } => {
            let raw = tn_get(c, "/zfs/snapshot?limit=200", 8000, 1024 * 1024)?;
            let filter = dataset_filter
                .as_deref()
                .map(str::trim)
                .unwrap_or("")
                .to_ascii_lowercase();
            let mut list: Vec<serde_json::Value> = raw
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|s| {
                            let id = s.get("id").and_then(|v| v.as_str()).unwrap_or("");
                            let ds = s.get("dataset").and_then(|v| v.as_str()).unwrap_or("");
                            if !filter.is_empty()
                                && !ds.to_ascii_lowercase().contains(&filter)
                                && !id.to_ascii_lowercase().contains(&filter)
                            {
                                return None;
                            }
                            let props = s.get("properties");
                            let creation = props
                                .and_then(|p| p.get("creation"))
                                .and_then(|c| c.get("parsed").and_then(|x| x.get("$date")))
                                .and_then(|v| v.as_u64())
                                .map(|ms| ms / 1000)
                                .unwrap_or(0);
                            let used_str = props
                                .and_then(|p| p.get("used"))
                                .and_then(|u| u.get("value"))
                                .and_then(|v| v.as_str())
                                .unwrap_or("—");
                            let ref_str = props
                                .and_then(|p| p.get("referenced"))
                                .and_then(|u| u.get("value"))
                                .and_then(|v| v.as_str())
                                .unwrap_or("—");
                            Some(serde_json::json!({
                                "id": id,
                                "dataset": ds,
                                "name": s.get("snapshot_name").and_then(|v| v.as_str()).unwrap_or(""),
                                "creation": creation,
                                "used": used_str,
                                "referenced": ref_str,
                            }))
                        })
                        .collect()
                })
                .unwrap_or_default();
            list.sort_by(|a, b| {
                b["creation"]
                    .as_u64()
                    .unwrap_or(0)
                    .cmp(&a["creation"].as_u64().unwrap_or(0))
            });
            Ok(TrueNasResponse {
                ok: true,
                message: format!("Loaded {} ZFS snapshot(s).", list.len()),
                data: serde_json::json!({ "snapshots": list }),
            })
        }
        TrueNasAction::CreateSnapshot {
            dataset,
            name,
            recursive,
            ..
        } => {
            let ds = validate_zfs_dataset(&dataset)?;
            let sname = validate_zfs_snapname(&name)?;
            let res = tn_post_json(
                c,
                "/zfs/snapshot",
                &serde_json::json!({
                    "dataset": ds,
                    "name": sname,
                    "recursive": recursive,
                }),
                10000,
            )?;
            Ok(TrueNasResponse {
                ok: true,
                message: format!("Created ZFS snapshot '{ds}@{sname}'."),
                data: res,
            })
        }
        TrueNasAction::RollbackSnapshot {
            snapshot_id, force, ..
        } => {
            let sid = validate_zfs_snap_id(&snapshot_id)?;
            let res = tn_post_json(
                c,
                "/zfs/snapshot/rollback",
                &serde_json::json!({
                    "id": sid,
                    "options": { "force": force, "recursive": false }
                }),
                15000,
            )?;
            Ok(TrueNasResponse {
                ok: true,
                message: format!("Rolled back dataset to snapshot '{sid}'."),
                data: res,
            })
        }
        TrueNasAction::DeleteSnapshot { snapshot_id, .. } => {
            let sid = validate_zfs_snap_id(&snapshot_id)?;
            let enc = crate::proxmox::url_encode(sid);
            let res = tn_delete(c, &format!("/zfs/snapshot/id/{enc}"), 10000)?;
            Ok(TrueNasResponse {
                ok: true,
                message: format!("Deleted ZFS snapshot '{sid}'."),
                data: res,
            })
        }
        TrueNasAction::AppControl {
            app_name, command, ..
        } => {
            let app = validate_app_name(&app_name)?;
            let cmd = match command.trim().to_ascii_lowercase().as_str() {
                "start" => "start",
                "stop" => "stop",
                "redeploy" => "redeploy",
                "upgrade" => "upgrade",
                _ => return Err("App command must be start, stop, redeploy, or upgrade.".into()),
            };
            let res = match cmd {
                "start" | "stop" | "redeploy" => {
                    tn_post_json(c, &format!("/app/{cmd}"), &serde_json::json!(app), 15000)
                        .or_else(|_| {
                            tn_post_json(
                                c,
                                &format!("/app/{cmd}"),
                                &serde_json::json!({ "app_name": app }),
                                15000,
                            )
                        })?
                }
                "upgrade" => tn_post_json(
                    c,
                    "/app/upgrade",
                    &serde_json::json!({ "app_name": app }),
                    20000,
                )?,
                _ => unreachable!(),
            };
            Ok(TrueNasResponse {
                ok: true,
                message: format!("Sent '{cmd}' to TrueNAS app '{app}'."),
                data: res,
            })
        }
        TrueNasAction::ServiceControl {
            service, command, ..
        } => {
            let svc = validate_app_name(&service)?;
            let cmd = match command.trim().to_ascii_lowercase().as_str() {
                "start" => "start",
                "stop" => "stop",
                "restart" => "restart",
                _ => return Err("Service command must be start, stop, or restart.".into()),
            };
            let res = tn_post_json(
                c,
                &format!("/service/{cmd}"),
                &serde_json::json!({ "service": svc }),
                10000,
            )?;
            Ok(TrueNasResponse {
                ok: true,
                message: format!("Sent '{cmd}' to TrueNAS service '{svc}'."),
                data: res,
            })
        }
        TrueNasAction::DismissAlert { uuid, dismiss, .. } => {
            let clean = uuid.trim();
            if clean.is_empty() || clean.len() > 80 {
                return Err("Invalid alert UUID.".into());
            }
            let path = if dismiss {
                "/alert/dismiss"
            } else {
                "/alert/restore"
            };
            let res = tn_post_json(c, path, &serde_json::json!(clean), 6000)?;
            Ok(TrueNasResponse {
                ok: true,
                message: if dismiss {
                    "Dismissed TrueNAS alert.".into()
                } else {
                    "Restored TrueNAS alert.".into()
                },
                data: res,
            })
        }
        TrueNasAction::ListJobs { .. } => {
            let repl = tn_get(c, "/replication", 5000, 256 * 1024).unwrap_or(serde_json::json!([]));
            let cloud = tn_get(c, "/cloudsync", 5000, 256 * 1024).unwrap_or(serde_json::json!([]));
            let map_tasks = |raw: &serde_json::Value| -> Vec<serde_json::Value> {
                raw.as_array()
                    .map(|arr| {
                        arr.iter()
                            .map(|t| {
                                let state = t
                                    .get("state")
                                    .and_then(|s| s.get("state"))
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("IDLE");
                                serde_json::json!({
                                    "id": t.get("id").and_then(|v| v.as_u64()).unwrap_or(0),
                                    "name": t.get("name").or_else(|| t.get("description")).and_then(|v| v.as_str()).unwrap_or("Task"),
                                    "direction": t.get("direction").and_then(|v| v.as_str()).unwrap_or(""),
                                    "enabled": t.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false),
                                    "state": state,
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            };
            let replications = map_tasks(&repl);
            let cloudsyncs = map_tasks(&cloud);
            Ok(TrueNasResponse {
                ok: true,
                message: format!(
                    "Loaded {} replication & {} cloud-sync task(s).",
                    replications.len(),
                    cloudsyncs.len()
                ),
                data: serde_json::json!({
                    "replications": replications,
                    "cloudsyncs": cloudsyncs,
                }),
            })
        }
        TrueNasAction::RunReplication { task_id, .. } => {
            let res = tn_post_json(
                c,
                &format!("/replication/id/{task_id}/run"),
                &serde_json::json!({}),
                12000,
            )?;
            Ok(TrueNasResponse {
                ok: true,
                message: format!("Triggered replication task #{task_id}."),
                data: res,
            })
        }
        TrueNasAction::RunCloudSync { task_id, .. } => {
            let res = tn_post_json(
                c,
                &format!("/cloudsync/id/{task_id}/sync"),
                &serde_json::json!({}),
                12000,
            )?;
            Ok(TrueNasResponse {
                ok: true,
                message: format!("Triggered cloud-sync task #{task_id}."),
                data: res,
            })
        }
        TrueNasAction::SystemPower { command, .. } => {
            let cmd = match command.trim().to_ascii_lowercase().as_str() {
                "reboot" => "reboot",
                "shutdown" => "shutdown",
                _ => return Err("System power command must be 'reboot' or 'shutdown'.".into()),
            };
            let res = tn_post_json(
                c,
                &format!("/system/{cmd}"),
                &serde_json::json!({ "reason": "Requested from RustCoreWatch Homelab" }),
                10000,
            )?;
            Ok(TrueNasResponse {
                ok: true,
                message: format!("Sent host '{cmd}' command to TrueNAS server '{}'.", c.name),
                data: res,
            })
        }
    }
}

pub fn probe_summary(
    c: &ServerConnection,
) -> (bool, Option<u64>, String, Option<serde_json::Value>) {
    let url = tn_url(c, "/system/info");
    let auth = format!("Bearer {}", c.token);
    match secrets::http_request(
        "GET",
        &url,
        &[("Authorization", auth.as_str())],
        None,
        4500,
        true,
        128 * 1024,
    ) {
        Ok(resp) if resp.status == 200 => {
            let ms = resp.elapsed_ms;
            let sys = serde_json::from_slice::<serde_json::Value>(&resp.body).unwrap_or_default();
            let pools_raw = tn_get(c, "/pool", 4000, 256 * 1024).unwrap_or(serde_json::json!([]));
            let pools = parse_pools(&pools_raw);
            let healthy = pools
                .iter()
                .filter(|p| p["healthy"].as_bool().unwrap_or(false))
                .count();
            let ver = sys
                .get("version")
                .and_then(|v| v.as_str())
                .unwrap_or("TrueNAS");
            let up_h = sys
                .get("uptime_seconds")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0) as u64
                / 3600;
            let summary = format!(
                "TrueNAS OK ({ms} ms) · {ver} · {healthy}/{} pool(s) healthy · Up {up_h}h",
                pools.len()
            );
            let tel = serde_json::json!({
                "kind": "truenas",
                "version": ver,
                "healthyPools": healthy,
                "totalPools": pools.len(),
                "uptimeHours": up_h,
                "pools": pools,
            });
            (true, Some(ms), summary, Some(tel))
        }
        Ok(resp) if resp.status == 401 || resp.status == 403 => (
            false,
            Some(resp.elapsed_ms),
            format!("TrueNAS Auth Failed (HTTP {}) — check API key", resp.status),
            None,
        ),
        Ok(resp) => (
            false,
            Some(resp.elapsed_ms),
            format!("TrueNAS HTTP {}", resp.status),
            None,
        ),
        Err(e) => (false, None, format!("TrueNAS unreachable ({e})"), None),
    }
}

fn tn_url(c: &ServerConnection, api_path: &str) -> String {
    let scheme = if c.port == 80 { "http" } else { "https" };
    format!("{scheme}://{}:{}/api/v2.0{api_path}", c.host, c.port)
}

fn tn_get(
    c: &ServerConnection,
    api_path: &str,
    timeout_ms: i32,
    max_bytes: usize,
) -> Result<serde_json::Value, String> {
    let url = tn_url(c, api_path);
    let auth = format!("Bearer {}", c.token);
    let resp = secrets::http_request(
        "GET",
        &url,
        &[("Authorization", auth.as_str())],
        None,
        timeout_ms,
        true,
        max_bytes,
    )?;
    decode_tn_response("GET", api_path, &resp)
}

fn tn_post_json(
    c: &ServerConnection,
    api_path: &str,
    body: &serde_json::Value,
    timeout_ms: i32,
) -> Result<serde_json::Value, String> {
    let url = tn_url(c, api_path);
    let auth = format!("Bearer {}", c.token);
    let payload = serde_json::to_vec(body).map_err(|e| e.to_string())?;
    let resp = secrets::http_request(
        "POST",
        &url,
        &[
            ("Authorization", auth.as_str()),
            ("Content-Type", "application/json"),
        ],
        Some(&payload),
        timeout_ms,
        true,
        256 * 1024,
    )?;
    decode_tn_response("POST", api_path, &resp)
}

fn tn_delete(
    c: &ServerConnection,
    api_path: &str,
    timeout_ms: i32,
) -> Result<serde_json::Value, String> {
    let url = tn_url(c, api_path);
    let auth = format!("Bearer {}", c.token);
    let resp = secrets::http_request(
        "DELETE",
        &url,
        &[("Authorization", auth.as_str())],
        None,
        timeout_ms,
        true,
        128 * 1024,
    )?;
    decode_tn_response("DELETE", api_path, &resp)
}

fn decode_tn_response(
    method: &str,
    api_path: &str,
    resp: &secrets::HttpResponse,
) -> Result<serde_json::Value, String> {
    if !(200..300).contains(&resp.status) {
        let txt = String::from_utf8_lossy(&resp.body);
        let detail = serde_json::from_str::<serde_json::Value>(&txt)
            .ok()
            .and_then(|v| {
                v.get("message")
                    .and_then(|m| m.as_str())
                    .map(str::to_owned)
                    .or_else(|| v.get("detail").and_then(|m| m.as_str()).map(str::to_owned))
            })
            .unwrap_or_else(|| txt.chars().take(180).collect());
        let suffix = if detail.trim().is_empty() {
            String::new()
        } else {
            format!(" — {}", detail.trim())
        };
        if resp.status == 401 || resp.status == 403 {
            return Err(format!(
                "TrueNAS API HTTP {} ({method} {api_path}) — check Bearer API Key{suffix}",
                resp.status
            ));
        }
        return Err(format!(
            "TrueNAS API HTTP {} ({method} {api_path}){suffix}",
            resp.status
        ));
    }
    if resp.body.is_empty() {
        return Ok(serde_json::Value::Null);
    }
    serde_json::from_slice::<serde_json::Value>(&resp.body)
        .map_err(|e| format!("Invalid TrueNAS JSON for {api_path}: {e}"))
}

fn parse_pools(raw: &serde_json::Value) -> Vec<serde_json::Value> {
    raw.as_array()
        .map(|arr| {
            arr.iter()
                .map(|p| {
                    let size = p.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
                    let allocated = p.get("allocated").and_then(|v| v.as_u64()).unwrap_or(0);
                    let free = p.get("free").and_then(|v| v.as_u64()).unwrap_or(0);
                    let used_pct = if size > 0 {
                        ((allocated as f64 / size as f64) * 1000.0).round() / 10.0
                    } else {
                        0.0
                    };
                    let scan = p.get("scan");
                    let scan_state = scan
                        .and_then(|s| s.get("state"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let scan_pct = scan
                        .and_then(|s| s.get("percentage"))
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.0);
                    let scan_errors = scan
                        .and_then(|s| s.get("errors"))
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0);
                    serde_json::json!({
                        "id": p.get("id").and_then(|v| v.as_u64()).unwrap_or(0),
                        "name": p.get("name").and_then(|v| v.as_str()).unwrap_or("pool"),
                        "status": p.get("status").and_then(|v| v.as_str()).unwrap_or("UNKNOWN"),
                        "healthy": p.get("healthy").and_then(|v| v.as_bool()).unwrap_or(false),
                        "size": size,
                        "allocated": allocated,
                        "free": free,
                        "usedPct": used_pct,
                        "scanState": scan_state,
                        "scanPct": (scan_pct * 10.0).round() / 10.0,
                        "scanErrors": scan_errors,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn parse_alerts(raw: &serde_json::Value) -> Vec<serde_json::Value> {
    raw.as_array()
        .map(|arr| {
            arr.iter()
                .map(|a| {
                    serde_json::json!({
                        "uuid": a.get("uuid").and_then(|v| v.as_str()).unwrap_or(""),
                        "level": a.get("level").and_then(|v| v.as_str()).unwrap_or("INFO"),
                        "formatted": a.get("formatted").or_else(|| a.get("text")).and_then(|v| v.as_str()).unwrap_or(""),
                        "dismissed": a.get("dismissed").and_then(|v| v.as_bool()).unwrap_or(false),
                        "source": a.get("source").and_then(|v| v.as_str()).unwrap_or(""),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn parse_disks(raw: &serde_json::Value) -> Vec<serde_json::Value> {
    raw.as_array()
        .map(|arr| {
            arr.iter()
                .map(|d| {
                    serde_json::json!({
                        "name": d.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                        "model": d.get("model").and_then(|v| v.as_str()).unwrap_or(""),
                        "serial": d.get("serial").and_then(|v| v.as_str()).unwrap_or(""),
                        "size": d.get("size").and_then(|v| v.as_u64()).unwrap_or(0),
                        "type": d.get("type").and_then(|v| v.as_str()).unwrap_or(""),
                        "pool": d.get("pool").and_then(|v| v.as_str()).unwrap_or("—"),
                        "togglesmart": d.get("togglesmart").and_then(|v| v.as_bool()).unwrap_or(false),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn parse_shares(smb: &serde_json::Value, nfs: &serde_json::Value) -> Vec<serde_json::Value> {
    let mut out = Vec::new();
    if let Some(arr) = smb.as_array() {
        for s in arr {
            out.push(serde_json::json!({
                "kind": "SMB",
                "name": s.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                "path": s.get("path").and_then(|v| v.as_str()).unwrap_or(""),
                "enabled": s.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false),
                "comment": s.get("comment").and_then(|v| v.as_str()).unwrap_or(""),
            }));
        }
    }
    if let Some(arr) = nfs.as_array() {
        for s in arr {
            let path = s
                .get("path")
                .and_then(|v| v.as_str())
                .map(str::to_owned)
                .or_else(|| {
                    s.get("paths").and_then(|v| v.as_array()).map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
                })
                .unwrap_or_default();
            out.push(serde_json::json!({
                "kind": "NFS",
                "name": path.clone(),
                "path": path,
                "enabled": s.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false),
                "comment": s.get("comment").and_then(|v| v.as_str()).unwrap_or(""),
            }));
        }
    }
    out
}

fn parse_apps(raw: &serde_json::Value, backend: &str) -> Vec<serde_json::Value> {
    raw.as_array()
        .map(|arr| {
            arr.iter()
                .map(|a| {
                    let name = a.get("name").and_then(|v| v.as_str()).unwrap_or("");
                    let state = a
                        .get("state")
                        .or_else(|| a.get("status"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("STOPPED")
                        .to_ascii_uppercase();
                    let norm_state = if state == "ACTIVE" || state == "RUNNING" {
                        "RUNNING"
                    } else if state == "DEPLOYING" {
                        "DEPLOYING"
                    } else {
                        "STOPPED"
                    };
                    let version = a
                        .get("human_version")
                        .or_else(|| a.get("version"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let upgrade = a
                        .get("upgrade_available")
                        .or_else(|| a.get("update_available"))
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    let portal = a
                        .get("portals")
                        .and_then(|p| p.as_object())
                        .and_then(|m| m.values().next())
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    serde_json::json!({
                        "name": name,
                        "state": norm_state,
                        "version": version,
                        "upgradeAvailable": upgrade,
                        "portal": portal,
                        "backend": backend,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn parse_services(raw: &serde_json::Value) -> Vec<serde_json::Value> {
    raw.as_array()
        .map(|arr| {
            arr.iter()
                .map(|s| {
                    serde_json::json!({
                        "service": s.get("service").and_then(|v| v.as_str()).unwrap_or(""),
                        "state": s.get("state").and_then(|v| v.as_str()).unwrap_or("STOPPED"),
                        "enable": s.get("enable").and_then(|v| v.as_bool()).unwrap_or(false),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn prop_value(obj: &serde_json::Value, key: &str) -> String {
    obj.get(key)
        .and_then(|v| v.get("value"))
        .and_then(|v| v.as_str())
        .unwrap_or("—")
        .to_owned()
}

fn prop_raw(obj: &serde_json::Value, key: &str) -> u64 {
    obj.get(key)
        .and_then(|v| v.get("parsed"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0)
}

fn validate_zfs_dataset(ds: &str) -> Result<&str, String> {
    let clean = ds.trim();
    if clean.is_empty()
        || clean.len() > 160
        || clean.contains("..")
        || !clean
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.' | b':'))
    {
        return Err("Invalid ZFS dataset name.".into());
    }
    Ok(clean)
}

fn validate_zfs_snapname(name: &str) -> Result<&str, String> {
    let clean = name.trim();
    if clean.is_empty()
        || clean.len() > 80
        || !clean
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
    {
        return Err("Invalid ZFS snapshot name (use letters, digits, '-', '_', '.', ':').".into());
    }
    Ok(clean)
}

fn validate_zfs_snap_id(id: &str) -> Result<&str, String> {
    let clean = id.trim();
    let Some((ds, snap)) = clean.split_once('@') else {
        return Err("Snapshot ID must be in 'dataset@name' format.".into());
    };
    validate_zfs_dataset(ds)?;
    validate_zfs_snapname(snap)?;
    Ok(clean)
}

fn validate_app_name(name: &str) -> Result<&str, String> {
    let clean = name.trim();
    if clean.is_empty()
        || clean.len() > 80
        || !clean
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err("Invalid TrueNAS app or service name.".into());
    }
    Ok(clean)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_truenas_pools_apps_and_shares() {
        let pools = parse_pools(&serde_json::json!([{
            "id": 1, "name": "tank", "status": "ONLINE", "healthy": true,
            "size": 1000u64, "allocated": 400u64, "free": 600u64,
            "scan": { "state": "FINISHED", "percentage": 100.0, "errors": 0 }
        }]));
        assert_eq!(pools.len(), 1);
        assert_eq!(pools[0]["usedPct"], 40.0);
        assert_eq!(pools[0]["healthy"], true);

        let apps = parse_apps(
            &serde_json::json!([
                { "name": "plex", "state": "RUNNING", "human_version": "1.41", "upgrade_available": true },
                { "name": "immich", "status": "ACTIVE", "version": "1.120" }
            ]),
            "docker",
        );
        assert_eq!(apps[0]["state"], "RUNNING");
        assert_eq!(apps[0]["upgradeAvailable"], true);
        assert_eq!(apps[1]["state"], "RUNNING");

        let shares = parse_shares(
            &serde_json::json!([{ "name": "media", "path": "/mnt/tank/media", "enabled": true }]),
            &serde_json::json!([{ "paths": ["/mnt/tank/backups"], "enabled": true }]),
        );
        assert_eq!(shares.len(), 2);
        assert_eq!(shares[0]["kind"], "SMB");
        assert_eq!(shares[1]["kind"], "NFS");
    }

    #[test]
    fn validates_zfs_identifiers() {
        assert!(validate_zfs_snap_id("tank/media@pre-upgrade_1").is_ok());
        assert!(validate_zfs_snap_id("tank/media").is_err());
        assert!(validate_zfs_dataset("tank/../etc").is_err());
        assert!(validate_app_name("jellyfin-server").is_ok());
        assert!(validate_app_name("bad;cmd").is_err());
    }
}
