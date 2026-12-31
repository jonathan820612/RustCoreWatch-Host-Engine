use crate::{dashboard_actions, lan_mesh, network, opnsense, secrets, ssh_certs};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    net::{IpAddr, Ipv4Addr, TcpStream, ToSocketAddrs, UdpSocket},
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
    pub mac_address: Option<String>,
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
    WakeNode {
        id: String,
        #[serde(default)]
        mac_address: Option<String>,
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

type ProbeOutcome = (
    String,
    bool,
    Option<u64>,
    String,
    Option<serde_json::Value>,
    Option<String>,
);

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

    pub fn mark_live_status(
        &self,
        id: &str,
        online: bool,
        detail: &str,
        discovered_mac: Option<&str>,
    ) -> Vec<HomelabNode> {
        let ts = now_ms();
        let mut guard = self.lock();
        if let Some(n) = guard.iter_mut().find(|n| n.id == id) {
            n.online = Some(online);
            n.last_checked_ms = Some(ts);
            n.detail = Some(detail.to_owned());
            if n.mac_address.is_none() {
                let candidate = discovered_mac
                    .and_then(|m| normalize_mac(m).ok())
                    .or_else(|| online.then(|| lookup_arp_mac_for_host(&n.host)).flatten());
                if let Some(mac) = candidate {
                    n.mac_address = Some(mac);
                }
            }
            self.persist(&guard);
        }
        sanitize_for_ui(&guard)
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
                        "opnsense" => 443,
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
                if let Some(raw_mac) = saved_node
                    .mac_address
                    .as_deref()
                    .map(str::trim)
                    .filter(|m| !m.is_empty())
                {
                    saved_node.mac_address = Some(normalize_mac(raw_mac)?);
                } else if let Some(existing) = guard.iter().find(|n| n.id == saved_node.id) {
                    saved_node.mac_address = existing.mac_address.clone();
                } else {
                    saved_node.mac_address = None;
                }
                if saved_node.mac_address.is_none() {
                    saved_node.mac_address = lookup_arp_mac_for_host(&saved_node.host);
                }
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
                        mac_address: None,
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
                let discovered_mac = if online && target.mac_address.is_none() {
                    lookup_arp_mac_for_host(&target.host)
                } else {
                    None
                };
                let ts = now_ms();
                let mut guard = self.lock();
                if let Some(n) = guard.iter_mut().find(|n| n.id == id) {
                    n.online = Some(online);
                    n.latency_ms = latency_ms;
                    n.last_checked_ms = Some(ts);
                    n.detail = Some(detail.clone());
                    n.agent_telemetry = agent_tel;
                    if n.mac_address.is_none()
                        && let Some(mac) = discovered_mac
                    {
                        n.mac_address = Some(mac);
                    }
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
                                let discovered_mac = if ok && n.mac_address.is_none() {
                                    lookup_arp_mac_for_host(&n.host)
                                } else {
                                    None
                                };
                                (n.id, ok, ms, msg, tel, discovered_mac)
                            })
                        })
                        .collect();
                    handles.into_iter().filter_map(|h| h.join().ok()).collect()
                });
                let ts = now_ms();
                let online_count = results.iter().filter(|r| r.1).count();
                let total = results.len();
                let mut guard = self.lock();
                for (id, ok, ms, msg, tel, discovered_mac) in results {
                    if let Some(n) = guard.iter_mut().find(|n| n.id == id) {
                        n.online = Some(ok);
                        n.latency_ms = ms;
                        n.last_checked_ms = Some(ts);
                        n.detail = Some(msg);
                        n.agent_telemetry = tel;
                        if n.mac_address.is_none()
                            && let Some(mac) = discovered_mac
                        {
                            n.mac_address = Some(mac);
                        }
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
                    || (node.protocol == "opnsense" && node.port != 80)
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
            HomelabAction::WakeNode { id, mac_address } => {
                let supplied_mac = match mac_address
                    .as_deref()
                    .map(str::trim)
                    .filter(|m| !m.is_empty())
                {
                    Some(raw) => Some(normalize_mac(raw)?),
                    None => None,
                };
                let (node_name, node_host, resolved_mac, opn_id) = {
                    let mut guard = self.lock();
                    let idx = guard
                        .iter()
                        .position(|n| n.id == id)
                        .ok_or("Homelab node not found.")?;
                    let host = guard[idx].host.clone();
                    let name = guard[idx].name.clone();
                    let mut mac = supplied_mac
                        .clone()
                        .or_else(|| guard[idx].mac_address.clone())
                        .or_else(|| lookup_arp_mac_for_host(&host));
                    if let Some(ref m) = mac {
                        let normalized = normalize_mac(m)?;
                        if guard[idx].mac_address.as_deref() != Some(normalized.as_str()) {
                            guard[idx].mac_address = Some(normalized.clone());
                            self.persist(&guard);
                        }
                        mac = Some(normalized);
                    }
                    let opn_id = guard
                        .iter()
                        .find(|n| {
                            n.protocol == "opnsense"
                                && n.token.as_deref().is_some_and(|t| !t.trim().is_empty())
                        })
                        .map(|n| n.id.clone());
                    (name, host, mac, opn_id)
                };
                let mac = resolved_mac.ok_or_else(|| {
                    format!(
                        "No MAC address saved for '{node_name}'. Enter the server's MAC address once to enable Wake-on-LAN."
                    )
                })?;
                let lan_res = send_wol_broadcast(&mac, &node_host);
                let opn_res = if let Some(ref oid) = opn_id {
                    self.server_connection(oid, "opnsense", 443, "OPNsense")
                        .and_then(|conn| {
                            opnsense::execute(
                                &conn,
                                opnsense::OpnSenseAction::WakeHost {
                                    id: oid.clone(),
                                    mac: mac.clone(),
                                    interface: String::new(),
                                },
                            )
                        })
                        .map(|r| r.message)
                } else {
                    Err("No OPNsense router configured.".into())
                };
                let mut paths = Vec::new();
                if lan_res.is_ok() {
                    paths.push("LAN broadcast");
                }
                if opn_res.is_ok() {
                    paths.push("OPNsense relay");
                }
                if paths.is_empty() {
                    let err_detail = lan_res
                        .err()
                        .unwrap_or_else(|| "Unknown WoL error".to_owned());
                    return Err(format!("Failed to send Wake-on-LAN to {mac}: {err_detail}"));
                }
                let msg = format!(
                    "Sent Wake-on-LAN to {mac} for '{node_name}' ({}).",
                    paths.join(" + ")
                );
                Ok((self.list(), msg))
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

pub fn normalize_mac(raw: &str) -> Result<String, String> {
    let hex: String = raw.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if hex.len() != 12 {
        return Err(
            "MAC address must contain 12 hexadecimal digits (e.g. AA:BB:CC:DD:EE:FF).".into(),
        );
    }
    let upper = hex.to_ascii_uppercase();
    if upper == "000000000000" || upper == "FFFFFFFFFFFF" {
        return Err("Invalid MAC address (all zeros or broadcast).".into());
    }
    let pairs: Vec<&str> = (0..6).map(|i| &upper[i * 2..i * 2 + 2]).collect();
    Ok(pairs.join(":"))
}

fn lookup_arp_mac_for_host(host: &str) -> Option<String> {
    let clean = host.trim();
    if clean.is_empty() {
        return None;
    }
    let target_ip: Ipv4Addr = if let Ok(ip) = clean.parse::<Ipv4Addr>() {
        ip
    } else {
        (clean, 0)
            .to_socket_addrs()
            .ok()?
            .find_map(|sa| match sa.ip() {
                IpAddr::V4(v4) => Some(v4),
                IpAddr::V6(_) => None,
            })?
    };
    let mut cmd = Command::new("arp");
    cmd.arg("-a");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output().ok()?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let target_str = target_ip.to_string();
    network::parse_arp_table(&stdout)
        .into_iter()
        .find(|e| e.ip == target_str)
        .and_then(|e| normalize_mac(&e.mac).ok())
}

fn send_wol_broadcast(mac: &str, target_host: &str) -> Result<(), String> {
    let pkt = lan_mesh::build_wol_magic_packet(mac)?;
    let sock = UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    sock.set_broadcast(true).map_err(|e| e.to_string())?;
    sock.send_to(&pkt, ("255.255.255.255", 9))
        .map_err(|e| e.to_string())?;
    if let Ok(v4) = target_host.trim().parse::<Ipv4Addr>() {
        let [a, b, c, _] = v4.octets();
        let _ = sock.send_to(&pkt, (Ipv4Addr::new(a, b, c, 255), 9));
    }
    Ok(())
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
        "opnsense" => {
            let port = if node.port > 0 { node.port } else { 443 };
            let Some(tok) = decrypt_node_token(node) else {
                return (
                    false,
                    None,
                    "Add OPNsense API_KEY:API_SECRET token to probe router.".into(),
                    None,
                );
            };
            let conn = ServerConnection {
                name: node.name.clone(),
                host: node.host.clone(),
                port,
                token: tok,
            };
            crate::opnsense::probe_summary(&conn)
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

    #[test]
    fn normalizes_and_validates_wol_mac() {
        assert_eq!(
            normalize_mac("aa-bb-cc-dd-ee-ff").unwrap(),
            "AA:BB:CC:DD:EE:FF"
        );
        assert_eq!(normalize_mac("001122334455").unwrap(), "00:11:22:33:44:55");
        assert!(normalize_mac("00:00:00:00:00:00").is_err());
        assert!(normalize_mac("ff:ff:ff:ff:ff:ff").is_err());
        assert!(normalize_mac("not-a-mac").is_err());
    }
}
