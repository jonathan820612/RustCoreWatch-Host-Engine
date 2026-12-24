use crate::{dashboard_actions, network, secrets, ssh_certs};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    net::{IpAddr, TcpStream, ToSocketAddrs},
    path::{Path, PathBuf},
    process::Command,
    sync::Mutex,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const HOMELAB_FILE: &str = "homelab-nodes.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HomelabNode {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub protocol: String, // agent | tcp | ssh | http | https | rdp | icmp | winrm
    pub role: String,
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default)]
    pub has_token: bool,
    pub online: Option<bool>,
    pub latency_ms: Option<u64>,
    pub last_checked_ms: Option<u64>,
    pub detail: Option<String>,
    #[serde(default)]
    pub agent_telemetry: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HomelabAction {
    SaveNode {
        node: Box<HomelabNode>,
    },
    DeleteNode {
        id: String,
    },
    ProbeAll,
    ProbeOne {
        id: String,
    },
    ImportSshConfig,
    LaunchSsh {
        id: String,
    },
    LaunchRdp {
        id: String,
    },
    OpenWeb {
        id: String,
    },
    ProxmoxGuestControl {
        id: String,
        pve_node: String,
        guest_type: String,
        vmid: u32,
        command: String,
    },
}

#[derive(Debug, Clone)]
pub struct ProxmoxConnection {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub token: String,
}

#[derive(Debug, Clone)]
pub struct ServerConnection {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub token: String,
}

type ProbeOutcome = (String, bool, Option<u64>, String, Option<serde_json::Value>);

pub struct HomelabManager {
    file: Option<PathBuf>,
    nodes: Mutex<Vec<HomelabNode>>,
}

impl HomelabManager {
    pub fn open(dir: Option<&Path>) -> Self {
        let file = dir.map(|d| d.join(HOMELAB_FILE));
        let nodes = file
            .as_ref()
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|raw| serde_json::from_str::<Vec<HomelabNode>>(&raw).ok())
            .unwrap_or_default();
        Self {
            file,
            nodes: Mutex::new(nodes),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<HomelabNode>> {
        self.nodes.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn list(&self) -> Vec<HomelabNode> {
        sanitize_for_ui(&self.lock())
    }

    pub fn proxmox_connection(&self, id: &str) -> Result<ProxmoxConnection, String> {
        let target = self
            .lock()
            .iter()
            .find(|n| n.id == id)
            .cloned()
            .ok_or("Proxmox VE server entry not found.")?;
        if target.protocol != "proxmox" {
            return Err("Selected homelab node is not configured as a Proxmox VE server.".into());
        }
        let host = validate_host(&target.host)?.to_owned();
        let port = if target.port > 0 { target.port } else { 8006 };
        let raw_tok = decrypt_node_token(&target).ok_or(
            "Add a Proxmox API Token (user@pam!tokenid=secret) to this Proxmox VE node to manage VMs & LXCs.",
        )?;
        Ok(ProxmoxConnection {
            name: target.name,
            host,
            port,
            token: normalize_pve_token(&raw_tok).to_owned(),
        })
    }

    pub fn server_connection(
        &self,
        id: &str,
        expected_protocol: &str,
        default_port: u16,
        label: &str,
    ) -> Result<ServerConnection, String> {
        let target = self
            .lock()
            .iter()
            .find(|n| n.id == id)
            .cloned()
            .ok_or_else(|| format!("{label} server entry not found."))?;
        if target.protocol != expected_protocol {
            return Err(format!(
                "Selected homelab node is not configured as a {label} server."
            ));
        }
        let host = validate_host(&target.host)?.to_owned();
        let port = if target.port > 0 {
            target.port
        } else {
            default_port
        };
        let raw_tok = decrypt_node_token(&target).ok_or_else(|| {
            format!("Add a {label} API Token/Key to this node before managing it.")
        })?;
        Ok(ServerConnection {
            name: target.name,
            host,
            port,
            token: raw_tok,
        })
    }

    fn persist(&self, list: &[HomelabNode]) {
        if let Some(path) = &self.file {
            secrets::write_json_atomic(path, list);
        }
    }

    pub fn execute(&self, action: HomelabAction) -> Result<(Vec<HomelabNode>, String), String> {
        match action {
            HomelabAction::SaveNode { mut node } => {
                if node.name.trim().is_empty() || node.host.trim().is_empty() {
                    return Err("Node name and host/IP are required.".into());
                }
                if node.id.trim().is_empty() {
                    node.id = format!("node-{}", now_ms());
                }
                node.name = node.name.trim().to_owned();
                node.host = node.host.trim().to_owned();
                node.protocol = node.protocol.trim().to_ascii_lowercase();
                if node.port == 0 {
                    node.port = match node.protocol.as_str() {
                        "agent" => 9177,
                        "proxmox" => 8006,
                        "truenas" => 443,
                        "homeassistant" => 8123,
                        "http" => 80,
                        "https" => 443,
                        "rdp" => 3389,
                        "winrm" => 5985,
                        "icmp" => 0,
                        _ => 22,
                    };
                }
                let mut guard = self.lock();
                let mut saved_node = (*node).clone();
                if let Some(raw_tok) = saved_node.token.take().map(|t| t.trim().to_owned())
                    && !raw_tok.is_empty()
                {
                    saved_node.token = Some(secrets::protect_secret(&raw_tok)?);
                } else if let Some(existing) = guard.iter().find(|n| n.id == saved_node.id) {
                    saved_node.token = existing.token.clone();
                }
                saved_node.has_token = saved_node.token.is_some();
                if let Some(existing) = guard.iter_mut().find(|n| n.id == saved_node.id) {
                    *existing = saved_node.clone();
                } else {
                    guard.push(saved_node.clone());
                }
                self.persist(&guard);
                Ok((
                    sanitize_for_ui(&guard),
                    format!("Saved homelab node '{}'.", saved_node.name),
                ))
            }
            HomelabAction::DeleteNode { id } => {
                let mut guard = self.lock();
                let before = guard.len();
                guard.retain(|n| n.id != id);
                if guard.len() == before {
                    return Err("Node not found.".into());
                }
                self.persist(&guard);
                Ok((sanitize_for_ui(&guard), "Removed homelab node.".into()))
            }
            HomelabAction::ImportSshConfig => {
                let ssh_hosts = ssh_certs::list_hosts();
                let mut guard = self.lock();
                let mut added = 0usize;
                for h in ssh_hosts {
                    if h.host_name.is_empty() {
                        continue;
                    }
                    if guard
                        .iter()
                        .any(|n| n.host.eq_ignore_ascii_case(&h.host_name) && n.port == h.port)
                    {
                        continue;
                    }
                    guard.push(HomelabNode {
                        id: format!("ssh-{}", h.alias),
                        name: h.alias,
                        host: h.host_name,
                        port: h.port,
                        protocol: "ssh".into(),
                        role: "SSH Host".into(),
                        token: None,
                        has_token: false,
                        online: None,
                        latency_ms: None,
                        last_checked_ms: None,
                        detail: None,
                        agent_telemetry: None,
                    });
                    added += 1;
                }
                self.persist(&guard);
                Ok((
                    sanitize_for_ui(&guard),
                    format!("Imported {added} host(s) from ~/.ssh/config."),
                ))
            }
            HomelabAction::ProbeOne { id } => {
                let target = self
                    .lock()
                    .iter()
                    .find(|n| n.id == id)
                    .cloned()
                    .ok_or("Node not found.")?;
                let (online, latency_ms, detail, agent_tel) = probe_node(&target);
                let ts = now_ms();
                let mut guard = self.lock();
                if let Some(n) = guard.iter_mut().find(|n| n.id == id) {
                    n.online = Some(online);
                    n.latency_ms = latency_ms;
                    n.last_checked_ms = Some(ts);
                    n.detail = Some(detail.clone());
                    n.agent_telemetry = agent_tel;
                }
                self.persist(&guard);
                Ok((
                    sanitize_for_ui(&guard),
                    format!("{}: {detail}", target.name),
                ))
            }
            HomelabAction::ProbeAll => {
                let snapshot = self.list();
                // Parallel concurrent probing across all homelab & fleet agent nodes!
                let results: Vec<ProbeOutcome> = thread::scope(|s| {
                    let handles: Vec<_> = snapshot
                        .into_iter()
                        .map(|n| {
                            s.spawn(move || {
                                let (ok, ms, msg, tel) = probe_node(&n);
                                (n.id, ok, ms, msg, tel)
                            })
                        })
                        .collect();
                    handles.into_iter().filter_map(|h| h.join().ok()).collect()
                });
                let ts = now_ms();
                let online_count = results.iter().filter(|r| r.1).count();
                let total = results.len();
                let mut guard = self.lock();
                for (id, ok, ms, msg, tel) in results {
                    if let Some(n) = guard.iter_mut().find(|n| n.id == id) {
                        n.online = Some(ok);
                        n.latency_ms = ms;
                        n.last_checked_ms = Some(ts);
                        n.detail = Some(msg);
                        n.agent_telemetry = tel;
                    }
                }
                self.persist(&guard);
                Ok((
                    sanitize_for_ui(&guard),
                    format!("Probed {total} node(s) in parallel: {online_count} online."),
                ))
            }
            HomelabAction::LaunchSsh { id } => {
                let node = self
                    .lock()
                    .iter()
                    .find(|n| n.id == id)
                    .cloned()
                    .ok_or("Node not found.")?;
                let host = validate_host(&node.host)?;
                let port = if node.port == 0 { 22 } else { node.port };
                let port_str = port.to_string();
                if Command::new("wt.exe")
                    .args(["ssh", "-p", &port_str, host])
                    .spawn()
                    .is_ok()
                {
                    return Ok((
                        self.list(),
                        format!("Launched SSH to {host}:{port} in Windows Terminal."),
                    ));
                }
                Command::new("cmd.exe")
                    .args(["/C", "start", "ssh", "-p", &port_str, host])
                    .spawn()
                    .map_err(|e| format!("Failed launching SSH: {e}"))?;
                Ok((self.list(), format!("Launched SSH to {host}:{port}.")))
            }
            HomelabAction::LaunchRdp { id } => {
                let node = self
                    .lock()
                    .iter()
                    .find(|n| n.id == id)
                    .cloned()
                    .ok_or("Node not found.")?;
                let host = validate_host(&node.host)?;
                let target = if node.port > 0 && node.port != 3389 {
                    format!("/v:{host}:{}", node.port)
                } else {
                    format!("/v:{host}")
                };
                Command::new("mstsc.exe")
                    .arg(&target)
                    .spawn()
                    .map_err(|e| format!("Failed launching Remote Desktop (mstsc.exe): {e}"))?;
                Ok((self.list(), format!("Launched Remote Desktop to {host}.")))
            }
            HomelabAction::OpenWeb { id } => {
                let node = self
                    .lock()
                    .iter()
                    .find(|n| n.id == id)
                    .cloned()
                    .ok_or("Node not found.")?;
                let host = validate_host(&node.host)?;
                let scheme = if node.protocol == "https"
                    || node.protocol == "proxmox"
                    || (node.protocol == "truenas" && node.port != 80)
                    || node.port == 443
                    || node.port == 8443
                    || node.port == 8006
                {
                    "https"
                } else {
                    "http"
                };
                let url = if (scheme == "http" && (node.port == 80 || node.port == 0))
                    || (scheme == "https" && (node.port == 443 || node.port == 0))
                {
                    format!("{scheme}://{host}")
                } else {
                    format!("{scheme}://{host}:{}", node.port)
                };
                dashboard_actions::shell_open(&url, None, false)?;
                Ok((self.list(), format!("Opened {url}.")))
            }
            HomelabAction::ProxmoxGuestControl {
                id,
                pve_node,
                guest_type,
                vmid,
                command,
            } => {
                let target = self
                    .lock()
                    .iter()
                    .find(|n| n.id == id)
                    .cloned()
                    .ok_or("Node not found.")?;
                if target.protocol != "proxmox" {
                    return Err("Guest control is only available on Proxmox VE nodes.".into());
                }
                let host = validate_host(&target.host)?;
                let pve_node = validate_pve_ident(&pve_node)?;
                let guest_type = match guest_type.trim().to_ascii_lowercase().as_str() {
                    "qemu" => "qemu",
                    "lxc" => "lxc",
                    _ => {
                        return Err("Unsupported Proxmox guest type (expected qemu or lxc).".into());
                    }
                };
                let cmd = match command.trim().to_ascii_lowercase().as_str() {
                    "start" => "start",
                    "shutdown" => "shutdown",
                    "reboot" => "reboot",
                    "stop" => "stop",
                    _ => return Err("Unsupported Proxmox power command.".into()),
                };
                let raw_tok = decrypt_node_token(&target).ok_or(
                    "Add a Proxmox API Token (user@pam!tokenid=secret) to control guests.",
                )?;
                let auth_val = format!("PVEAPIToken={}", normalize_pve_token(&raw_tok));
                let port = if target.port > 0 { target.port } else { 8006 };
                let url = format!(
                    "https://{host}:{port}/api2/json/nodes/{pve_node}/{guest_type}/{vmid}/status/{cmd}"
                );
                let resp = secrets::http_request(
                    "POST",
                    &url,
                    &[
                        ("Authorization", auth_val.as_str()),
                        ("Content-Type", "application/x-www-form-urlencoded"),
                    ],
                    Some(&[]),
                    5000,
                    true,
                    32 * 1024,
                )?;
                if !(200..300).contains(&resp.status) {
                    return Err(format!(
                        "Proxmox API returned HTTP {} for {guest_type}/{vmid} {cmd}.",
                        resp.status
                    ));
                }
                thread::sleep(Duration::from_millis(900));
                let (online, latency_ms, detail, agent_tel) = probe_node(&target);
                let ts = now_ms();
                let mut guard = self.lock();
                if let Some(n) = guard.iter_mut().find(|n| n.id == id) {
                    n.online = Some(online);
                    n.latency_ms = latency_ms;
                    n.last_checked_ms = Some(ts);
                    n.detail = Some(detail);
                    n.agent_telemetry = agent_tel;
                }
                self.persist(&guard);
                Ok((
                    sanitize_for_ui(&guard),
                    format!("Sent '{cmd}' to {guest_type}/{vmid} on {pve_node}."),
                ))
            }
        }
    }
}

fn sanitize_for_ui(list: &[HomelabNode]) -> Vec<HomelabNode> {
    list.iter()
        .map(|n| {
            let mut copy = n.clone();
            copy.has_token = copy.token.as_deref().is_some_and(|t| !t.trim().is_empty());
            copy.token = None;
            copy
        })
        .collect()
}

fn decrypt_node_token(node: &HomelabNode) -> Option<String> {
    node.token
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .and_then(|stored| secrets::unprotect_secret(stored).ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

fn normalize_pve_token(raw: &str) -> &str {
    let trimmed = raw.trim();
    trimmed
        .strip_prefix("PVEAPIToken=")
        .or_else(|| trimmed.strip_prefix("PVEAPIToken "))
        .map(str::trim)
        .unwrap_or(trimmed)
}

fn validate_pve_ident(ident: &str) -> Result<&str, String> {
    let clean = ident.trim();
    if clean.is_empty()
        || clean.len() > 64
        || !clean
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err("Invalid Proxmox node identifier.".into());
    }
    Ok(clean)
}

fn validate_host(host: &str) -> Result<&str, String> {
    let h = host.trim();
    if h.is_empty()
        || h.starts_with('-')
        || h.chars().any(|c| {
            c.is_whitespace()
                || c.is_control()
                || matches!(
                    c,
                    '&' | '|'
                        | ';'
                        | '"'
                        | '\''
                        | '`'
                        | '$'
                        | '^'
                        | '<'
                        | '>'
                        | '('
                        | ')'
                        | '!'
                        | '\\'
                        | '/'
                )
        })
    {
        return Err("Host contains unsupported characters.".into());
    }
    Ok(h)
}

fn probe_node(node: &HomelabNode) -> (bool, Option<u64>, String, Option<serde_json::Value>) {
    match node.protocol.as_str() {
        "agent" => {
            let port = if node.port > 0 { node.port } else { 9177 };
            let url = format!("http://{}:{port}/telemetry", node.host);
            let mut hdrs: Vec<(String, String)> = Vec::new();
            if let Some(tok) = decrypt_node_token(node) {
                hdrs.push(("Authorization".into(), format!("Bearer {tok}")));
            }
            let hdr_refs: Vec<(&str, &str)> =
                hdrs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
            match secrets::http_request("GET", &url, &hdr_refs, None, 3500, true, 64 * 1024) {
                Ok(resp) if resp.status == 200 => {
                    let ms = resp.elapsed_ms;
                    if let Ok(json) = serde_json::from_slice::<serde_json::Value>(&resp.body) {
                        let cpu = json.get("cpuPct").and_then(|v| v.as_f64()).unwrap_or(0.0);
                        let ram = json.get("ramPct").and_then(|v| v.as_f64()).unwrap_or(0.0);
                        let os = json.get("os").and_then(|v| v.as_str()).unwrap_or("Host");
                        let up_h =
                            json.get("uptimeSec").and_then(|v| v.as_u64()).unwrap_or(0) / 3600;
                        let summary = format!(
                            "Agent OK ({ms} ms) · CPU {cpu:.0}% · RAM {ram:.0}% · {os} · Up {up_h}h"
                        );
                        (true, Some(ms), summary, Some(json))
                    } else {
                        (true, Some(ms), format!("Agent HTTP 200 ({ms} ms)"), None)
                    }
                }
                Ok(resp) => (
                    false,
                    Some(resp.elapsed_ms),
                    format!("Agent HTTP {}", resp.status),
                    None,
                ),
                Err(e) => (false, None, format!("Agent unreachable ({e})"), None),
            }
        }
        "proxmox" => probe_proxmox(node),
        "truenas" => {
            let port = if node.port > 0 { node.port } else { 443 };
            let Some(tok) = decrypt_node_token(node) else {
                let scheme = if port == 80 { "http" } else { "https" };
                let url = format!("{scheme}://{}:{port}/api/v2.0/core/ping", node.host);
                return match secrets::http_request("GET", &url, &[], None, 3500, true, 16 * 1024) {
                    Ok(resp) => (
                        resp.status < 500,
                        Some(resp.elapsed_ms),
                        format!(
                            "TrueNAS HTTP {} ({} ms) — add API Key for ZFS & App control",
                            resp.status, resp.elapsed_ms
                        ),
                        None,
                    ),
                    Err(e) => (false, None, format!("TrueNAS unreachable ({e})"), None),
                };
            };
            let conn = ServerConnection {
                name: node.name.clone(),
                host: node.host.clone(),
                port,
                token: tok,
            };
            crate::truenas::probe_summary(&conn)
        }
        "homeassistant" => {
            let port = if node.port > 0 { node.port } else { 8123 };
            let Some(tok) = decrypt_node_token(node) else {
                let scheme = if port == 443 || port == 8443 {
                    "https"
                } else {
                    "http"
                };
                let url = format!("{scheme}://{}:{port}/", node.host);
                return match secrets::http_request("GET", &url, &[], None, 3500, true, 16 * 1024) {
                    Ok(resp) => (
                        resp.status < 500,
                        Some(resp.elapsed_ms),
                        format!(
                            "Home Assistant HTTP {} ({} ms) — add Long-Lived Access Token",
                            resp.status, resp.elapsed_ms
                        ),
                        None,
                    ),
                    Err(e) => (
                        false,
                        None,
                        format!("Home Assistant unreachable ({e})"),
                        None,
                    ),
                };
            };
            let conn = ServerConnection {
                name: node.name.clone(),
                host: node.host.clone(),
                port,
                token: tok,
            };
            crate::home_assistant::probe_summary(&conn)
        }
        "http" | "https" => {
            let port = if node.port > 0 {
                node.port
            } else if node.protocol == "https" {
                443
            } else {
                80
            };
            let url = format!("{}://{}:{port}/", node.protocol, node.host);
            match secrets::http_request("GET", &url, &[], None, 3500, true, 16 * 1024) {
                Ok(resp) => {
                    let ms = resp.elapsed_ms;
                    let ok = resp.status < 500;
                    (
                        ok,
                        Some(ms),
                        format!("HTTP {} ({ms} ms)", resp.status),
                        None,
                    )
                }
                Err(e) => (false, None, format!("HTTP error ({e})"), None),
            }
        }
        "icmp" => {
            let Ok(addrs) = (node.host.as_str(), 0u16).to_socket_addrs() else {
                return (false, None, "DNS lookup failed".into(), None);
            };
            let Some(ipv4) = addrs.into_iter().find_map(|a| match a.ip() {
                IpAddr::V4(ip) => Some(ip),
                IpAddr::V6(_) => None,
            }) else {
                return (false, None, "No IPv4 address for ICMP".into(), None);
            };
            match network::ping(ipv4, 2) {
                Ok(replies) => {
                    if let Some(ms) = replies
                        .iter()
                        .find_map(|r| (r.status == 0).then_some(r.ms).flatten())
                    {
                        (
                            true,
                            Some(u64::from(ms)),
                            format!("ICMP Reply ({ms} ms)"),
                            None,
                        )
                    } else {
                        (false, None, "ICMP Timeout".into(), None)
                    }
                }
                Err(e) => (false, None, format!("ICMP error: {e}"), None),
            }
        }
        _ => {
            let port = if node.port > 0 { node.port } else { 22 };
            let (ok, ms, msg) = probe_tcp(&node.host, port);
            (ok, ms, msg, None)
        }
    }
}

fn probe_tcp(host: &str, port: u16) -> (bool, Option<u64>, String) {
    let target = format!("{host}:{port}");
    let Ok(mut addrs) = target.to_socket_addrs() else {
        return (false, None, "DNS lookup failed".into());
    };
    let Some(addr) = addrs.next() else {
        return (false, None, "No IP address".into());
    };
    let start = Instant::now();
    match TcpStream::connect_timeout(&addr, Duration::from_secs(2)) {
        Ok(_) => {
            let ms = start.elapsed().as_millis() as u64;
            (true, Some(ms), format!("Online TCP:{port} ({ms} ms)"))
        }
        Err(e) => (false, None, format!("Unreachable ({})", e.kind())),
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn probe_proxmox(node: &HomelabNode) -> (bool, Option<u64>, String, Option<serde_json::Value>) {
    let port = if node.port > 0 { node.port } else { 8006 };
    let Some(raw_tok) = decrypt_node_token(node) else {
        let ver_url = format!("https://{}:{port}/api2/json/version", node.host);
        return match secrets::http_request("GET", &ver_url, &[], None, 3500, true, 32 * 1024) {
            Ok(resp) => {
                let ms = resp.elapsed_ms;
                let ok = resp.status < 500;
                (
                    ok,
                    Some(ms),
                    format!(
                        "Proxmox HTTPS {} ({ms} ms) — add API Token (user@pam!id=secret) for cluster & VM control",
                        resp.status
                    ),
                    None,
                )
            }
            Err(e) => (false, None, format!("Proxmox unreachable ({e})"), None),
        };
    };

    let auth_val = format!("PVEAPIToken={}", normalize_pve_token(&raw_tok));
    let url = format!("https://{}:{port}/api2/json/cluster/resources", node.host);
    match secrets::http_request(
        "GET",
        &url,
        &[("Authorization", auth_val.as_str())],
        None,
        5000,
        true,
        512 * 1024,
    ) {
        Ok(resp) if resp.status == 200 => {
            let ms = resp.elapsed_ms;
            let Ok(root) = serde_json::from_slice::<serde_json::Value>(&resp.body) else {
                return (
                    true,
                    Some(ms),
                    format!("Proxmox HTTP 200 ({ms} ms) — invalid JSON payload"),
                    None,
                );
            };
            let items = root
                .get("data")
                .and_then(|v| v.as_array())
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let tel = parse_proxmox_resources(items);
            let cpu = tel.get("cpuPct").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let ram = tel.get("ramPct").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let running = tel
                .get("runningGuests")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            let total = tel.get("totalGuests").and_then(|v| v.as_u64()).unwrap_or(0);
            let node_cnt = tel
                .get("nodes")
                .and_then(|v| v.as_array())
                .map_or(0, Vec::len);
            let summary = format!(
                "Proxmox OK ({ms} ms) · {node_cnt} node(s) · {running}/{total} guests · CPU {cpu:.0}% · RAM {ram:.0}%"
            );
            (true, Some(ms), summary, Some(tel))
        }
        Ok(resp) if resp.status == 401 || resp.status == 403 => (
            false,
            Some(resp.elapsed_ms),
            format!(
                "Proxmox Auth Failed (HTTP {}) — check API token",
                resp.status
            ),
            None,
        ),
        Ok(resp) => (
            false,
            Some(resp.elapsed_ms),
            format!("Proxmox HTTP {}", resp.status),
            None,
        ),
        Err(e) => (false, None, format!("Proxmox unreachable ({e})"), None),
    }
}

fn parse_proxmox_resources(items: &[serde_json::Value]) -> serde_json::Value {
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

                let ram_pct = if max_mem > 0 {
                    (mem as f64 / max_mem as f64) * 100.0
                } else {
                    0.0
                };
                let disk_pct = if max_disk > 0 {
                    (disk as f64 / max_disk as f64) * 100.0
                } else {
                    0.0
                };
                nodes.push(serde_json::json!({
                    "name": name,
                    "status": status,
                    "cpuPct": (cpu_frac * 100.0 * 10.0).round() / 10.0,
                    "maxCpu": max_cpu,
                    "ramPct": (ram_pct * 10.0).round() / 10.0,
                    "memGiB": ((mem as f64 / 1_073_741_824.0) * 10.0).round() / 10.0,
                    "maxMemGiB": ((max_mem as f64 / 1_073_741_824.0) * 10.0).round() / 10.0,
                    "diskPct": (disk_pct * 10.0).round() / 10.0,
                    "uptimeSec": uptime_sec,
                }));
            }
            "qemu" | "lxc" => {
                if item.get("template").and_then(|v| v.as_u64()).unwrap_or(0) == 1 {
                    continue;
                }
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
                let mem = item.get("mem").and_then(|v| v.as_u64()).unwrap_or(0);
                let max_mem = item.get("maxmem").and_then(|v| v.as_u64()).unwrap_or(0);
                let uptime_sec = item.get("uptime").and_then(|v| v.as_u64()).unwrap_or(0);

                if kind == "qemu" {
                    vm_count += 1;
                } else {
                    lxc_count += 1;
                }
                if status == "running" {
                    running_guests += 1;
                }
                let ram_pct = if max_mem > 0 {
                    (mem as f64 / max_mem as f64) * 100.0
                } else {
                    0.0
                };
                guests.push(serde_json::json!({
                    "vmid": vmid,
                    "name": name,
                    "guestType": kind,
                    "node": node_name,
                    "status": status,
                    "cpuPct": (cpu_frac * 100.0 * 10.0).round() / 10.0,
                    "ramPct": (ram_pct * 10.0).round() / 10.0,
                    "memMiB": mem / 1_048_576,
                    "maxMemMiB": max_mem / 1_048_576,
                    "uptimeSec": uptime_sec,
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
                let used_pct = if max_disk > 0 {
                    (disk as f64 / max_disk as f64) * 100.0
                } else {
                    0.0
                };
                storages.push(serde_json::json!({
                    "storage": storage,
                    "node": node_name,
                    "status": status,
                    "usedPct": (used_pct * 10.0).round() / 10.0,
                    "usedGiB": ((disk as f64 / 1_073_741_824.0) * 10.0).round() / 10.0,
                    "maxGiB": ((max_disk as f64 / 1_073_741_824.0) * 10.0).round() / 10.0,
                }));
            }
            _ => {}
        }
    }

    guests.sort_by_key(|g| {
        (
            g.get("status").and_then(|v| v.as_str()) != Some("running"),
            g.get("vmid").and_then(|v| v.as_u64()).unwrap_or(0),
        )
    });

    let cpu_pct = if total_max_cpu > 0.0 {
        (total_cpu_weighted / total_max_cpu) * 100.0
    } else {
        0.0
    };
    let ram_pct = if total_max_mem > 0 {
        (total_mem as f64 / total_max_mem as f64) * 100.0
    } else {
        0.0
    };
    let disk_pct = if total_max_disk > 0 {
        (total_disk as f64 / total_max_disk as f64) * 100.0
    } else {
        0.0
    };

    serde_json::json!({
        "kind": "proxmox",
        "cpuPct": (cpu_pct * 10.0).round() / 10.0,
        "ramPct": (ram_pct * 10.0).round() / 10.0,
        "diskPct": (disk_pct * 10.0).round() / 10.0,
        "vmCount": vm_count,
        "lxcCount": lxc_count,
        "runningGuests": running_guests,
        "totalGuests": vm_count + lxc_count,
        "nodes": nodes,
        "guests": guests,
        "storages": storages,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_proxmox_cluster_resources_and_sorts_running_first() {
        let items = vec![
            serde_json::json!({
                "type": "node", "node": "pve1", "status": "online",
                "cpu": 0.25, "maxcpu": 16.0,
                "mem": 17_179_869_184u64, "maxmem": 68_719_476_736u64,
                "disk": 107_374_182_400u64, "maxdisk": 1_073_741_824_000u64,
                "uptime": 86_400u64
            }),
            serde_json::json!({
                "type": "qemu", "vmid": 100, "name": "win11-vm", "node": "pve1",
                "status": "stopped", "cpu": 0.0, "mem": 0u64, "maxmem": 8_589_934_592u64
            }),
            serde_json::json!({
                "type": "lxc", "vmid": 101, "name": "pihole", "node": "pve1",
                "status": "running", "cpu": 0.04, "mem": 268_435_456u64, "maxmem": 536_870_912u64,
                "uptime": 3600u64
            }),
            serde_json::json!({
                "type": "qemu", "vmid": 9000, "name": "ubuntu-template", "node": "pve1",
                "status": "stopped", "template": 1
            }),
        ];
        let parsed = parse_proxmox_resources(&items);
        assert_eq!(parsed["kind"], "proxmox");
        assert_eq!(parsed["vmCount"], 1);
        assert_eq!(parsed["lxcCount"], 1);
        assert_eq!(parsed["runningGuests"], 1);
        assert_eq!(parsed["totalGuests"], 2);
        let guests = parsed["guests"].as_array().unwrap();
        assert_eq!(guests[0]["vmid"], 101);
        assert_eq!(guests[1]["vmid"], 100);
    }

    #[test]
    fn normalizes_pve_token_and_validates_ident() {
        assert_eq!(
            normalize_pve_token("  PVEAPIToken=root@pam!cw=abc-123  "),
            "root@pam!cw=abc-123"
        );
        assert_eq!(
            normalize_pve_token("root@pam!cw=abc-123"),
            "root@pam!cw=abc-123"
        );
        assert!(validate_pve_ident("pve-node_01.lab").is_ok());
        assert!(validate_pve_ident("bad/node").is_err());
    }
}
