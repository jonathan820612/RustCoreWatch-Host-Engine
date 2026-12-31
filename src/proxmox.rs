use crate::{dashboard_actions, homelab::ProxmoxConnection, secrets};
use serde::{Deserialize, Serialize};
use std::process::Command;

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ProxmoxAction {
    Overview {
        id: String,
    },
    NextVmid {
        id: String,
    },
    GuestDetails {
        id: String,
        pve_node: String,
        guest_type: String,
        vmid: u32,
    },
    GuestPower {
        id: String,
        pve_node: String,
        guest_type: String,
        vmid: u32,
        command: String,
        #[serde(default)]
        todisk: bool,
    },
    BulkGuestPower {
        id: String,
        command: String,
        guests: Vec<ProxmoxGuestRef>,
    },
    UpdateGuestConfig {
        id: String,
        pve_node: String,
        guest_type: String,
        vmid: u32,
        cores: Option<u32>,
        memory_mib: Option<u64>,
        onboot: Option<bool>,
        protection: Option<bool>,
        tags: Option<String>,
        description: Option<String>,
    },
    SetCdromIso {
        id: String,
        pve_node: String,
        vmid: u32,
        device: String,
        iso_volid: Option<String>,
    },
    CreateSnapshot {
        id: String,
        pve_node: String,
        guest_type: String,
        vmid: u32,
        snapname: String,
        description: Option<String>,
        #[serde(default)]
        vmstate: bool,
    },
    RollbackSnapshot {
        id: String,
        pve_node: String,
        guest_type: String,
        vmid: u32,
        snapname: String,
    },
    DeleteSnapshot {
        id: String,
        pve_node: String,
        guest_type: String,
        vmid: u32,
        snapname: String,
    },
    BackupGuest {
        id: String,
        pve_node: String,
        vmid: u32,
        storage: String,
        mode: String,
        compress: String,
        notes: Option<String>,
    },
    CloneGuest {
        id: String,
        pve_node: String,
        guest_type: String,
        vmid: u32,
        newid: u32,
        name: String,
        #[serde(default = "default_true")]
        full: bool,
        target: Option<String>,
        storage: Option<String>,
        description: Option<String>,
    },
    MigrateGuest {
        id: String,
        pve_node: String,
        guest_type: String,
        vmid: u32,
        target: String,
        #[serde(default = "default_true")]
        online: bool,
    },
    StorageContent {
        id: String,
        pve_node: String,
        storage: String,
        content_filter: Option<String>,
    },
    TaskLog {
        id: String,
        pve_node: String,
        upid: String,
    },
    NodeStatus {
        id: String,
        pve_node: String,
    },
    NodePower {
        id: String,
        pve_node: String,
        command: String,
    },
    NodeWake {
        id: String,
        pve_node: String,
    },
    DiskSmart {
        id: String,
        pve_node: String,
        disk: String,
    },
    NodeServiceAction {
        id: String,
        pve_node: String,
        service: String,
        command: String,
    },
    NodeAptRefresh {
        id: String,
        pve_node: String,
    },
    NodeSyslog {
        id: String,
        pve_node: String,
        #[serde(default)]
        limit: Option<u32>,
    },
    OpenNodeShell {
        id: String,
        pve_node: String,
    },
    StopTask {
        id: String,
        pve_node: String,
        upid: String,
    },
    UnlockGuest {
        id: String,
        pve_node: String,
        guest_type: String,
        vmid: u32,
    },
    ResizeGuestDisk {
        id: String,
        pve_node: String,
        guest_type: String,
        vmid: u32,
        disk: String,
        size: String,
    },
    ConvertToTemplate {
        id: String,
        pve_node: String,
        guest_type: String,
        vmid: u32,
    },
    DeleteGuest {
        id: String,
        pve_node: String,
        guest_type: String,
        vmid: u32,
        #[serde(default)]
        purge: bool,
        #[serde(default)]
        destroy_unreferenced_disks: bool,
    },
    SetGuestFirewall {
        id: String,
        pve_node: String,
        guest_type: String,
        vmid: u32,
        enable: bool,
    },
    DownloadUrlToStorage {
        id: String,
        pve_node: String,
        storage: String,
        content: String,
        filename: String,
        url: String,
    },
    DeleteStorageContent {
        id: String,
        pve_node: String,
        storage: String,
        volid: String,
    },
    RestoreBackup {
        id: String,
        pve_node: String,
        storage: Option<String>,
        archive: String,
        vmid: u32,
        guest_type: String,
        #[serde(default)]
        force: bool,
    },
    OpenConsole {
        id: String,
        pve_node: String,
        guest_type: String,
        vmid: u32,
        name: Option<String>,
        #[serde(default)]
        xtermjs: bool,
    },
    LaunchGuestSsh {
        ip: String,
        username: Option<String>,
        port: Option<u16>,
    },
    LaunchGuestRdp {
        ip: String,
        port: Option<u16>,
    },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxmoxGuestRef {
    pub pve_node: String,
    pub guest_type: String,
    pub vmid: u32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxmoxResponse {
    pub ok: bool,
    pub message: String,
    pub data: serde_json::Value,
}

fn default_true() -> bool {
    true
}

impl ProxmoxAction {
    pub fn node_id(&self) -> Option<&str> {
        match self {
            Self::Overview { id }
            | Self::NextVmid { id }
            | Self::GuestDetails { id, .. }
            | Self::GuestPower { id, .. }
            | Self::BulkGuestPower { id, .. }
            | Self::UpdateGuestConfig { id, .. }
            | Self::SetCdromIso { id, .. }
            | Self::CreateSnapshot { id, .. }
            | Self::RollbackSnapshot { id, .. }
            | Self::DeleteSnapshot { id, .. }
            | Self::BackupGuest { id, .. }
            | Self::CloneGuest { id, .. }
            | Self::MigrateGuest { id, .. }
            | Self::StorageContent { id, .. }
            | Self::TaskLog { id, .. }
            | Self::NodeStatus { id, .. }
            | Self::NodePower { id, .. }
            | Self::NodeWake { id, .. }
            | Self::DiskSmart { id, .. }
            | Self::NodeServiceAction { id, .. }
            | Self::NodeAptRefresh { id, .. }
            | Self::NodeSyslog { id, .. }
            | Self::OpenNodeShell { id, .. }
            | Self::StopTask { id, .. }
            | Self::UnlockGuest { id, .. }
            | Self::ResizeGuestDisk { id, .. }
            | Self::ConvertToTemplate { id, .. }
            | Self::DeleteGuest { id, .. }
            | Self::SetGuestFirewall { id, .. }
            | Self::DownloadUrlToStorage { id, .. }
            | Self::DeleteStorageContent { id, .. }
            | Self::RestoreBackup { id, .. }
            | Self::OpenConsole { id, .. } => Some(id.as_str()),
            Self::LaunchGuestSsh { .. } | Self::LaunchGuestRdp { .. } => None,
        }
    }
}

pub fn execute(
    conn: Option<&ProxmoxConnection>,
    action: ProxmoxAction,
) -> Result<ProxmoxResponse, String> {
    match action {
        ProxmoxAction::LaunchGuestSsh { ip, username, port } => {
            let host = validate_host_or_ip(&ip)?;
            let target = match username.as_deref().map(str::trim).filter(|u| !u.is_empty()) {
                Some(user) => {
                    validate_safe_token(user, "SSH username")?;
                    format!("{user}@{host}")
                }
                None => host.to_owned(),
            };
            let port_num = port.unwrap_or(22);
            let port_str = port_num.to_string();
            if Command::new("wt.exe")
                .args(["ssh", "-p", &port_str, &target])
                .spawn()
                .is_ok()
            {
                return Ok(ProxmoxResponse {
                    ok: true,
                    message: format!("Launched SSH to {target}:{port_num} in Windows Terminal."),
                    data: serde_json::Value::Null,
                });
            }
            Command::new("cmd.exe")
                .args(["/C", "start", "ssh", "-p", &port_str, &target])
                .spawn()
                .map_err(|e| format!("Failed launching SSH: {e}"))?;
            Ok(ProxmoxResponse {
                ok: true,
                message: format!("Launched SSH to {target}:{port_num}."),
                data: serde_json::Value::Null,
            })
        }
        ProxmoxAction::LaunchGuestRdp { ip, port } => {
            let host = validate_host_or_ip(&ip)?;
            let arg = match port {
                Some(p) if p > 0 && p != 3389 => format!("/v:{host}:{p}"),
                _ => format!("/v:{host}"),
            };
            Command::new("mstsc.exe")
                .arg(&arg)
                .spawn()
                .map_err(|e| format!("Failed launching Remote Desktop (mstsc.exe): {e}"))?;
            Ok(ProxmoxResponse {
                ok: true,
                message: format!("Launched Remote Desktop to {host}."),
                data: serde_json::Value::Null,
            })
        }
        other => {
            let c = conn.ok_or("Proxmox VE server connection not found.")?;
            execute_api(c, other)
        }
    }
}

fn execute_api(c: &ProxmoxConnection, action: ProxmoxAction) -> Result<ProxmoxResponse, String> {
    match action {
        ProxmoxAction::Overview { .. } => {
            let resources = pve_get(c, "/cluster/resources", 7000, 1024 * 1024)?;
            let items = resources.as_array().map(Vec::as_slice).unwrap_or(&[]);
            let mut parsed = parse_overview_resources(items);

            let version = pve_get(c, "/version", 3500, 32 * 1024).ok();
            let cluster_status = pve_get(c, "/cluster/status", 3500, 64 * 1024).ok();
            let ha_status = pve_get(c, "/cluster/ha/status/current", 3500, 64 * 1024).ok();
            let tasks_val = pve_get(c, "/cluster/tasks", 5000, 512 * 1024).ok();

            // Best-effort hardware & MAC enrichment for up to 4 online nodes
            let mut discovered_mac: Option<String> = None;
            if let Some(nodes_arr) = parsed.get_mut("nodes").and_then(|v| v.as_array_mut()) {
                for node_obj in nodes_arr.iter_mut().take(4) {
                    if node_obj.get("status").and_then(|v| v.as_str()) != Some("online") {
                        continue;
                    }
                    let node_name = node_obj
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_owned();
                    if node_name.is_empty() {
                        continue;
                    }
                    if let Ok(st) = pve_get(c, &format!("/nodes/{node_name}/status"), 3500, 128 * 1024)
                        && let Some(m) = node_obj.as_object_mut()
                    {
                        if let Some(cpu) = st.get("cpuinfo") {
                            m.insert("cpuModel".into(), cpu.get("model").cloned().unwrap_or_default());
                            m.insert("sockets".into(), cpu.get("sockets").cloned().unwrap_or(serde_json::json!(1)));
                            m.insert("cpus".into(), cpu.get("cpus").cloned().unwrap_or(serde_json::json!(0)));
                            m.insert("mhz".into(), cpu.get("mhz").cloned().unwrap_or_default());
                        }
                        if let Some(kv) = st.get("kversion") {
                            m.insert("kversion".into(), kv.clone());
                        }
                        if let Some(pv) = st.get("pveversion") {
                            m.insert("pveversion".into(), pv.clone());
                        }
                        if let Some(bi) = st.get("boot-info") {
                            m.insert("bootMode".into(), bi.get("mode").cloned().unwrap_or_default());
                            m.insert("secureBoot".into(), bi.get("secureboot").cloned().unwrap_or(serde_json::json!(0)));
                        }
                        if let Some(la) = st.get("loadavg") {
                            m.insert("loadavg".into(), la.clone());
                        }
                        if let Some(w) = st.get("wait").and_then(|v| v.as_f64()) {
                            m.insert("ioWaitPct".into(), serde_json::json!(round1(w * 100.0)));
                        }
                        if let Some(ksm) = st.get("ksm").and_then(|v| v.get("shared")) {
                            m.insert("ksmSharedBytes".into(), ksm.clone());
                        }
                        if let Some(sw) = st.get("swap") {
                            m.insert("swapUsed".into(), sw.get("used").cloned().unwrap_or(serde_json::json!(0)));
                            m.insert("swapTotal".into(), sw.get("total").cloned().unwrap_or(serde_json::json!(0)));
                        }
                    }
                    if let Ok(cfg) =
                        pve_get(c, &format!("/nodes/{node_name}/config"), 2500, 32 * 1024)
                        && let Some(wol) = cfg.get("wakeonlan").and_then(|v| v.as_str())
                        && !wol.trim().is_empty()
                    {
                        let mac = wol.trim().to_owned();
                        if discovered_mac.is_none() {
                            discovered_mac = Some(mac.clone());
                        }
                        if let Some(m) = node_obj.as_object_mut() {
                            m.insert("wakeonlanMac".into(), serde_json::json!(mac));
                        }
                    }
                }
            }
            let mut tasks: Vec<serde_json::Value> = tasks_val
                .as_ref()
                .and_then(|v| v.as_array())
                .map(|arr| {
                    let mut list: Vec<serde_json::Value> = arr
                        .iter()
                        .map(|t| {
                            let status = t.get("status").and_then(|v| v.as_str()).unwrap_or("");
                            let endtime = t.get("endtime").and_then(|v| v.as_u64());
                            serde_json::json!({
                                "upid": t.get("upid").and_then(|v| v.as_str()).unwrap_or(""),
                                "node": t.get("node").and_then(|v| v.as_str()).unwrap_or(""),
                                "type": t.get("type").and_then(|v| v.as_str()).unwrap_or(""),
                                "id": t.get("id").and_then(|v| v.as_str()).unwrap_or(""),
                                "user": t.get("user").and_then(|v| v.as_str()).unwrap_or(""),
                                "starttime": t.get("starttime").and_then(|v| v.as_u64()).unwrap_or(0),
                                "endtime": endtime,
                                "status": if status.is_empty() && endtime.is_none() { "running" } else { status },
                                "running": endtime.is_none() && status.is_empty(),
                            })
                        })
                        .collect();
                    list.sort_by(|a, b| {
                        b.get("starttime")
                            .and_then(|v| v.as_u64())
                            .cmp(&a.get("starttime").and_then(|v| v.as_u64()))
                    });
                    list.truncate(50);
                    list
                })
                .unwrap_or_default();
            // Keep running tasks visible at top while preserving reverse-chronological order
            tasks.sort_by_key(|t| {
                (
                    !t.get("running").and_then(|v| v.as_bool()).unwrap_or(false),
                    std::cmp::Reverse(t.get("starttime").and_then(|v| v.as_u64()).unwrap_or(0)),
                )
            });

            if let Some(obj) = parsed.as_object_mut() {
                obj.insert(
                    "version".into(),
                    version.unwrap_or_else(|| serde_json::json!({})),
                );
                if let Some(cs) = cluster_status {
                    obj.insert("clusterStatus".into(), cs);
                }
                if let Some(ha) = ha_status {
                    obj.insert("haStatus".into(), ha);
                }
                if let Some(mac) = discovered_mac {
                    obj.insert("discoveredMac".into(), serde_json::json!(mac));
                }
                obj.insert("tasks".into(), serde_json::Value::Array(tasks));
                obj.insert("serverName".into(), serde_json::json!(c.name));
                obj.insert("host".into(), serde_json::json!(c.host));
                obj.insert("port".into(), serde_json::json!(c.port));
            }
            let running = parsed["runningGuests"].as_u64().unwrap_or(0);
            let total = parsed["totalGuests"].as_u64().unwrap_or(0);
            let tmpl = parsed["templateCount"].as_u64().unwrap_or(0);
            let node_cnt = parsed["nodes"].as_array().map_or(0, Vec::len);
            Ok(ProxmoxResponse {
                ok: true,
                message: format!(
                    "{}: {node_cnt} node(s) · {running}/{total} guests running · {tmpl} template(s)",
                    c.name
                ),
                data: parsed,
            })
        }
        ProxmoxAction::NextVmid { .. } => {
            let next = pve_get(c, "/cluster/nextid", 4000, 8 * 1024)?;
            let vmid = next
                .as_u64()
                .or_else(|| next.as_str().and_then(|s| s.parse::<u64>().ok()))
                .unwrap_or(100);
            Ok(ProxmoxResponse {
                ok: true,
                message: format!("Next available VMID: {vmid}"),
                data: serde_json::json!({ "nextid": vmid }),
            })
        }
        ProxmoxAction::GuestDetails {
            pve_node,
            guest_type,
            vmid,
            ..
        } => {
            let node = validate_ident(&pve_node, "node")?;
            let gtype = validate_guest_type(&guest_type)?;
            let status_path = format!("/nodes/{node}/{gtype}/{vmid}/status/current");
            let config_path = format!("/nodes/{node}/{gtype}/{vmid}/config");
            let snap_path = format!("/nodes/{node}/{gtype}/{vmid}/snapshot");

            let current = pve_get(c, &status_path, 5000, 128 * 1024)?;
            let config = pve_get(c, &config_path, 5000, 256 * 1024)?;
            let snaps_raw = pve_get(c, &snap_path, 5000, 256 * 1024)
                .ok()
                .and_then(|v| v.as_array().cloned())
                .unwrap_or_default();

            let is_running = current.get("status").and_then(|v| v.as_str()) == Some("running");
            let mut ips: Vec<serde_json::Value> = Vec::new();
            let mut os_info: Option<serde_json::Value> = None;
            let mut fs_info: Vec<serde_json::Value> = Vec::new();

            if gtype == "qemu" && is_running {
                let net_path = format!("/nodes/{node}/qemu/{vmid}/agent/network-get-interfaces");
                if let Ok(net_val) = pve_get(c, &net_path, 2500, 128 * 1024) {
                    ips = extract_agent_ips(&net_val);
                }
                let os_path = format!("/nodes/{node}/qemu/{vmid}/agent/get-osinfo");
                if let Ok(os_val) = pve_get(c, &os_path, 2500, 64 * 1024) {
                    os_info = os_val.get("result").cloned().or(Some(os_val));
                }
                let fs_path = format!("/nodes/{node}/qemu/{vmid}/agent/get-fsinfo");
                if let Ok(fs_val) = pve_get(c, &fs_path, 2500, 128 * 1024) {
                    fs_info = extract_agent_fsinfo(&fs_val);
                }
            } else if gtype == "lxc" && is_running {
                let net_path = format!("/nodes/{node}/lxc/{vmid}/interfaces");
                if let Ok(net_val) = pve_get(c, &net_path, 2500, 128 * 1024) {
                    ips = extract_lxc_ips(&net_val);
                }
            }

            let rrd = pve_get(
                c,
                &format!("/nodes/{node}/{gtype}/{vmid}/rrddata?timeframe=hour"),
                3500,
                256 * 1024,
            )
            .ok()
            .and_then(|v| v.as_array().cloned())
            .map(|mut arr| {
                if arr.len() > 60 {
                    let start = arr.len() - 60;
                    arr.drain(0..start);
                }
                arr
            })
            .unwrap_or_default();

            let fw_options = pve_get(
                c,
                &format!("/nodes/{node}/{gtype}/{vmid}/firewall/options"),
                2500,
                32 * 1024,
            )
            .ok()
            .unwrap_or_else(|| serde_json::json!({}));
            let fw_rules = pve_get(
                c,
                &format!("/nodes/{node}/{gtype}/{vmid}/firewall/rules"),
                2500,
                128 * 1024,
            )
            .ok()
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default();

            let parsed_cfg = parse_guest_config(&config);
            let snapshots: Vec<serde_json::Value> = snaps_raw
                .into_iter()
                .filter(|s| s.get("name").and_then(|v| v.as_str()) != Some("current"))
                .map(|s| {
                    serde_json::json!({
                        "name": s.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                        "description": s.get("description").and_then(|v| v.as_str()).unwrap_or(""),
                        "parent": s.get("parent").and_then(|v| v.as_str()).unwrap_or(""),
                        "snaptime": s.get("snaptime").and_then(|v| v.as_u64()).unwrap_or(0),
                        "vmstate": s.get("vmstate").and_then(|v| v.as_u64()).unwrap_or(0) == 1,
                    })
                })
                .collect();

            Ok(ProxmoxResponse {
                ok: true,
                message: format!("Loaded details for {gtype}/{vmid} on {node}."),
                data: serde_json::json!({
                    "vmid": vmid,
                    "guestType": gtype,
                    "node": node,
                    "current": current,
                    "config": parsed_cfg,
                    "rawConfig": config,
                    "ips": ips,
                    "osInfo": os_info,
                    "fsInfo": fs_info,
                    "rrd": rrd,
                    "firewall": {
                        "options": fw_options,
                        "rules": fw_rules,
                    },
                    "snapshots": snapshots,
                }),
            })
        }
        ProxmoxAction::GuestPower {
            pve_node,
            guest_type,
            vmid,
            command,
            todisk,
            ..
        } => {
            let node = validate_ident(&pve_node, "node")?;
            let gtype = validate_guest_type(&guest_type)?;
            let cmd = validate_power_command(gtype, &command)?;
            let path = format!("/nodes/{node}/{gtype}/{vmid}/status/{cmd}");
            let mut params: Vec<(&str, String)> = Vec::new();
            if cmd == "suspend" && gtype == "qemu" && todisk {
                params.push(("todisk", "1".into()));
            }
            let upid = pve_post_form(c, &path, &params, 8000)?;
            let label = if cmd == "suspend" && todisk {
                "hibernate"
            } else {
                cmd
            };
            Ok(ProxmoxResponse {
                ok: true,
                message: format!("Sent '{label}' to {gtype}/{vmid} on {node}."),
                data: serde_json::json!({ "upid": upid }),
            })
        }
        ProxmoxAction::BulkGuestPower {
            command, guests, ..
        } => {
            if guests.is_empty() {
                return Err("Select at least one VM or LXC container first.".into());
            }
            let mut ok_cnt = 0usize;
            let mut errs: Vec<String> = Vec::new();
            for g in &guests {
                let node = match validate_ident(&g.pve_node, "node") {
                    Ok(n) => n,
                    Err(e) => {
                        errs.push(format!("{}: {e}", g.vmid));
                        continue;
                    }
                };
                let gtype = match validate_guest_type(&g.guest_type) {
                    Ok(t) => t,
                    Err(e) => {
                        errs.push(format!("{}: {e}", g.vmid));
                        continue;
                    }
                };
                let cmd = match validate_power_command(gtype, &command) {
                    Ok(cm) => cm,
                    Err(e) => {
                        errs.push(format!("{}: {e}", g.vmid));
                        continue;
                    }
                };
                let path = format!("/nodes/{node}/{gtype}/{}/status/{cmd}", g.vmid);
                match pve_post_form(c, &path, &[], 6000) {
                    Ok(_) => ok_cnt += 1,
                    Err(e) => errs.push(format!("{gtype}/{}: {e}", g.vmid)),
                }
            }
            let msg = if errs.is_empty() {
                format!("Sent '{command}' to {ok_cnt} guest(s).")
            } else {
                format!(
                    "Sent '{command}' to {ok_cnt}/{} guest(s). Errors: {}",
                    guests.len(),
                    errs.join("; ")
                )
            };
            Ok(ProxmoxResponse {
                ok: errs.is_empty(),
                message: msg,
                data: serde_json::json!({ "succeeded": ok_cnt, "errors": errs }),
            })
        }
        ProxmoxAction::UpdateGuestConfig {
            pve_node,
            guest_type,
            vmid,
            cores,
            memory_mib,
            onboot,
            protection,
            tags,
            description,
            ..
        } => {
            let node = validate_ident(&pve_node, "node")?;
            let gtype = validate_guest_type(&guest_type)?;
            let mut params: Vec<(&str, String)> = Vec::new();
            let mut delete_keys: Vec<&str> = Vec::new();
            if let Some(v) = cores {
                if v == 0 || v > 256 {
                    return Err("CPU cores must be between 1 and 256.".into());
                }
                params.push(("cores", v.to_string()));
            }
            if let Some(m) = memory_mib {
                if !(64..=1_048_576).contains(&m) {
                    return Err("Memory must be between 64 MiB and 1,048,576 MiB.".into());
                }
                params.push(("memory", m.to_string()));
            }
            if let Some(ob) = onboot {
                params.push(("onboot", if ob { "1" } else { "0" }.into()));
            }
            if let Some(pr) = protection {
                params.push(("protection", if pr { "1" } else { "0" }.into()));
            }
            if let Some(t) = tags {
                let clean = t.trim();
                if clean.is_empty() {
                    delete_keys.push("tags");
                } else {
                    params.push(("tags", clean.to_owned()));
                }
            }
            if let Some(desc) = description {
                let clean = desc.trim();
                if clean.is_empty() {
                    delete_keys.push("description");
                } else {
                    params.push(("description", clean.to_owned()));
                }
            }
            if !delete_keys.is_empty() {
                params.push(("delete", delete_keys.join(",")));
            }
            if params.is_empty() {
                return Err("No configuration fields were changed.".into());
            }
            let path = format!("/nodes/{node}/{gtype}/{vmid}/config");
            let res = pve_put_form(c, &path, &params, 8000)?;
            Ok(ProxmoxResponse {
                ok: true,
                message: format!(
                    "Updated config for {gtype}/{vmid} (CPU/RAM changes apply after guest reboot if hotplug is disabled)."
                ),
                data: res,
            })
        }
        ProxmoxAction::SetCdromIso {
            pve_node,
            vmid,
            device,
            iso_volid,
            ..
        } => {
            let node = validate_ident(&pve_node, "node")?;
            let dev = validate_cdrom_device(&device)?;
            let val = match iso_volid
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(vol) => format!("{vol},media=cdrom"),
                None => "none,media=cdrom".into(),
            };
            let path = format!("/nodes/{node}/qemu/{vmid}/config");
            let res = pve_put_form(c, &path, &[(dev, val.clone())], 8000)?;
            let msg = if iso_volid.as_deref().is_some_and(|s| !s.trim().is_empty()) {
                format!("Mounted ISO on VM {vmid} ({dev}).")
            } else {
                format!("Ejected ISO from VM {vmid} ({dev}).")
            };
            Ok(ProxmoxResponse {
                ok: true,
                message: msg,
                data: res,
            })
        }
        ProxmoxAction::CreateSnapshot {
            pve_node,
            guest_type,
            vmid,
            snapname,
            description,
            vmstate,
            ..
        } => {
            let node = validate_ident(&pve_node, "node")?;
            let gtype = validate_guest_type(&guest_type)?;
            let sname = validate_snap_name(&snapname)?;
            let mut params = vec![("snapname", sname.to_owned())];
            if let Some(d) = description
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                params.push(("description", d.to_owned()));
            }
            if gtype == "qemu" && vmstate {
                params.push(("vmstate", "1".into()));
            }
            let path = format!("/nodes/{node}/{gtype}/{vmid}/snapshot");
            let upid = pve_post_form(c, &path, &params, 12000)?;
            Ok(ProxmoxResponse {
                ok: true,
                message: format!("Started snapshot '{sname}' for {gtype}/{vmid}."),
                data: serde_json::json!({ "upid": upid }),
            })
        }
        ProxmoxAction::RollbackSnapshot {
            pve_node,
            guest_type,
            vmid,
            snapname,
            ..
        } => {
            let node = validate_ident(&pve_node, "node")?;
            let gtype = validate_guest_type(&guest_type)?;
            let sname = validate_snap_name(&snapname)?;
            let path = format!("/nodes/{node}/{gtype}/{vmid}/snapshot/{sname}/rollback");
            let upid = pve_post_form(c, &path, &[], 12000)?;
            Ok(ProxmoxResponse {
                ok: true,
                message: format!("Rolling back {gtype}/{vmid} to snapshot '{sname}'."),
                data: serde_json::json!({ "upid": upid }),
            })
        }
        ProxmoxAction::DeleteSnapshot {
            pve_node,
            guest_type,
            vmid,
            snapname,
            ..
        } => {
            let node = validate_ident(&pve_node, "node")?;
            let gtype = validate_guest_type(&guest_type)?;
            let sname = validate_snap_name(&snapname)?;
            let path = format!("/nodes/{node}/{gtype}/{vmid}/snapshot/{sname}");
            let upid = pve_delete(c, &path, 12000)?;
            Ok(ProxmoxResponse {
                ok: true,
                message: format!("Deleting snapshot '{sname}' on {gtype}/{vmid}."),
                data: serde_json::json!({ "upid": upid }),
            })
        }
        ProxmoxAction::BackupGuest {
            pve_node,
            vmid,
            storage,
            mode,
            compress,
            notes,
            ..
        } => {
            let node = validate_ident(&pve_node, "node")?;
            let stor = validate_ident(&storage, "storage")?;
            let mode_clean = match mode.trim().to_ascii_lowercase().as_str() {
                "snapshot" | "suspend" | "stop" => mode.trim().to_ascii_lowercase(),
                _ => "snapshot".into(),
            };
            let comp_clean = match compress.trim().to_ascii_lowercase().as_str() {
                "zstd" | "gzip" | "lzo" | "0" => compress.trim().to_ascii_lowercase(),
                _ => "zstd".into(),
            };
            let mut params = vec![
                ("vmid", vmid.to_string()),
                ("storage", stor.to_owned()),
                ("mode", mode_clean),
                ("compress", comp_clean),
            ];
            if let Some(n) = notes.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                params.push(("notes-template", n.to_owned()));
            }
            let path = format!("/nodes/{node}/vzdump");
            let upid = pve_post_form(c, &path, &params, 12000)?;
            Ok(ProxmoxResponse {
                ok: true,
                message: format!("Started backup (vzdump) of guest {vmid} to storage '{stor}'."),
                data: serde_json::json!({ "upid": upid }),
            })
        }
        ProxmoxAction::CloneGuest {
            pve_node,
            guest_type,
            vmid,
            newid,
            name,
            full,
            target,
            storage,
            description,
            ..
        } => {
            let node = validate_ident(&pve_node, "node")?;
            let gtype = validate_guest_type(&guest_type)?;
            if !(100..=999_999_999).contains(&newid) {
                return Err("New VMID must be >= 100.".into());
            }
            let clean_name = name.trim();
            if clean_name.is_empty()
                || clean_name.len() > 63
                || !clean_name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'))
            {
                return Err("Guest name must use letters, digits, hyphens, or dots.".into());
            }
            let name_key = if gtype == "lxc" { "hostname" } else { "name" };
            let mut params = vec![
                ("newid", newid.to_string()),
                (name_key, clean_name.to_owned()),
                ("full", if full { "1" } else { "0" }.into()),
            ];
            if let Some(t) = target.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                params.push(("target", validate_ident(t, "target node")?.to_owned()));
            }
            if let Some(st) = storage.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                params.push(("storage", validate_ident(st, "storage")?.to_owned()));
            }
            if let Some(d) = description
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                params.push(("description", d.to_owned()));
            }
            let path = format!("/nodes/{node}/{gtype}/{vmid}/clone");
            let upid = pve_post_form(c, &path, &params, 15000)?;
            Ok(ProxmoxResponse {
                ok: true,
                message: format!("Started clone of {gtype}/{vmid} → {newid} ('{clean_name}')."),
                data: serde_json::json!({ "upid": upid }),
            })
        }
        ProxmoxAction::MigrateGuest {
            pve_node,
            guest_type,
            vmid,
            target,
            online,
            ..
        } => {
            let node = validate_ident(&pve_node, "node")?;
            let gtype = validate_guest_type(&guest_type)?;
            let tgt = validate_ident(&target, "target node")?;
            if node.eq_ignore_ascii_case(tgt) {
                return Err("Target node must be different from the current node.".into());
            }
            let mut params = vec![("target", tgt.to_owned())];
            if gtype == "qemu" && online {
                params.push(("online", "1".into()));
            } else if gtype == "lxc" && online {
                params.push(("restart", "1".into()));
            }
            let path = format!("/nodes/{node}/{gtype}/{vmid}/migrate");
            let upid = pve_post_form(c, &path, &params, 15000)?;
            Ok(ProxmoxResponse {
                ok: true,
                message: format!("Started migration of {gtype}/{vmid} from {node} → {tgt}."),
                data: serde_json::json!({ "upid": upid }),
            })
        }
        ProxmoxAction::StorageContent {
            pve_node,
            storage,
            content_filter,
            ..
        } => {
            let node = validate_ident(&pve_node, "node")?;
            let stor = validate_ident(&storage, "storage")?;
            let path = match content_filter
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(cf) => {
                    validate_ident(cf, "content filter")?;
                    format!("/nodes/{node}/storage/{stor}/content?content={cf}")
                }
                None => format!("/nodes/{node}/storage/{stor}/content"),
            };
            let items = pve_get(c, &path, 8000, 1024 * 1024)?;
            let list: Vec<serde_json::Value> = items
                .as_array()
                .map(|arr| {
                    let mut out: Vec<serde_json::Value> = arr
                        .iter()
                        .map(|v| {
                            serde_json::json!({
                                "volid": v.get("volid").and_then(|x| x.as_str()).unwrap_or(""),
                                "content": v.get("content").and_then(|x| x.as_str()).unwrap_or(""),
                                "format": v.get("format").and_then(|x| x.as_str()).unwrap_or(""),
                                "size": v.get("size").and_then(|x| x.as_u64()).unwrap_or(0),
                                "ctime": v.get("ctime").and_then(|x| x.as_u64()).unwrap_or(0),
                                "vmid": v.get("vmid").and_then(|x| x.as_u64()),
                                "notes": v.get("notes").and_then(|x| x.as_str()).unwrap_or(""),
                            })
                        })
                        .collect();
                    out.sort_by(|a, b| {
                        b.get("ctime")
                            .and_then(|x| x.as_u64())
                            .cmp(&a.get("ctime").and_then(|x| x.as_u64()))
                    });
                    out
                })
                .unwrap_or_default();
            Ok(ProxmoxResponse {
                ok: true,
                message: format!(
                    "Loaded {} item(s) from storage '{stor}' on {node}.",
                    list.len()
                ),
                data: serde_json::json!({ "node": node, "storage": stor, "items": list }),
            })
        }
        ProxmoxAction::TaskLog { pve_node, upid, .. } => {
            let node = validate_ident(&pve_node, "node")?;
            let clean_upid = upid.trim();
            if clean_upid.is_empty() || clean_upid.len() > 200 || clean_upid.contains('/') {
                return Err("Invalid Proxmox UPID.".into());
            }
            let enc_upid = url_encode(clean_upid);
            let status_path = format!("/nodes/{node}/tasks/{enc_upid}/status");
            let log_path = format!("/nodes/{node}/tasks/{enc_upid}/log?limit=250");
            let status = pve_get(c, &status_path, 5000, 64 * 1024)?;
            let log_arr = pve_get(c, &log_path, 5000, 256 * 1024)?;
            let lines: Vec<String> = log_arr
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|row| row.get("t").and_then(|v| v.as_str()).map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            Ok(ProxmoxResponse {
                ok: true,
                message: format!("Loaded {} log line(s) for task.", lines.len()),
                data: serde_json::json!({
                    "upid": clean_upid,
                    "node": node,
                    "status": status,
                    "lines": lines,
                }),
            })
        }
        ProxmoxAction::NodeStatus { pve_node, .. } => {
            let node = validate_ident(&pve_node, "node")?;
            let st = pve_get(c, &format!("/nodes/{node}/status"), 5000, 128 * 1024)?;
            let config = pve_get(c, &format!("/nodes/{node}/config"), 3500, 64 * 1024)
                .ok()
                .unwrap_or_else(|| serde_json::json!({}));
            let apt_updates = pve_get(c, &format!("/nodes/{node}/apt/update"), 4500, 512 * 1024)
                .ok()
                .and_then(|v| v.as_array().cloned());
            let pending_updates = apt_updates.as_ref().map(Vec::len);
            let disks = pve_get(c, &format!("/nodes/{node}/disks/list"), 4500, 256 * 1024)
                .ok()
                .and_then(|v| v.as_array().cloned())
                .unwrap_or_default();
            let zfs_pools = pve_get(c, &format!("/nodes/{node}/disks/zfs"), 4000, 128 * 1024)
                .ok()
                .and_then(|v| v.as_array().cloned())
                .unwrap_or_default();
            let pci_devices = pve_get(c, &format!("/nodes/{node}/hardware/pci"), 4500, 512 * 1024)
                .ok()
                .and_then(|v| v.as_array().cloned())
                .unwrap_or_default();
            let usb_devices = pve_get(c, &format!("/nodes/{node}/hardware/usb"), 3500, 128 * 1024)
                .ok()
                .and_then(|v| v.as_array().cloned())
                .unwrap_or_default();
            let network = pve_get(c, &format!("/nodes/{node}/network"), 4000, 256 * 1024)
                .ok()
                .and_then(|v| v.as_array().cloned())
                .unwrap_or_default();
            let services = pve_get(c, &format!("/nodes/{node}/services"), 4000, 128 * 1024)
                .ok()
                .and_then(|v| v.as_array().cloned())
                .unwrap_or_default();
            let certificates = pve_get(
                c,
                &format!("/nodes/{node}/certificates/info"),
                3500,
                128 * 1024,
            )
            .ok()
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default();
            let rrd = pve_get(
                c,
                &format!("/nodes/{node}/rrddata?timeframe=hour"),
                3500,
                256 * 1024,
            )
            .ok()
            .and_then(|v| v.as_array().cloned())
            .map(|mut arr| {
                if arr.len() > 60 {
                    let start = arr.len() - 60;
                    arr.drain(0..start);
                }
                arr
            })
            .unwrap_or_default();
            Ok(ProxmoxResponse {
                ok: true,
                message: format!("Loaded full host diagnostics for node '{node}'."),
                data: serde_json::json!({
                    "node": node,
                    "status": st,
                    "config": config,
                    "pendingUpdates": pending_updates,
                    "aptUpdates": apt_updates.unwrap_or_default(),
                    "disks": disks,
                    "zfsPools": zfs_pools,
                    "pciDevices": pci_devices,
                    "usbDevices": usb_devices,
                    "network": network,
                    "services": services,
                    "certificates": certificates,
                    "rrd": rrd,
                }),
            })
        }
        ProxmoxAction::NodePower {
            pve_node, command, ..
        } => {
            let node = validate_ident(&pve_node, "node")?;
            let cmd = match command.trim().to_ascii_lowercase().as_str() {
                "reboot" => "reboot",
                "shutdown" => "shutdown",
                _ => return Err("Node power command must be 'reboot' or 'shutdown'.".into()),
            };
            let path = format!("/nodes/{node}/status");
            let res = pve_post_form(c, &path, &[("command", cmd.into())], 8000)?;
            Ok(ProxmoxResponse {
                ok: true,
                message: format!("Sent host '{cmd}' command to Proxmox node '{node}'."),
                data: res,
            })
        }
        ProxmoxAction::NodeWake { pve_node, .. } => {
            let node = validate_ident(&pve_node, "node")?;
            let path = format!("/nodes/{node}/wakeonlan");
            let res = pve_post_form(c, &path, &[], 8000)?;
            Ok(ProxmoxResponse {
                ok: true,
                message: format!("Sent Proxmox cluster Wake-on-LAN to node '{node}'."),
                data: res,
            })
        }
        ProxmoxAction::DiskSmart { pve_node, disk, .. } => {
            let node = validate_ident(&pve_node, "node")?;
            let dev = validate_disk_path(&disk)?;
            let path = format!("/nodes/{node}/disks/smart?disk={}", url_encode(dev));
            let res = pve_get(c, &path, 6000, 128 * 1024)?;
            Ok(ProxmoxResponse {
                ok: true,
                message: format!("Loaded SMART health for {dev} on {node}."),
                data: serde_json::json!({ "node": node, "disk": dev, "smart": res }),
            })
        }
        ProxmoxAction::NodeServiceAction {
            pve_node,
            service,
            command,
            ..
        } => {
            let node = validate_ident(&pve_node, "node")?;
            let svc = validate_ident(&service, "service")?;
            let cmd = match command.trim().to_ascii_lowercase().as_str() {
                "start" => "start",
                "stop" => "stop",
                "restart" => "restart",
                "reload" => "reload",
                _ => {
                    return Err(
                        "Service command must be 'start', 'stop', 'restart', or 'reload'.".into(),
                    );
                }
            };
            let path = format!("/nodes/{node}/services/{svc}/{cmd}");
            let upid = pve_post_form(c, &path, &[], 10000)?;
            Ok(ProxmoxResponse {
                ok: true,
                message: format!("Sent '{cmd}' to service '{svc}' on {node}."),
                data: serde_json::json!({ "upid": upid }),
            })
        }
        ProxmoxAction::NodeAptRefresh { pve_node, .. } => {
            let node = validate_ident(&pve_node, "node")?;
            let upid = pve_post_form(c, &format!("/nodes/{node}/apt/update"), &[], 12000)?;
            Ok(ProxmoxResponse {
                ok: true,
                message: format!("Started APT package list refresh on node '{node}'."),
                data: serde_json::json!({ "upid": upid }),
            })
        }
        ProxmoxAction::NodeSyslog {
            pve_node, limit, ..
        } => {
            let node = validate_ident(&pve_node, "node")?;
            let lim = limit.unwrap_or(150).clamp(20, 500);
            let arr = pve_get(
                c,
                &format!("/nodes/{node}/syslog?limit={lim}"),
                6000,
                512 * 1024,
            )?;
            let lines: Vec<String> = arr
                .as_array()
                .map(|rows| {
                    rows.iter()
                        .filter_map(|r| r.get("t").and_then(|v| v.as_str()).map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            Ok(ProxmoxResponse {
                ok: true,
                message: format!("Loaded {} syslog line(s) from {node}.", lines.len()),
                data: serde_json::json!({ "node": node, "lines": lines }),
            })
        }
        ProxmoxAction::OpenNodeShell { pve_node, .. } => {
            let node = validate_ident(&pve_node, "node")?;
            let url = format!(
                "https://{}:{}/?console=shell&xtermjs=1&node={node}&resize=off",
                c.host, c.port
            );
            dashboard_actions::shell_open(&url, None, false)?;
            Ok(ProxmoxResponse {
                ok: true,
                message: format!("Opened xterm.js host shell for node '{node}' in browser."),
                data: serde_json::json!({ "url": url }),
            })
        }
        ProxmoxAction::StopTask { pve_node, upid, .. } => {
            let node = validate_ident(&pve_node, "node")?;
            let clean_upid = upid.trim();
            if clean_upid.is_empty() || clean_upid.len() > 200 || clean_upid.contains('/') {
                return Err("Invalid Proxmox UPID.".into());
            }
            let path = format!("/nodes/{node}/tasks/{}", url_encode(clean_upid));
            let res = pve_delete(c, &path, 8000)?;
            Ok(ProxmoxResponse {
                ok: true,
                message: format!("Requested stop for task on {node}."),
                data: res,
            })
        }
        ProxmoxAction::UnlockGuest {
            pve_node,
            guest_type,
            vmid,
            ..
        } => {
            let node = validate_ident(&pve_node, "node")?;
            let gtype = validate_guest_type(&guest_type)?;
            let path = format!("/nodes/{node}/{gtype}/{vmid}/config");
            let res = pve_put_form(
                c,
                &path,
                &[("delete", "lock".into()), ("skiplock", "1".into())],
                8000,
            )?;
            Ok(ProxmoxResponse {
                ok: true,
                message: format!("Unlocked {gtype}/{vmid} on {node}."),
                data: res,
            })
        }
        ProxmoxAction::ResizeGuestDisk {
            pve_node,
            guest_type,
            vmid,
            disk,
            size,
            ..
        } => {
            let node = validate_ident(&pve_node, "node")?;
            let gtype = validate_guest_type(&guest_type)?;
            let (d_clean, s_clean) = validate_disk_resize_args(&disk, &size)?;
            let path = format!("/nodes/{node}/{gtype}/{vmid}/resize");
            let res = pve_put_form(
                c,
                &path,
                &[("disk", d_clean.to_owned()), ("size", s_clean.to_owned())],
                12000,
            )?;
            Ok(ProxmoxResponse {
                ok: true,
                message: format!("Resized {d_clean} on {gtype}/{vmid} by {s_clean}."),
                data: res,
            })
        }
        ProxmoxAction::ConvertToTemplate {
            pve_node,
            guest_type,
            vmid,
            ..
        } => {
            let node = validate_ident(&pve_node, "node")?;
            let gtype = validate_guest_type(&guest_type)?;
            let path = format!("/nodes/{node}/{gtype}/{vmid}/template");
            let res = pve_post_form(c, &path, &[], 15000)?;
            Ok(ProxmoxResponse {
                ok: true,
                message: format!("Converted {gtype}/{vmid} on {node} to a template."),
                data: res,
            })
        }
        ProxmoxAction::DeleteGuest {
            pve_node,
            guest_type,
            vmid,
            purge,
            destroy_unreferenced_disks,
            ..
        } => {
            let node = validate_ident(&pve_node, "node")?;
            let gtype = validate_guest_type(&guest_type)?;
            let mut qs = vec![format!("purge={}", if purge { 1 } else { 0 })];
            if gtype == "qemu" {
                qs.push(format!(
                    "destroy-unreferenced-disks={}",
                    if destroy_unreferenced_disks { 1 } else { 0 }
                ));
            }
            let path = format!("/nodes/{node}/{gtype}/{vmid}?{}", qs.join("&"));
            let upid = pve_delete(c, &path, 15000)?;
            Ok(ProxmoxResponse {
                ok: true,
                message: format!("Started deletion of {gtype}/{vmid} on {node}."),
                data: serde_json::json!({ "upid": upid }),
            })
        }
        ProxmoxAction::SetGuestFirewall {
            pve_node,
            guest_type,
            vmid,
            enable,
            ..
        } => {
            let node = validate_ident(&pve_node, "node")?;
            let gtype = validate_guest_type(&guest_type)?;
            let path = format!("/nodes/{node}/{gtype}/{vmid}/firewall/options");
            let res = pve_put_form(
                c,
                &path,
                &[("enable", if enable { "1" } else { "0" }.into())],
                8000,
            )?;
            Ok(ProxmoxResponse {
                ok: true,
                message: format!(
                    "{} guest firewall on {gtype}/{vmid}.",
                    if enable { "Enabled" } else { "Disabled" }
                ),
                data: res,
            })
        }
        ProxmoxAction::DownloadUrlToStorage {
            pve_node,
            storage,
            content,
            filename,
            url,
            ..
        } => {
            let node = validate_ident(&pve_node, "node")?;
            let stor = validate_ident(&storage, "storage")?;
            let (cnt, fname, dl_url) = validate_download_url_args(&content, &filename, &url)?;
            let path = format!("/nodes/{node}/storage/{stor}/download-url");
            let upid = pve_post_form(
                c,
                &path,
                &[
                    ("content", cnt.to_owned()),
                    ("filename", fname.to_owned()),
                    ("url", dl_url.to_owned()),
                ],
                15000,
            )?;
            Ok(ProxmoxResponse {
                ok: true,
                message: format!("Started download of '{fname}' into '{stor}' on {node}."),
                data: serde_json::json!({ "upid": upid }),
            })
        }
        ProxmoxAction::DeleteStorageContent {
            pve_node,
            storage,
            volid,
            ..
        } => {
            let node = validate_ident(&pve_node, "node")?;
            let stor = validate_ident(&storage, "storage")?;
            let clean_vol = volid.trim();
            if clean_vol.is_empty() || clean_vol.len() > 260 || clean_vol.contains("..") {
                return Err("Invalid Proxmox storage volume ID.".into());
            }
            let path = format!(
                "/nodes/{node}/storage/{stor}/content/{}",
                url_encode(clean_vol)
            );
            let upid = pve_delete(c, &path, 12000)?;
            Ok(ProxmoxResponse {
                ok: true,
                message: format!("Deleting '{clean_vol}' from storage '{stor}'."),
                data: serde_json::json!({ "upid": upid }),
            })
        }
        ProxmoxAction::RestoreBackup {
            pve_node,
            storage,
            archive,
            vmid,
            guest_type,
            force,
            ..
        } => {
            let node = validate_ident(&pve_node, "node")?;
            let gtype = validate_guest_type(&guest_type)?;
            if !(100..=999_999_999).contains(&vmid) {
                return Err("Target VMID must be >= 100.".into());
            }
            let clean_arc = archive.trim();
            if clean_arc.is_empty() || clean_arc.contains("..") {
                return Err("Invalid backup archive volume ID.".into());
            }
            let (path, mut params) = if gtype == "lxc" {
                (
                    format!("/nodes/{node}/lxc"),
                    vec![
                        ("vmid", vmid.to_string()),
                        ("ostemplate", clean_arc.to_owned()),
                        ("restore", "1".into()),
                    ],
                )
            } else {
                (
                    format!("/nodes/{node}/qemu"),
                    vec![
                        ("vmid", vmid.to_string()),
                        ("archive", clean_arc.to_owned()),
                    ],
                )
            };
            if let Some(st) = storage.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                params.push(("storage", validate_ident(st, "storage")?.to_owned()));
            }
            if force {
                params.push(("force", "1".into()));
            }
            let upid = pve_post_form(c, &path, &params, 15000)?;
            Ok(ProxmoxResponse {
                ok: true,
                message: format!("Started restore of {gtype}/{vmid} from '{clean_arc}'."),
                data: serde_json::json!({ "upid": upid }),
            })
        }
        ProxmoxAction::OpenConsole {
            pve_node,
            guest_type,
            vmid,
            name,
            xtermjs,
            ..
        } => {
            let node = validate_ident(&pve_node, "node")?;
            let gtype = validate_guest_type(&guest_type)?;
            let console_kind = if gtype == "lxc" { "lxc" } else { "kvm" };
            let vmname = url_encode(name.as_deref().unwrap_or(&format!("guest-{vmid}")));
            let mode_param = if xtermjs { "xtermjs=1" } else { "novnc=1" };
            let url = format!(
                "https://{}:{}/?console={console_kind}&{mode_param}&vmid={vmid}&vmname={vmname}&node={node}&resize=off",
                c.host, c.port
            );
            dashboard_actions::shell_open(&url, None, false)?;
            Ok(ProxmoxResponse {
                ok: true,
                message: format!(
                    "Opened {} console for {gtype}/{vmid} in browser.",
                    if xtermjs { "xterm.js" } else { "noVNC" }
                ),
                data: serde_json::json!({ "url": url }),
            })
        }
        ProxmoxAction::LaunchGuestSsh { .. } | ProxmoxAction::LaunchGuestRdp { .. } => {
            unreachable!()
        }
    }
}

fn pve_url(c: &ProxmoxConnection, api_path: &str) -> String {
    format!("https://{}:{}/api2/json{api_path}", c.host, c.port)
}

fn pve_auth(c: &ProxmoxConnection) -> String {
    format!("PVEAPIToken={}", c.token)
}

fn pve_get(
    c: &ProxmoxConnection,
    api_path: &str,
    timeout_ms: i32,
    max_bytes: usize,
) -> Result<serde_json::Value, String> {
    let url = pve_url(c, api_path);
    let auth = pve_auth(c);
    let resp = secrets::http_request(
        "GET",
        &url,
        &[("Authorization", auth.as_str())],
        None,
        timeout_ms,
        true,
        max_bytes,
    )?;
    decode_pve_response("GET", api_path, &resp)
}

fn pve_post_form(
    c: &ProxmoxConnection,
    api_path: &str,
    params: &[(&str, String)],
    timeout_ms: i32,
) -> Result<serde_json::Value, String> {
    let url = pve_url(c, api_path);
    let auth = pve_auth(c);
    let encoded = encode_form(params);
    let resp = secrets::http_request(
        "POST",
        &url,
        &[
            ("Authorization", auth.as_str()),
            ("Content-Type", "application/x-www-form-urlencoded"),
        ],
        Some(encoded.as_bytes()),
        timeout_ms,
        true,
        128 * 1024,
    )?;
    decode_pve_response("POST", api_path, &resp)
}

fn pve_put_form(
    c: &ProxmoxConnection,
    api_path: &str,
    params: &[(&str, String)],
    timeout_ms: i32,
) -> Result<serde_json::Value, String> {
    let url = pve_url(c, api_path);
    let auth = pve_auth(c);
    let encoded = encode_form(params);
    let resp = secrets::http_request(
        "PUT",
        &url,
        &[
            ("Authorization", auth.as_str()),
            ("Content-Type", "application/x-www-form-urlencoded"),
        ],
        Some(encoded.as_bytes()),
        timeout_ms,
        true,
        128 * 1024,
    )?;
    decode_pve_response("PUT", api_path, &resp)
}

fn pve_delete(
    c: &ProxmoxConnection,
    api_path: &str,
    timeout_ms: i32,
) -> Result<serde_json::Value, String> {
    let url = pve_url(c, api_path);
    let auth = pve_auth(c);
    let resp = secrets::http_request(
        "DELETE",
        &url,
        &[("Authorization", auth.as_str())],
        None,
        timeout_ms,
        true,
        128 * 1024,
    )?;
    decode_pve_response("DELETE", api_path, &resp)
}

fn decode_pve_response(
    method: &str,
    api_path: &str,
    resp: &secrets::HttpResponse,
) -> Result<serde_json::Value, String> {
    if !(200..300).contains(&resp.status) {
        let body_snippet = String::from_utf8_lossy(&resp.body);
        let detail = serde_json::from_str::<serde_json::Value>(&body_snippet)
            .ok()
            .and_then(|v| {
                v.get("errors")
                    .map(|e| e.to_string())
                    .or_else(|| v.get("message").and_then(|m| m.as_str()).map(str::to_owned))
            })
            .unwrap_or_else(|| body_snippet.chars().take(180).collect());
        let suffix = if detail.trim().is_empty() {
            String::new()
        } else {
            format!(" — {}", detail.trim())
        };
        if resp.status == 401 || resp.status == 403 {
            return Err(format!(
                "Proxmox API HTTP {} ({method} {api_path}) — check API Token permissions{suffix}",
                resp.status
            ));
        }
        return Err(format!(
            "Proxmox API HTTP {} ({method} {api_path}){suffix}",
            resp.status
        ));
    }
    if resp.body.is_empty() {
        return Ok(serde_json::Value::Null);
    }
    let root: serde_json::Value = serde_json::from_slice(&resp.body)
        .map_err(|e| format!("Invalid Proxmox JSON response for {api_path}: {e}"))?;
    Ok(root.get("data").cloned().unwrap_or(serde_json::Value::Null))
}

fn encode_form(params: &[(&str, String)]) -> String {
    params
        .iter()
        .map(|(k, v)| format!("{}={}", url_encode(k), url_encode(v)))
        .collect::<Vec<_>>()
        .join("&")
}

pub(crate) fn url_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn validate_ident<'a>(ident: &'a str, field: &str) -> Result<&'a str, String> {
    let clean = ident.trim();
    if clean.is_empty()
        || clean.len() > 64
        || !clean
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err(format!("Invalid Proxmox {field} identifier."));
    }
    Ok(clean)
}

fn validate_guest_type(gtype: &str) -> Result<&'static str, String> {
    match gtype.trim().to_ascii_lowercase().as_str() {
        "qemu" => Ok("qemu"),
        "lxc" => Ok("lxc"),
        _ => Err("Unsupported Proxmox guest type (expected qemu or lxc).".into()),
    }
}

fn validate_power_command(gtype: &str, cmd: &str) -> Result<&'static str, String> {
    match (gtype, cmd.trim().to_ascii_lowercase().as_str()) {
        (_, "start") => Ok("start"),
        (_, "shutdown") => Ok("shutdown"),
        (_, "reboot") => Ok("reboot"),
        (_, "stop") => Ok("stop"),
        ("qemu", "reset") => Ok("reset"),
        ("qemu", "suspend") => Ok("suspend"),
        ("qemu", "resume") => Ok("resume"),
        ("lxc", "reset" | "suspend" | "resume") => Err(format!(
            "'{cmd}' is only supported on QEMU VMs (not LXC containers)."
        )),
        _ => Err(format!("Unsupported Proxmox power command '{cmd}'.")),
    }
}

fn validate_snap_name(name: &str) -> Result<&str, String> {
    let clean = name.trim();
    if clean.is_empty()
        || clean.len() > 40
        || !clean.as_bytes()[0].is_ascii_alphabetic()
        || !clean
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err(
            "Snapshot name must start with a letter and use only letters, digits, '-' or '_' (max 40 chars)."
                .into(),
        );
    }
    Ok(clean)
}

fn validate_cdrom_device(dev: &str) -> Result<&str, String> {
    let clean = dev.trim();
    if clean.len() >= 4
        && clean.len() <= 8
        && (clean.starts_with("ide") || clean.starts_with("sata") || clean.starts_with("scsi"))
        && clean.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        Ok(clean)
    } else {
        Err("Invalid CD/DVD device name (expected e.g. ide2, sata0, scsi1).".into())
    }
}

fn validate_host_or_ip(host: &str) -> Result<&str, String> {
    let clean = host.trim();
    if clean.is_empty()
        || clean.starts_with('-')
        || !clean
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b':' | b'-'))
    {
        return Err("Invalid guest IP or hostname.".into());
    }
    Ok(clean)
}

fn validate_safe_token(tok: &str, field: &str) -> Result<(), String> {
    if tok.len() > 64
        || !tok
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err(format!("Invalid {field}."));
    }
    Ok(())
}

fn validate_disk_path(disk: &str) -> Result<&str, String> {
    let clean = disk.trim();
    if !clean.starts_with("/dev/")
        || clean.len() > 64
        || clean.contains("..")
        || !clean
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_' | b'-'))
    {
        return Err("Invalid disk device path (expected e.g. /dev/nvme0n1 or /dev/sda).".into());
    }
    Ok(clean)
}

fn validate_disk_resize_args<'a>(disk: &'a str, size: &'a str) -> Result<(&'a str, &'a str), String> {
    let d = disk.trim();
    let valid_disk = d == "rootfs"
        || ["scsi", "virtio", "sata", "ide", "mp"].iter().any(|p| {
            d.strip_prefix(p)
                .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
        });
    if !valid_disk {
        return Err("Invalid guest disk name (expected scsi0, virtio0, sata0, ide0, rootfs, or mp0).".into());
    }
    let s = size.trim();
    let body = s.strip_prefix('+').unwrap_or(s);
    if body.is_empty() {
        return Err("Resize size is required (e.g. +10G).".into());
    }
    let (digits, unit) = if body
        .as_bytes()
        .last()
        .is_some_and(|b| matches!(b.to_ascii_uppercase(), b'K' | b'M' | b'G' | b'T'))
    {
        (&body[..body.len() - 1], Some(body.as_bytes()[body.len() - 1]))
    } else {
        (body, None)
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err("Size must be e.g. +10G, +500M, or +1T.".into());
    }
    let _ = unit;
    Ok((d, s))
}

fn validate_download_url_args<'a>(
    content: &'a str,
    filename: &'a str,
    url: &'a str,
) -> Result<(&'static str, &'a str, &'a str), String> {
    let cnt = match content.trim().to_ascii_lowercase().as_str() {
        "iso" => "iso",
        "vztmpl" => "vztmpl",
        _ => return Err("Content type must be 'iso' or 'vztmpl'.".into()),
    };
    let fname = filename.trim();
    if fname.is_empty()
        || fname.len() > 180
        || fname.contains('/')
        || fname.contains('\\')
        || fname.contains("..")
    {
        return Err("Invalid target filename.".into());
    }
    let u = url.trim();
    if !(u.starts_with("http://") || u.starts_with("https://"))
        || u.chars().any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return Err("Download URL must start with http:// or https://.".into());
    }
    Ok((cnt, fname, u))
}

fn parse_nic_spec(spec: &str) -> serde_json::Value {
    let mut model = String::new();
    let mut mac = String::new();
    let mut bridge = String::new();
    let mut tag = String::new();
    let mut firewall = false;
    let mut link_down = false;
    for part in spec.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if let Some((k, v)) = part.split_once('=') {
            match k {
                "virtio" | "e1000" | "e1000e" | "rtl8139" | "vmxnet3" | "model" => {
                    model = k.to_owned();
                    if k == "model" {
                        model = v.to_owned();
                    } else {
                        mac = v.to_owned();
                    }
                }
                "hwaddr" => mac = v.to_owned(),
                "bridge" => bridge = v.to_owned(),
                "tag" => tag = v.to_owned(),
                "firewall" => firewall = v == "1",
                "link_down" => link_down = v == "1",
                _ => {}
            }
        }
    }
    serde_json::json!({
        "model": model,
        "mac": mac,
        "bridge": bridge,
        "tag": tag,
        "firewall": firewall,
        "linkDown": link_down,
    })
}

fn extract_agent_fsinfo(val: &serde_json::Value) -> Vec<serde_json::Value> {
    let list = val
        .get("result")
        .and_then(|v| v.as_array())
        .or_else(|| val.as_array());
    let Some(arr) = list else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|item| {
            let total = item.get("total-bytes").and_then(|v| v.as_u64()).unwrap_or(0);
            if total == 0 {
                return None;
            }
            let used = item.get("used-bytes").and_then(|v| v.as_u64()).unwrap_or(0);
            let mount = item
                .get("mountpoint")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let fstype = item.get("type").and_then(|v| v.as_str()).unwrap_or("");
            Some(serde_json::json!({
                "name": name,
                "mountpoint": mount,
                "type": fstype,
                "usedBytes": used,
                "totalBytes": total,
                "usedPct": round1(pct(used as f64, total as f64)),
            }))
        })
        .collect()
}

fn parse_overview_resources(items: &[serde_json::Value]) -> serde_json::Value {
    let mut nodes: Vec<serde_json::Value> = Vec::new();
    let mut guests: Vec<serde_json::Value> = Vec::new();
    let mut storages: Vec<serde_json::Value> = Vec::new();

    let mut total_cpu_weighted = 0.0f64;
    let mut total_max_cpu = 0.0f64;
    let mut total_mem = 0u64;
    let mut total_max_mem = 0u64;
    let mut total_disk = 0u64;
    let mut total_max_disk = 0u64;
    let mut vm_count = 0u64;
    let mut lxc_count = 0u64;
    let mut template_count = 0u64;
    let mut running_guests = 0u64;

    for item in items {
        let kind = item.get("type").and_then(|v| v.as_str()).unwrap_or("");
        match kind {
            "node" => {
                let name = item.get("node").and_then(|v| v.as_str()).unwrap_or("pve");
                let status = item
                    .get("status")
                    .and_then(|v| v.as_str())
                    .unwrap_or("unknown");
                let cpu_frac = item.get("cpu").and_then(|v| v.as_f64()).unwrap_or(0.0);
                let max_cpu = item.get("maxcpu").and_then(|v| v.as_f64()).unwrap_or(0.0);
                let mem = item.get("mem").and_then(|v| v.as_u64()).unwrap_or(0);
                let max_mem = item.get("maxmem").and_then(|v| v.as_u64()).unwrap_or(0);
                let disk = item.get("disk").and_then(|v| v.as_u64()).unwrap_or(0);
                let max_disk = item.get("maxdisk").and_then(|v| v.as_u64()).unwrap_or(0);
                let uptime_sec = item.get("uptime").and_then(|v| v.as_u64()).unwrap_or(0);

                total_cpu_weighted += cpu_frac * max_cpu.max(1.0);
                total_max_cpu += max_cpu.max(1.0);
                total_mem = total_mem.saturating_add(mem);
                total_max_mem = total_max_mem.saturating_add(max_mem);
                total_disk = total_disk.saturating_add(disk);
                total_max_disk = total_max_disk.saturating_add(max_disk);

                let ram_pct = pct(mem as f64, max_mem as f64);
                let disk_pct = pct(disk as f64, max_disk as f64);
                nodes.push(serde_json::json!({
                    "name": name,
                    "status": status,
                    "cpuPct": round1(cpu_frac * 100.0),
                    "maxCpu": max_cpu,
                    "ramPct": round1(ram_pct),
                    "memGiB": round1(mem as f64 / 1_073_741_824.0),
                    "maxMemGiB": round1(max_mem as f64 / 1_073_741_824.0),
                    "diskPct": round1(disk_pct),
                    "diskGiB": round1(disk as f64 / 1_073_741_824.0),
                    "maxDiskGiB": round1(max_disk as f64 / 1_073_741_824.0),
                    "uptimeSec": uptime_sec,
                }));
            }
            "qemu" | "lxc" => {
                let is_template = item.get("template").and_then(|v| v.as_u64()).unwrap_or(0) == 1;
                let vmid = item.get("vmid").and_then(|v| v.as_u64()).unwrap_or(0);
                let name = item
                    .get("name")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .unwrap_or("guest");
                let node_name = item.get("node").and_then(|v| v.as_str()).unwrap_or("pve");
                let status = item
                    .get("status")
                    .and_then(|v| v.as_str())
                    .unwrap_or("stopped");
                let cpu_frac = item.get("cpu").and_then(|v| v.as_f64()).unwrap_or(0.0);
                let max_cpu = item.get("maxcpu").and_then(|v| v.as_u64()).unwrap_or(0);
                let mem = item.get("mem").and_then(|v| v.as_u64()).unwrap_or(0);
                let max_mem = item.get("maxmem").and_then(|v| v.as_u64()).unwrap_or(0);
                let max_disk = item.get("maxdisk").and_then(|v| v.as_u64()).unwrap_or(0);
                let disk_read = item.get("diskread").and_then(|v| v.as_u64()).unwrap_or(0);
                let disk_write = item.get("diskwrite").and_then(|v| v.as_u64()).unwrap_or(0);
                let net_in = item.get("netin").and_then(|v| v.as_u64()).unwrap_or(0);
                let net_out = item.get("netout").and_then(|v| v.as_u64()).unwrap_or(0);
                let uptime_sec = item.get("uptime").and_then(|v| v.as_u64()).unwrap_or(0);
                let tags = item.get("tags").and_then(|v| v.as_str()).unwrap_or("");
                let lock = item.get("lock").and_then(|v| v.as_str()).unwrap_or("");

                if is_template {
                    template_count += 1;
                } else {
                    if kind == "qemu" {
                        vm_count += 1;
                    } else {
                        lxc_count += 1;
                    }
                    if status == "running" {
                        running_guests += 1;
                    }
                }
                guests.push(serde_json::json!({
                    "vmid": vmid,
                    "name": name,
                    "guestType": kind,
                    "node": node_name,
                    "status": status,
                    "isTemplate": is_template,
                    "cpuPct": round1(cpu_frac * 100.0),
                    "maxCpu": max_cpu,
                    "ramPct": round1(pct(mem as f64, max_mem as f64)),
                    "memMiB": mem / 1_048_576,
                    "maxMemMiB": max_mem / 1_048_576,
                    "maxDiskGiB": round1(max_disk as f64 / 1_073_741_824.0),
                    "diskRead": disk_read,
                    "diskWrite": disk_write,
                    "netIn": net_in,
                    "netOut": net_out,
                    "uptimeSec": uptime_sec,
                    "tags": tags,
                    "lock": lock,
                }));
            }
            "storage" => {
                let storage = item
                    .get("storage")
                    .and_then(|v| v.as_str())
                    .unwrap_or("storage");
                let node_name = item.get("node").and_then(|v| v.as_str()).unwrap_or("pve");
                let status = item
                    .get("status")
                    .and_then(|v| v.as_str())
                    .unwrap_or("available");
                let disk = item.get("disk").and_then(|v| v.as_u64()).unwrap_or(0);
                let max_disk = item.get("maxdisk").and_then(|v| v.as_u64()).unwrap_or(0);
                let plugintype = item
                    .get("plugintype")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let content = item.get("content").and_then(|v| v.as_str()).unwrap_or("");
                storages.push(serde_json::json!({
                    "storage": storage,
                    "node": node_name,
                    "status": status,
                    "pluginType": plugintype,
                    "content": content,
                    "usedPct": round1(pct(disk as f64, max_disk as f64)),
                    "usedGiB": round1(disk as f64 / 1_073_741_824.0),
                    "maxGiB": round1(max_disk as f64 / 1_073_741_824.0),
                }));
            }
            _ => {}
        }
    }

    guests.sort_by_key(|g| {
        (
            g.get("isTemplate")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            g.get("status").and_then(|v| v.as_str()) != Some("running"),
            g.get("vmid").and_then(|v| v.as_u64()).unwrap_or(0),
        )
    });

    serde_json::json!({
        "kind": "proxmox",
        "cpuPct": round1(if total_max_cpu > 0.0 { (total_cpu_weighted / total_max_cpu) * 100.0 } else { 0.0 }),
        "ramPct": round1(pct(total_mem as f64, total_max_mem as f64)),
        "diskPct": round1(pct(total_disk as f64, total_max_disk as f64)),
        "vmCount": vm_count,
        "lxcCount": lxc_count,
        "templateCount": template_count,
        "runningGuests": running_guests,
        "totalGuests": vm_count + lxc_count,
        "nodes": nodes,
        "guests": guests,
        "storages": storages,
    })
}

fn parse_guest_config(cfg: &serde_json::Value) -> serde_json::Value {
    let obj = cfg.as_object();
    let get_str = |k: &str| {
        obj.and_then(|m| m.get(k))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_owned()
    };
    let get_u64 = |k: &str| {
        obj.and_then(|m| m.get(k)).and_then(|v| {
            v.as_u64()
                .or_else(|| v.as_str().and_then(|s| s.parse::<u64>().ok()))
        })
    };

    let mut disks: Vec<serde_json::Value> = Vec::new();
    let mut cdroms: Vec<serde_json::Value> = Vec::new();
    let mut nics: Vec<serde_json::Value> = Vec::new();

    if let Some(map) = obj {
        let mut keys: Vec<&String> = map.keys().collect();
        keys.sort();
        for k in keys {
            let val = map.get(k).and_then(|v| v.as_str()).unwrap_or("");
            if val.contains("media=cdrom") {
                let iso = val.split(',').next().unwrap_or("none");
                cdroms.push(serde_json::json!({
                    "device": k,
                    "iso": if iso == "none" { "" } else { iso },
                    "raw": val,
                }));
            } else if k.starts_with("scsi")
                || k.starts_with("virtio")
                || k.starts_with("sata")
                || k.starts_with("ide")
                || k == "rootfs"
                || k.starts_with("mp")
            {
                if k != "scsihw" {
                    disks.push(serde_json::json!({ "device": k, "spec": val }));
                }
            } else if k.starts_with("net") {
                let mut nic = parse_nic_spec(val);
                if let Some(m) = nic.as_object_mut() {
                    m.insert("device".into(), serde_json::json!(k));
                    m.insert("spec".into(), serde_json::json!(val));
                }
                nics.push(nic);
            }
        }
    }

    serde_json::json!({
        "cores": get_u64("cores").unwrap_or(1),
        "sockets": get_u64("sockets").unwrap_or(1),
        "memoryMiB": get_u64("memory").unwrap_or(0),
        "onboot": get_u64("onboot").unwrap_or(0) == 1,
        "protection": get_u64("protection").unwrap_or(0) == 1,
        "tags": get_str("tags"),
        "description": get_str("description"),
        "ostype": get_str("ostype"),
        "bios": get_str("bios"),
        "machine": get_str("machine"),
        "boot": get_str("boot"),
        "agent": get_str("agent"),
        "disks": disks,
        "cdroms": cdroms,
        "nics": nics,
    })
}

fn extract_agent_ips(val: &serde_json::Value) -> Vec<serde_json::Value> {
    let mut out = Vec::new();
    let ifaces = val
        .get("result")
        .and_then(|v| v.as_array())
        .or_else(|| val.as_array());
    let Some(list) = ifaces else {
        return out;
    };
    for iface in list {
        let name = iface.get("name").and_then(|v| v.as_str()).unwrap_or("");
        if name == "lo" || name.starts_with("Loopback") {
            continue;
        }
        let mac = iface
            .get("hardware-address")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if let Some(addrs) = iface.get("ip-addresses").and_then(|v| v.as_array()) {
            for a in addrs {
                let ip = a.get("ip-address").and_then(|v| v.as_str()).unwrap_or("");
                let kind = a
                    .get("ip-address-type")
                    .and_then(|v| v.as_str())
                    .unwrap_or("ipv4");
                if ip.is_empty()
                    || ip == "127.0.0.1"
                    || ip == "::1"
                    || ip.starts_with("fe80:")
                    || ip.starts_with("169.254.")
                {
                    continue;
                }
                out.push(serde_json::json!({
                    "iface": name,
                    "ip": ip,
                    "type": kind,
                    "mac": mac,
                }));
            }
        }
    }
    out
}

fn extract_lxc_ips(val: &serde_json::Value) -> Vec<serde_json::Value> {
    let mut out = Vec::new();
    let Some(list) = val.as_array() else {
        return out;
    };
    for iface in list {
        let name = iface.get("name").and_then(|v| v.as_str()).unwrap_or("");
        if name == "lo" {
            continue;
        }
        let mac = iface.get("hwaddr").and_then(|v| v.as_str()).unwrap_or("");
        for (key, kind) in [("inet", "ipv4"), ("inet6", "ipv6")] {
            if let Some(cidr) = iface.get(key).and_then(|v| v.as_str()) {
                let ip = cidr.split('/').next().unwrap_or("");
                if !ip.is_empty() && !ip.starts_with("fe80:") && ip != "127.0.0.1" {
                    out.push(serde_json::json!({
                        "iface": name,
                        "ip": ip,
                        "type": kind,
                        "mac": mac,
                    }));
                }
            }
        }
    }
    out
}

fn pct(part: f64, whole: f64) -> f64 {
    if whole > 0.0 {
        (part / whole) * 100.0
    } else {
        0.0
    }
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_form_and_validates_proxmox_identifiers() {
        assert_eq!(
            encode_form(&[
                ("snapname", "pre_upgrade".into()),
                ("description", "v1.2 + test".into())
            ]),
            "snapname=pre_upgrade&description=v1.2%20%2B%20test"
        );
        assert!(validate_snap_name("before_patch-1").is_ok());
        assert!(validate_snap_name("123bad").is_err());
        assert!(validate_snap_name("bad/name").is_err());
        assert!(validate_cdrom_device("ide2").is_ok());
        assert!(validate_cdrom_device("nvme0").is_err());
        assert!(validate_power_command("qemu", "suspend").is_ok());
        assert!(validate_power_command("lxc", "suspend").is_err());
    }

    #[test]
    fn parses_guest_config_and_agent_ips() {
        let cfg = serde_json::json!({
            "cores": 4,
            "memory": 8192,
            "onboot": 1,
            "protection": 0,
            "tags": "prod;linux",
            "ide2": "local:iso/ubuntu-24.04.iso,media=cdrom",
            "scsi0": "local-lvm:vm-100-disk-0,size=64G",
            "net0": "virtio=AA:BB:CC:DD:EE:FF,bridge=vmbr0"
        });
        let parsed = parse_guest_config(&cfg);
        assert_eq!(parsed["cores"], 4);
        assert_eq!(parsed["memoryMiB"], 8192);
        assert_eq!(parsed["onboot"], true);
        assert_eq!(parsed["cdroms"].as_array().unwrap().len(), 1);
        assert_eq!(parsed["cdroms"][0]["iso"], "local:iso/ubuntu-24.04.iso");
        assert_eq!(parsed["disks"].as_array().unwrap().len(), 1);
        assert_eq!(parsed["nics"].as_array().unwrap().len(), 1);

        let agent = serde_json::json!({
            "result": [
                { "name": "lo", "ip-addresses": [{ "ip-address": "127.0.0.1", "ip-address-type": "ipv4" }] },
                { "name": "eth0", "hardware-address": "aa:bb", "ip-addresses": [
                    { "ip-address": "192.168.1.44", "ip-address-type": "ipv4" },
                    { "ip-address": "fe80::1", "ip-address-type": "ipv6" }
                ]}
            ]
        });
        let ips = extract_agent_ips(&agent);
        assert_eq!(ips.len(), 1);
        assert_eq!(ips[0]["ip"], "192.168.1.44");
    }

    #[test]
    fn overview_keeps_templates_and_sorts_running_first() {
        let items = vec![
            serde_json::json!({ "type": "qemu", "vmid": 9000, "name": "debian-tmpl", "node": "pve1", "status": "stopped", "template": 1 }),
            serde_json::json!({ "type": "qemu", "vmid": 102, "name": "stopped-vm", "node": "pve1", "status": "stopped" }),
            serde_json::json!({ "type": "lxc", "vmid": 101, "name": "running-ct", "node": "pve1", "status": "running", "tags": "dns;lab" }),
        ];
        let ov = parse_overview_resources(&items);
        assert_eq!(ov["templateCount"], 1);
        assert_eq!(ov["totalGuests"], 2);
        assert_eq!(ov["runningGuests"], 1);
        let guests = ov["guests"].as_array().unwrap();
        assert_eq!(guests[0]["vmid"], 101);
        assert_eq!(guests[1]["vmid"], 102);
        assert_eq!(guests[2]["vmid"], 9000);
        assert_eq!(guests[2]["isTemplate"], true);
    }

    #[test]
    fn parses_nic_specs_validates_resize_download_and_fsinfo() {
        let nic = parse_nic_spec("virtio=AA:BB:CC:DD:EE:FF,bridge=vmbr0,tag=20,firewall=1");
        assert_eq!(nic["model"], "virtio");
        assert_eq!(nic["mac"], "AA:BB:CC:DD:EE:FF");
        assert_eq!(nic["bridge"], "vmbr0");
        assert_eq!(nic["tag"], "20");
        assert_eq!(nic["firewall"], true);

        let lxc_nic = parse_nic_spec("name=eth0,bridge=vmbr0,hwaddr=11:22:33:44:55:66");
        assert_eq!(lxc_nic["mac"], "11:22:33:44:55:66");
        assert_eq!(lxc_nic["bridge"], "vmbr0");

        assert!(validate_disk_resize_args("scsi0", "+10G").is_ok());
        assert!(validate_disk_resize_args("rootfs", "+512M").is_ok());
        assert!(validate_disk_resize_args("bad0", "+10G").is_err());
        assert!(validate_disk_resize_args("scsi0", "abc").is_err());

        assert!(validate_download_url_args("iso", "ubuntu.iso", "https://example.com/u.iso").is_ok());
        assert!(validate_download_url_args("backup", "u.iso", "https://example.com/u.iso").is_err());
        assert!(validate_download_url_args("iso", "../evil.iso", "https://example.com/u.iso").is_err());
        assert!(validate_download_url_args("iso", "u.iso", "ftp://example.com/u.iso").is_err());

        let fs = serde_json::json!({
            "result": [
                { "name": "/dev/sda1", "mountpoint": "/", "type": "ext4", "used-bytes": 10_000, "total-bytes": 40_000 },
                { "name": "tmp", "mountpoint": "/tmp", "type": "tmpfs", "used-bytes": 0, "total-bytes": 0 }
            ]
        });
        let parsed = extract_agent_fsinfo(&fs);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0]["mountpoint"], "/");
        assert_eq!(parsed[0]["usedPct"], 25.0);
    }
}
