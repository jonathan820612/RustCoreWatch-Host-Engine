use crate::secrets;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, hash_map::RandomState},
    fs,
    hash::{BuildHasher, Hasher},
    io::{Read, Write},
    net::{IpAddr, SocketAddr, TcpListener, TcpStream, UdpSocket},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const MESH_FILE: &str = "lan-mesh.json";
const DEFAULT_TCP_PORT: u16 = 9179;
const DISCOVERY_UDP_PORT: u16 = 9178;
const MAX_FRAME_BYTES: usize = 36 * 1024 * 1024;
const MAX_DROP_FILE_BYTES: usize = 25 * 1024 * 1024;
const PAIR_TTL_MS: u64 = 120_000;
const REPLAY_WINDOW_SECS: i64 = 300;
const ACTIVE_NOTICE_TTL_MS: u64 = 30_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairedPeer {
    pub node_id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    #[serde(default)]
    pub mac_address: Option<String>,
    pub secret_encrypted: String,
    #[serde(default = "default_true")]
    pub allow_telemetry: bool,
    #[serde(default)]
    pub allow_workspace: bool,
    #[serde(default = "default_true")]
    pub allow_alert_forwarding: bool,
    pub paired_at_ms: u64,
    #[serde(default)]
    pub last_seen_ms: Option<u64>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairedPeerPublic {
    pub node_id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub mac_address: Option<String>,
    pub allow_telemetry: bool,
    pub allow_workspace: bool,
    pub allow_alert_forwarding: bool,
    pub paired_at_ms: u64,
    pub last_seen_ms: Option<u64>,
}

impl From<&PairedPeer> for PairedPeerPublic {
    fn from(p: &PairedPeer) -> Self {
        Self {
            node_id: p.node_id.clone(),
            name: p.name.clone(),
            host: p.host.clone(),
            port: p.port,
            mac_address: p.mac_address.clone(),
            allow_telemetry: p.allow_telemetry,
            allow_workspace: p.allow_workspace,
            allow_alert_forwarding: p.allow_alert_forwarding,
            paired_at_ms: p.paired_at_ms,
            last_seen_ms: p.last_seen_ms,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredPeer {
    pub node_id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub mac_address: Option<String>,
    pub version: String,
    pub last_seen_ms: u64,
    pub already_paired: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingPairRequest {
    pub id: String,
    pub from_node_id: String,
    pub from_name: String,
    pub from_host: String,
    pub from_port: u16,
    pub from_mac: Option<String>,
    pub pin: String,
    pub created_ms: u64,
    #[serde(skip_serializing)]
    pub nonce: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerTelemetrySnapshot {
    pub cpu_pct: Option<f32>,
    pub cpu_temp_c: Option<f64>,
    pub gpu_temp_c: Option<f64>,
    pub gpu_power_w: Option<f32>,
    pub ram_pct: Option<f64>,
    pub rx_bps: f64,
    pub tx_bps: f64,
    pub min_drive_free_pct: Option<(String, f64)>,
    pub uptime_hours: Option<f64>,
    pub pending_reboot: bool,
    pub active_profile: String,
    pub version: String,
    pub active_alerts_count: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDiagxBrief {
    pub score: Option<u32>,
    pub grade: String,
    pub critical_count: usize,
    pub error_count: usize,
    pub crash_headline: Option<String>,
    pub recent_events: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeshAuditEntry {
    pub timestamp_ms: u64,
    pub peer_name: String,
    pub action: String,
    pub detail: String,
    pub allowed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivePeerNotice {
    pub peer_name: String,
    pub action: String,
    pub expires_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedMeshConfig {
    #[serde(default)]
    enabled: bool,
    node_id: String,
    device_name: String,
    #[serde(default = "default_tcp_port")]
    tcp_port: u16,
    #[serde(default)]
    peers: Vec<PairedPeer>,
    #[serde(default)]
    audit_log: Vec<MeshAuditEntry>,
}

fn default_tcp_port() -> u16 {
    DEFAULT_TCP_PORT
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledRemoteTools {
    pub rdp: bool,
    pub ssh: bool,
    pub deskflow: bool,
    pub rustdesk: bool,
    pub moonlight: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LanMeshState {
    pub enabled: bool,
    pub node_id: String,
    pub device_name: String,
    pub tcp_port: u16,
    pub mac_address: Option<String>,
    pub discovered: Vec<DiscoveredPeer>,
    pub pending_requests: Vec<PendingPairRequest>,
    pub peers: Vec<PairedPeerPublic>,
    pub peer_telemetry: HashMap<String, PeerTelemetrySnapshot>,
    pub peer_errors: HashMap<String, String>,
    pub installed_tools: InstalledRemoteTools,
    pub audit_log: Vec<MeshAuditEntry>,
    pub active_peer: Option<ActivePeerNotice>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LanMeshAction {
    SetEnabled {
        enabled: bool,
    },
    SetDeviceName {
        name: String,
    },
    RequestPair {
        host: String,
        port: u16,
    },
    ConfirmPair {
        host: String,
        port: u16,
        pin: String,
    },
    DenyPending {
        id: String,
    },
    UpdatePermissions {
        node_id: String,
        allow_telemetry: bool,
        allow_workspace: bool,
        allow_alert_forwarding: bool,
    },
    Unpair {
        node_id: String,
    },
    RefreshPeers,
    WakePeer {
        node_id: String,
    },
    LaunchTool {
        node_id: String,
        tool: String,
    },
    SendClipboard {
        node_id: String,
        text: String,
    },
    SendFile {
        node_id: String,
        file_path: String,
    },
    PullDiagx {
        node_id: String,
    },
    SyncRoom {
        node_id: Option<String>,
        rgb_preset: Option<String>,
        profile_id: Option<String>,
    },
    ClearAuditLog,
}

pub trait MeshHostCallbacks: Send + Sync {
    fn local_telemetry(&self) -> PeerTelemetrySnapshot;
    fn local_diagx_brief(&self) -> RemoteDiagxBrief;
    fn on_forwarded_alert(&self, peer_name: &str, rule_name: &str, severity: &str, message: &str);
    fn on_sync_request(
        &self,
        peer_name: &str,
        rgb_preset: Option<&str>,
        profile_id: Option<&str>,
    ) -> Result<String, String>;
    fn on_clipboard_received(&self, peer_name: &str, text: &str) -> Result<(), String>;
    fn on_file_received(&self, peer_name: &str, saved_path: &Path);
}

struct RuntimeState {
    config: PersistedMeshConfig,
    discovered: HashMap<String, DiscoveredPeer>,
    pending: Vec<PendingPairRequest>,
    outbound_nonces: HashMap<String, String>,
    peer_telemetry: HashMap<String, PeerTelemetrySnapshot>,
    peer_errors: HashMap<String, String>,
    active_peer: Option<ActivePeerNotice>,
    pair_rate: HashMap<String, Instant>,
}

struct ServerHandles {
    stop: Arc<AtomicBool>,
    tcp_thread: Option<JoinHandle<()>>,
    udp_thread: Option<JoinHandle<()>>,
    beacon_thread: Option<JoinHandle<()>>,
}

pub struct LanMeshEngine {
    file: Option<PathBuf>,
    mac_address: Option<String>,
    discovery_udp_port: u16,
    callbacks: Arc<dyn MeshHostCallbacks>,
    runtime: Mutex<RuntimeState>,
    servers: Mutex<Option<ServerHandles>>,
    enabled_flag: AtomicBool,
}

impl LanMeshEngine {
    pub fn open(dir: Option<&Path>, callbacks: Arc<dyn MeshHostCallbacks>) -> Arc<Self> {
        Self::open_with_ports(dir, DEFAULT_TCP_PORT, DISCOVERY_UDP_PORT, callbacks)
    }

    pub fn open_with_ports(
        dir: Option<&Path>,
        default_tcp_port: u16,
        discovery_udp_port: u16,
        callbacks: Arc<dyn MeshHostCallbacks>,
    ) -> Arc<Self> {
        let file = dir.map(|d| d.join(MESH_FILE));
        let mut config = file
            .as_ref()
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|raw| serde_json::from_str::<PersistedMeshConfig>(&raw).ok())
            .unwrap_or_else(|| PersistedMeshConfig {
                enabled: false,
                node_id: random_hex(16),
                device_name: default_device_name(),
                tcp_port: default_tcp_port,
                peers: Vec::new(),
                audit_log: Vec::new(),
            });
        if config.node_id.trim().is_empty() {
            config.node_id = random_hex(16);
        }
        if config.device_name.trim().is_empty() {
            config.device_name = default_device_name();
        }
        if default_tcp_port == 0 {
            config.tcp_port = 0;
        }
        let mac_address = detect_primary_mac();
        Arc::new(Self {
            file,
            mac_address,
            discovery_udp_port,
            callbacks,
            runtime: Mutex::new(RuntimeState {
                config,
                discovered: HashMap::new(),
                pending: Vec::new(),
                outbound_nonces: HashMap::new(),
                peer_telemetry: HashMap::new(),
                peer_errors: HashMap::new(),
                active_peer: None,
                pair_rate: HashMap::new(),
            }),
            servers: Mutex::new(None),
            enabled_flag: AtomicBool::new(false),
        })
    }

    pub fn start_if_opted_in(self: &Arc<Self>, smoke_test: bool, module_available: bool) {
        if smoke_test || !module_available {
            return;
        }
        let should_start = self
            .runtime
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .config
            .enabled;
        if should_start {
            let _ = self.start_servers();
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled_flag.load(Ordering::Acquire)
    }

    pub fn active_peer_banner(&self) -> Option<ActivePeerNotice> {
        let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
        let now = now_ms();
        if rt.active_peer.as_ref().is_some_and(|n| n.expires_ms <= now) {
            rt.active_peer = None;
        }
        rt.active_peer.clone()
    }

    pub fn snapshot(&self) -> LanMeshState {
        let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
        let now = now_ms();
        rt.pending
            .retain(|p| now.saturating_sub(p.created_ms) < PAIR_TTL_MS);
        rt.discovered
            .retain(|_, d| now.saturating_sub(d.last_seen_ms) < 45_000);
        if rt.active_peer.as_ref().is_some_and(|n| n.expires_ms <= now) {
            rt.active_peer = None;
        }
        let paired_ids: Vec<String> = rt.config.peers.iter().map(|p| p.node_id.clone()).collect();
        let mut discovered: Vec<DiscoveredPeer> = rt
            .discovered
            .values()
            .cloned()
            .map(|mut d| {
                d.already_paired = paired_ids.iter().any(|id| id == &d.node_id);
                d
            })
            .collect();
        discovered.sort_by(|a, b| {
            a.name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
        });
        let peers: Vec<PairedPeerPublic> =
            rt.config.peers.iter().map(PairedPeerPublic::from).collect();
        LanMeshState {
            enabled: rt.config.enabled,
            node_id: rt.config.node_id.clone(),
            device_name: rt.config.device_name.clone(),
            tcp_port: rt.config.tcp_port,
            mac_address: self.mac_address.clone(),
            discovered,
            pending_requests: rt.pending.clone(),
            peers,
            peer_telemetry: rt.peer_telemetry.clone(),
            peer_errors: rt.peer_errors.clone(),
            installed_tools: detect_installed_tools(),
            audit_log: rt.config.audit_log.clone(),
            active_peer: rt.active_peer.clone(),
        }
    }

    pub fn stop(&self) {
        self.enabled_flag.store(false, Ordering::Release);
        let mut guard = self.servers.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(mut handles) = guard.take() {
            handles.stop.store(true, Ordering::Release);
            if let Some(t) = handles.tcp_thread.take() {
                let _ = t.join();
            }
            if let Some(t) = handles.udp_thread.take() {
                let _ = t.join();
            }
            if let Some(t) = handles.beacon_thread.take() {
                let _ = t.join();
            }
        }
    }

    fn persist_config(&self, cfg: &PersistedMeshConfig) {
        if let Some(path) = &self.file {
            secrets::write_json_atomic(path, cfg);
        }
    }

    fn record_audit(
        &self,
        peer_name: &str,
        action: &str,
        detail: &str,
        allowed: bool,
        show_banner: bool,
    ) {
        let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
        let ts = now_ms();
        rt.config.audit_log.insert(
            0,
            MeshAuditEntry {
                timestamp_ms: ts,
                peer_name: peer_name.to_owned(),
                action: action.to_owned(),
                detail: detail.to_owned(),
                allowed,
            },
        );
        rt.config.audit_log.truncate(120);
        if show_banner {
            rt.active_peer = Some(ActivePeerNotice {
                peer_name: peer_name.to_owned(),
                action: action.to_owned(),
                expires_ms: ts + ACTIVE_NOTICE_TTL_MS,
            });
        }
        self.persist_config(&rt.config);
    }

    fn start_servers(self: &Arc<Self>) -> Result<(), String> {
        let mut guard = self.servers.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_some() {
            self.enabled_flag.store(true, Ordering::Release);
            return Ok(());
        }
        let requested_port = self
            .runtime
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .config
            .tcp_port;
        let listener = TcpListener::bind(("0.0.0.0", requested_port))
            .map_err(|e| format!("Failed binding LAN Mesh TCP port {requested_port}: {e}"))?;
        let bound_port = listener
            .local_addr()
            .map(|a| a.port())
            .unwrap_or(requested_port);
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("Failed configuring LAN Mesh socket: {e}"))?;
        {
            let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            rt.config.tcp_port = bound_port;
        }

        let stop = Arc::new(AtomicBool::new(false));
        let stop_tcp = stop.clone();
        let me_tcp = self.clone();
        let tcp_thread = thread::Builder::new()
            .name("cw-mesh-tcp".into())
            .spawn(move || {
                while !stop_tcp.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((stream, addr)) => {
                            let me = me_tcp.clone();
                            thread::spawn(move || me.handle_client(stream, addr));
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(200));
                        }
                        Err(_) => thread::sleep(Duration::from_millis(300)),
                    }
                }
            })
            .ok();

        let (udp_thread, beacon_thread) = if self.discovery_udp_port > 0 {
            let udp_port = self.discovery_udp_port;
            let stop_udp = stop.clone();
            let me_udp = self.clone();
            let listener_udp = thread::Builder::new()
                .name("cw-mesh-udp-rx".into())
                .spawn(move || run_udp_listener(me_udp, udp_port, stop_udp))
                .ok();

            let stop_bcn = stop.clone();
            let me_bcn = self.clone();
            let sender_udp = thread::Builder::new()
                .name("cw-mesh-udp-tx".into())
                .spawn(move || run_udp_beacon(me_bcn, udp_port, stop_bcn))
                .ok();
            (listener_udp, sender_udp)
        } else {
            (None, None)
        };

        *guard = Some(ServerHandles {
            stop,
            tcp_thread,
            udp_thread,
            beacon_thread,
        });
        self.enabled_flag.store(true, Ordering::Release);
        Ok(())
    }

    pub fn execute(
        self: &Arc<Self>,
        action: LanMeshAction,
    ) -> Result<(LanMeshState, String), String> {
        let msg = match action {
            LanMeshAction::SetEnabled { enabled } => {
                if enabled {
                    self.start_servers()?;
                    let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                    rt.config.enabled = true;
                    self.persist_config(&rt.config);
                    "LAN Mesh enabled — private-LAN discovery & peer server active.".into()
                } else {
                    self.stop();
                    let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                    rt.config.enabled = false;
                    self.persist_config(&rt.config);
                    "LAN Mesh disabled — all discovery & peer sockets closed.".into()
                }
            }
            LanMeshAction::SetDeviceName { name } => {
                let clean = name.trim();
                if clean.is_empty() {
                    return Err("Device name cannot be empty.".into());
                }
                let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                rt.config.device_name = clean.chars().take(48).collect();
                self.persist_config(&rt.config);
                format!("LAN Mesh device name set to '{}'.", rt.config.device_name)
            }
            LanMeshAction::RequestPair { host, port } => self.request_pair(host.trim(), port)?,
            LanMeshAction::ConfirmPair { host, port, pin } => {
                self.confirm_pair(host.trim(), port, pin.trim())?
            }
            LanMeshAction::DenyPending { id } => {
                let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                rt.pending.retain(|p| p.id != id);
                "Denied pairing request.".into()
            }
            LanMeshAction::UpdatePermissions {
                node_id,
                allow_telemetry,
                allow_workspace,
                allow_alert_forwarding,
            } => {
                let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                let peer = rt
                    .config
                    .peers
                    .iter_mut()
                    .find(|p| p.node_id == node_id)
                    .ok_or("Paired peer not found.")?;
                peer.allow_telemetry = allow_telemetry;
                peer.allow_workspace = allow_workspace;
                peer.allow_alert_forwarding = allow_alert_forwarding;
                let name = peer.name.clone();
                self.persist_config(&rt.config);
                format!("Updated permissions for '{name}'.")
            }
            LanMeshAction::Unpair { node_id } => {
                let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                let before = rt.config.peers.len();
                rt.config.peers.retain(|p| p.node_id != node_id);
                rt.peer_telemetry.remove(&node_id);
                if rt.config.peers.len() == before {
                    return Err("Peer not found.".into());
                }
                self.persist_config(&rt.config);
                "Unpaired peer and deleted its DPAPI key.".into()
            }
            LanMeshAction::RefreshPeers => {
                let count = self.poll_all_peers();
                format!("Polled {count} paired peer(s).")
            }
            LanMeshAction::WakePeer { node_id } => {
                let mac = {
                    let rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                    rt.config
                        .peers
                        .iter()
                        .find(|p| p.node_id == node_id)
                        .and_then(|p| p.mac_address.clone())
                        .ok_or(
                            "No MAC address recorded for this peer yet (pair while online first).",
                        )?
                };
                send_wol_magic_packet(&mac)?
            }
            LanMeshAction::LaunchTool { node_id, tool } => {
                let (name, host) = self.peer_host(&node_id)?;
                launch_external_tool(&name, &host, &tool)?
            }
            LanMeshAction::SendClipboard { node_id, text } => {
                if text.trim().is_empty() {
                    return Err("Clipboard text is empty.".into());
                }
                self.send_quick_drop(&node_id, "clipboard", "clipboard.txt", text.as_bytes())?
            }
            LanMeshAction::SendFile { node_id, file_path } => {
                let path = Path::new(file_path.trim());
                let meta = fs::metadata(path).map_err(|e| format!("Cannot read file: {e}"))?;
                if !meta.is_file() {
                    return Err("Selected path is not a regular file.".into());
                }
                if meta.len() as usize > MAX_DROP_FILE_BYTES {
                    return Err("Quick-Drop file limit is 25 MB.".into());
                }
                let bytes = fs::read(path).map_err(|e| format!("Failed reading file: {e}"))?;
                let fname = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("drop.bin");
                self.send_quick_drop(&node_id, "file", fname, &bytes)?
            }
            LanMeshAction::PullDiagx { node_id } => self.pull_remote_diagx(&node_id)?,
            LanMeshAction::SyncRoom {
                node_id,
                rgb_preset,
                profile_id,
            } => self.send_sync_room(node_id.as_deref(), rgb_preset, profile_id)?,
            LanMeshAction::ClearAuditLog => {
                let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                rt.config.audit_log.clear();
                self.persist_config(&rt.config);
                "Cleared LAN Mesh audit log.".into()
            }
        };
        Ok((self.snapshot(), msg))
    }

    pub fn forward_alert(&self, rule_name: &str, severity: &str, message: &str) {
        if !self.is_enabled() {
            return;
        }
        let targets: Vec<PairedPeer> = {
            let rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            rt.config
                .peers
                .iter()
                .filter(|p| p.allow_alert_forwarding)
                .cloned()
                .collect()
        };
        if targets.is_empty() {
            return;
        }
        let my_id = self
            .runtime
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .config
            .node_id
            .clone();
        let body = serde_json::json!({
            "ruleName": rule_name,
            "severity": severity,
            "message": message,
        })
        .to_string();
        thread::spawn(move || {
            for peer in targets {
                if let Ok(key) = peer_key(&peer) {
                    let _ = signed_peer_request(
                        &peer.host,
                        peer.port,
                        "POST",
                        "/mesh/alert",
                        &my_id,
                        &key,
                        body.as_bytes(),
                    );
                }
            }
        });
    }

    fn peer_host(&self, node_id: &str) -> Result<(String, String), String> {
        let rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
        rt.config
            .peers
            .iter()
            .find(|p| p.node_id == node_id)
            .map(|p| (p.name.clone(), p.host.clone()))
            .ok_or_else(|| "Paired peer not found.".to_owned())
    }

    fn request_pair(&self, host: &str, port: u16) -> Result<String, String> {
        validate_private_lan_host(host)?;
        let (my_id, my_name, my_port) = {
            let rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            (
                rt.config.node_id.clone(),
                rt.config.device_name.clone(),
                rt.config.tcp_port,
            )
        };
        let payload = serde_json::json!({
            "nodeId": my_id,
            "name": my_name,
            "port": my_port,
            "macAddress": self.mac_address,
        })
        .to_string();
        let (status, resp_bytes) =
            plain_peer_request(host, port, "POST", "/mesh/pair/request", payload.as_bytes())?;
        if status >= 400 {
            return Err(format!(
                "Pair request rejected (HTTP {status}): {}",
                String::from_utf8_lossy(&resp_bytes)
            ));
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct PairReqResp {
            nonce: String,
            target_name: String,
        }
        let parsed: PairReqResp = serde_json::from_slice(&resp_bytes)
            .map_err(|e| format!("Invalid pair response: {e}"))?;
        let key_tag = format!("{}:{}", host.to_ascii_lowercase(), port);
        self.runtime
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .outbound_nonces
            .insert(key_tag, parsed.nonce);
        Ok(format!(
            "Pairing PIN shown on '{}'. Enter that 6-digit PIN to complete pairing.",
            parsed.target_name
        ))
    }

    fn confirm_pair(&self, host: &str, port: u16, pin: &str) -> Result<String, String> {
        validate_private_lan_host(host)?;
        if pin.len() != 6 || !pin.bytes().all(|b| b.is_ascii_digit()) {
            return Err("Enter the 6-digit numeric PIN shown on the target PC.".into());
        }
        let key_tag = format!("{}:{}", host.to_ascii_lowercase(), port);
        let (my_id, my_name, my_port, nonce) = {
            let rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            let nonce = rt
                .outbound_nonces
                .get(&key_tag)
                .cloned()
                .ok_or("No active pairing session for this host. Click Pair first.")?;
            (
                rt.config.node_id.clone(),
                rt.config.device_name.clone(),
                rt.config.tcp_port,
                nonce,
            )
        };
        let payload = serde_json::json!({
            "nodeId": my_id,
            "name": my_name,
            "port": my_port,
            "macAddress": self.mac_address,
            "pin": pin,
            "nonce": nonce,
        })
        .to_string();
        let (status, resp_bytes) =
            plain_peer_request(host, port, "POST", "/mesh/pair/confirm", payload.as_bytes())?;
        if status >= 400 {
            return Err(format!(
                "Pairing failed (HTTP {status}): {}",
                String::from_utf8_lossy(&resp_bytes)
            ));
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct PairConfirmResp {
            node_id: String,
            name: String,
            port: u16,
            mac_address: Option<String>,
        }
        let parsed: PairConfirmResp = serde_json::from_slice(&resp_bytes)
            .map_err(|e| format!("Invalid pair confirmation: {e}"))?;
        let key = derive_shared_key(pin, &nonce, &my_id, &parsed.node_id);
        let encrypted = secrets::protect_secret(&hex_encode(&key))?;
        let peer = PairedPeer {
            node_id: parsed.node_id.clone(),
            name: parsed.name.clone(),
            host: host.to_owned(),
            port: parsed.port,
            mac_address: parsed.mac_address,
            secret_encrypted: encrypted,
            allow_telemetry: true,
            allow_workspace: false,
            allow_alert_forwarding: true,
            paired_at_ms: now_ms(),
            last_seen_ms: Some(now_ms()),
        };
        {
            let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            rt.outbound_nonces.remove(&key_tag);
            rt.peer_errors.remove(&peer.node_id);
            rt.config.peers.retain(|p| p.node_id != peer.node_id);
            rt.config.peers.push(peer);
            self.persist_config(&rt.config);
        }
        let _ = self.poll_all_peers();
        Ok(format!("Paired with '{}' ({host}:{port}).", parsed.name))
    }

    pub fn poll_all_peers(&self) -> usize {
        let (my_id, peers): (String, Vec<PairedPeer>) = {
            let rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            (rt.config.node_id.clone(), rt.config.peers.clone())
        };
        let mut ok_count = 0usize;
        for peer in peers {
            let key = match peer_key(&peer) {
                Ok(k) => k,
                Err(e) => {
                    self.runtime
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .peer_errors
                        .insert(peer.node_id.clone(), e);
                    continue;
                }
            };
            match signed_peer_request(
                &peer.host,
                peer.port,
                "GET",
                "/mesh/telemetry",
                &my_id,
                &key,
                &[],
            ) {
                Ok((200, body)) => {
                    if let Ok(snap) = serde_json::from_slice::<PeerTelemetrySnapshot>(&body) {
                        let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                        rt.peer_telemetry.insert(peer.node_id.clone(), snap);
                        rt.peer_errors.remove(&peer.node_id);
                        if let Some(p) = rt
                            .config
                            .peers
                            .iter_mut()
                            .find(|p| p.node_id == peer.node_id)
                        {
                            p.last_seen_ms = Some(now_ms());
                        }
                        ok_count += 1;
                    }
                }
                Ok((status, body)) => {
                    let detail = String::from_utf8_lossy(&body).trim().to_owned();
                    self.runtime
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .peer_errors
                        .insert(peer.node_id.clone(), format!("HTTP {status}: {detail}"));
                }
                Err(e) => {
                    self.runtime
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .peer_errors
                        .insert(peer.node_id.clone(), e);
                }
            }
        }
        ok_count
    }

    fn send_quick_drop(
        &self,
        node_id: &str,
        kind: &str,
        filename: &str,
        raw_bytes: &[u8],
    ) -> Result<String, String> {
        let (my_id, peer) = self.peer_with_id(node_id)?;
        let key = peer_key(&peer)?;
        let encrypted = encrypt_payload(&key, raw_bytes);
        let body = serde_json::json!({
            "kind": kind,
            "filename": sanitize_drop_filename(filename),
            "blobB64": secrets::base64_encode(&encrypted),
        })
        .to_string();
        let (status, resp) = signed_peer_request(
            &peer.host,
            peer.port,
            "POST",
            "/mesh/quickdrop",
            &my_id,
            &key,
            body.as_bytes(),
        )?;
        if status >= 400 {
            return Err(format!(
                "Quick-Drop rejected by '{}' (HTTP {status}): {}",
                peer.name,
                String::from_utf8_lossy(&resp)
            ));
        }
        Ok(format!(
            "Encrypted {kind} sent to '{}' ({}).",
            peer.name,
            if kind == "file" {
                sanitize_drop_filename(filename)
            } else {
                format!("{} chars", raw_bytes.len())
            }
        ))
    }

    fn pull_remote_diagx(&self, node_id: &str) -> Result<String, String> {
        let (my_id, peer) = self.peer_with_id(node_id)?;
        let key = peer_key(&peer)?;
        let (status, resp) = signed_peer_request(
            &peer.host,
            peer.port,
            "GET",
            "/mesh/diagx",
            &my_id,
            &key,
            &[],
        )?;
        if status >= 400 {
            return Err(format!(
                "Remote UltimaDiagX rejected by '{}' (HTTP {status}): {}",
                peer.name,
                String::from_utf8_lossy(&resp)
            ));
        }
        let brief: RemoteDiagxBrief =
            serde_json::from_slice(&resp).map_err(|e| format!("Invalid DiagX brief: {e}"))?;
        let mut lines = vec![format!(
            "{} — Score: {} ({}) · Critical: {} · Errors: {}",
            peer.name,
            brief.score.map_or("—".into(), |s| s.to_string()),
            brief.grade,
            brief.critical_count,
            brief.error_count
        )];
        if let Some(head) = brief.crash_headline {
            lines.push(format!("Crash Brief: {head}"));
        }
        for ev in brief.recent_events.into_iter().take(6) {
            lines.push(format!("  • {ev}"));
        }
        Ok(lines.join("\n"))
    }

    fn send_sync_room(
        &self,
        node_id: Option<&str>,
        rgb_preset: Option<String>,
        profile_id: Option<String>,
    ) -> Result<String, String> {
        let (my_id, targets): (String, Vec<PairedPeer>) = {
            let rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            let list = match node_id {
                Some(id) => rt
                    .config
                    .peers
                    .iter()
                    .filter(|p| p.node_id == id)
                    .cloned()
                    .collect(),
                None => rt.config.peers.clone(),
            };
            (rt.config.node_id.clone(), list)
        };
        if targets.is_empty() {
            return Err("No paired peers selected for Room Sync.".into());
        }
        let body = serde_json::json!({
            "rgbPreset": rgb_preset,
            "profileId": profile_id,
        })
        .to_string();
        let mut ok_names = Vec::new();
        let mut errs = Vec::new();
        for peer in targets {
            let Ok(key) = peer_key(&peer) else {
                errs.push(format!("{}: missing key", peer.name));
                continue;
            };
            match signed_peer_request(
                &peer.host,
                peer.port,
                "POST",
                "/mesh/sync",
                &my_id,
                &key,
                body.as_bytes(),
            ) {
                Ok((200, _)) => ok_names.push(peer.name),
                Ok((st, r)) => errs.push(format!(
                    "{}: HTTP {st} ({})",
                    peer.name,
                    String::from_utf8_lossy(&r)
                )),
                Err(e) => errs.push(format!("{}: {e}", peer.name)),
            }
        }
        if ok_names.is_empty() {
            Err(errs.join(" | "))
        } else if errs.is_empty() {
            Ok(format!("Room Sync applied on: {}", ok_names.join(", ")))
        } else {
            Ok(format!(
                "Synced: {} | Skipped: {}",
                ok_names.join(", "),
                errs.join("; ")
            ))
        }
    }

    fn peer_with_id(&self, node_id: &str) -> Result<(String, PairedPeer), String> {
        let rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
        let peer = rt
            .config
            .peers
            .iter()
            .find(|p| p.node_id == node_id)
            .cloned()
            .ok_or_else(|| "Paired peer not found.".to_owned())?;
        Ok((rt.config.node_id.clone(), peer))
    }

    fn handle_client(&self, mut stream: TcpStream, peer_addr: SocketAddr) {
        if !is_private_lan_ip(peer_addr.ip()) {
            write_http(&mut stream, "403 Forbidden", b"{\"error\":\"LAN only\"}");
            return;
        }
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
        let Some((method, path, headers, body)) = read_http_request(&mut stream) else {
            return;
        };

        if method == "POST" && path == "/mesh/pair/request" {
            self.handle_pair_request(&mut stream, peer_addr.ip(), &body);
            return;
        }
        if method == "POST" && path == "/mesh/pair/confirm" {
            self.handle_pair_confirm(&mut stream, peer_addr.ip(), &body);
            return;
        }

        // All other endpoints require HMAC-SHA256 authentication + fresh timestamp
        let (peer, key) = match self.authenticate_request(&headers, &method, &path, &body) {
            Ok(auth) => auth,
            Err(reason) => {
                let err_json = serde_json::json!({ "error": reason }).to_string();
                write_http(&mut stream, "401 Unauthorized", err_json.as_bytes());
                return;
            }
        };

        match (method.as_str(), path.as_str()) {
            ("GET", "/mesh/telemetry") => {
                if !peer.allow_telemetry {
                    self.record_audit(
                        &peer.name,
                        "Telemetry Pull",
                        "Denied (Tier 1 disabled)",
                        false,
                        false,
                    );
                    write_http(
                        &mut stream,
                        "403 Forbidden",
                        b"Telemetry permission disabled on peer.",
                    );
                    return;
                }
                let snap = self.callbacks.local_telemetry();
                let bytes = serde_json::to_vec(&snap).unwrap_or_default();
                write_http(&mut stream, "200 OK", &bytes);
            }
            ("POST", "/mesh/alert") => {
                if !peer.allow_alert_forwarding {
                    self.record_audit(&peer.name, "Alert Forward", "Denied", false, false);
                    write_http(
                        &mut stream,
                        "403 Forbidden",
                        b"Alert forwarding disabled on peer.",
                    );
                    return;
                }
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct FwdAlert {
                    rule_name: String,
                    severity: String,
                    message: String,
                }
                let Ok(a) = serde_json::from_slice::<FwdAlert>(&body) else {
                    write_http(&mut stream, "400 Bad Request", b"Invalid alert payload.");
                    return;
                };
                self.callbacks.on_forwarded_alert(
                    &peer.name,
                    &a.rule_name,
                    &a.severity,
                    &a.message,
                );
                self.record_audit(&peer.name, "Alert Forwarded", &a.rule_name, true, true);
                write_http(&mut stream, "200 OK", b"{\"ok\":true}");
            }
            ("GET", "/mesh/diagx") => {
                if !peer.allow_workspace {
                    self.record_audit(
                        &peer.name,
                        "Pull UltimaDiagX",
                        "Denied (Workspace permission off)",
                        false,
                        true,
                    );
                    write_http(
                        &mut stream,
                        "403 Forbidden",
                        b"Workspace permission disabled on peer.",
                    );
                    return;
                }
                let brief = self.callbacks.local_diagx_brief();
                self.record_audit(
                    &peer.name,
                    "Pull UltimaDiagX",
                    "Shared crash & health brief",
                    true,
                    true,
                );
                let bytes = serde_json::to_vec(&brief).unwrap_or_default();
                write_http(&mut stream, "200 OK", &bytes);
            }
            ("POST", "/mesh/sync") => {
                if !peer.allow_workspace {
                    self.record_audit(
                        &peer.name,
                        "Room Sync",
                        "Denied (Workspace permission off)",
                        false,
                        true,
                    );
                    write_http(
                        &mut stream,
                        "403 Forbidden",
                        b"Workspace permission disabled on peer.",
                    );
                    return;
                }
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct SyncReq {
                    rgb_preset: Option<String>,
                    profile_id: Option<String>,
                }
                let Ok(req) = serde_json::from_slice::<SyncReq>(&body) else {
                    write_http(&mut stream, "400 Bad Request", b"Invalid sync payload.");
                    return;
                };
                match self.callbacks.on_sync_request(
                    &peer.name,
                    req.rgb_preset.as_deref(),
                    req.profile_id.as_deref(),
                ) {
                    Ok(summary) => {
                        self.record_audit(&peer.name, "Room Sync", &summary, true, true);
                        write_http(&mut stream, "200 OK", summary.as_bytes());
                    }
                    Err(e) => {
                        self.record_audit(&peer.name, "Room Sync", &e, false, true);
                        write_http(&mut stream, "400 Bad Request", e.as_bytes());
                    }
                }
            }
            ("POST", "/mesh/quickdrop") => {
                if !peer.allow_workspace {
                    self.record_audit(
                        &peer.name,
                        "Quick-Drop",
                        "Denied (Workspace permission off)",
                        false,
                        true,
                    );
                    write_http(
                        &mut stream,
                        "403 Forbidden",
                        b"Workspace permission disabled on peer.",
                    );
                    return;
                }
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct DropReq {
                    kind: String,
                    filename: String,
                    blob_b64: String,
                }
                let Ok(req) = serde_json::from_slice::<DropReq>(&body) else {
                    write_http(
                        &mut stream,
                        "400 Bad Request",
                        b"Invalid quick-drop payload.",
                    );
                    return;
                };
                let Some(blob) = secrets::base64_decode(&req.blob_b64) else {
                    write_http(&mut stream, "400 Bad Request", b"Invalid base64 blob.");
                    return;
                };
                let Ok(plain) = decrypt_payload(&key, &blob) else {
                    self.record_audit(
                        &peer.name,
                        "Quick-Drop",
                        "Tampered/invalid encrypted payload",
                        false,
                        true,
                    );
                    write_http(
                        &mut stream,
                        "403 Forbidden",
                        b"Payload decryption/MAC failed.",
                    );
                    return;
                };
                if req.kind == "clipboard" {
                    let text = String::from_utf8_lossy(&plain).into_owned();
                    match self.callbacks.on_clipboard_received(&peer.name, &text) {
                        Ok(()) => {
                            self.record_audit(
                                &peer.name,
                                "Clipboard Drop",
                                &format!("Received {} chars", text.len()),
                                true,
                                true,
                            );
                            write_http(&mut stream, "200 OK", b"{\"ok\":true}");
                        }
                        Err(e) => {
                            write_http(&mut stream, "500 Internal Server Error", e.as_bytes())
                        }
                    }
                } else {
                    let clean_name = sanitize_drop_filename(&req.filename);
                    let Ok(dest_dir) = quick_drop_dir() else {
                        write_http(
                            &mut stream,
                            "500 Internal Server Error",
                            b"Downloads unavailable.",
                        );
                        return;
                    };
                    let dest = unique_drop_path(&dest_dir, &clean_name);
                    if fs::write(&dest, &plain).is_ok() {
                        self.callbacks.on_file_received(&peer.name, &dest);
                        self.record_audit(
                            &peer.name,
                            "File Drop",
                            &format!("Saved {}", dest.display()),
                            true,
                            true,
                        );
                        write_http(&mut stream, "200 OK", b"{\"ok\":true}");
                    } else {
                        write_http(
                            &mut stream,
                            "500 Internal Server Error",
                            b"Failed writing drop file.",
                        );
                    }
                }
            }
            _ => write_http(&mut stream, "404 Not Found", b"Unknown LAN Mesh endpoint."),
        }
    }

    fn handle_pair_request(&self, stream: &mut TcpStream, ip: IpAddr, body: &[u8]) {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct PairReq {
            node_id: String,
            name: String,
            port: u16,
            mac_address: Option<String>,
        }
        let Ok(req) = serde_json::from_slice::<PairReq>(body) else {
            write_http(stream, "400 Bad Request", b"Invalid pair request.");
            return;
        };
        let ip_str = ip.to_string();
        let (nonce, target_name) = {
            let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            if rt
                .pair_rate
                .get(&ip_str)
                .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
            {
                write_http(
                    stream,
                    "429 Too Many Requests",
                    b"Slow down pairing requests.",
                );
                return;
            }
            rt.pair_rate.insert(ip_str.clone(), Instant::now());
            let pin = generate_6_digit_pin();
            let nonce = random_hex(16);
            let now = now_ms();
            rt.pending.retain(|p| {
                now.saturating_sub(p.created_ms) < PAIR_TTL_MS && p.from_node_id != req.node_id
            });
            rt.pending.push(PendingPairRequest {
                id: format!("pair-{now}"),
                from_node_id: req.node_id,
                from_name: req.name.chars().take(48).collect(),
                from_host: ip_str,
                from_port: req.port,
                from_mac: req.mac_address,
                pin,
                created_ms: now,
                nonce: nonce.clone(),
            });
            (nonce, rt.config.device_name.clone())
        };
        let resp = serde_json::json!({
            "nonce": nonce,
            "targetName": target_name,
        })
        .to_string();
        write_http(stream, "200 OK", resp.as_bytes());
    }

    fn handle_pair_confirm(&self, stream: &mut TcpStream, ip: IpAddr, body: &[u8]) {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct PairConfirm {
            node_id: String,
            name: String,
            port: u16,
            mac_address: Option<String>,
            pin: String,
            nonce: String,
        }
        let Ok(req) = serde_json::from_slice::<PairConfirm>(body) else {
            write_http(stream, "400 Bad Request", b"Invalid pair confirmation.");
            return;
        };
        let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
        let now = now_ms();
        rt.pending
            .retain(|p| now.saturating_sub(p.created_ms) < PAIR_TTL_MS);
        let Some(pos) = rt
            .pending
            .iter()
            .position(|p| p.from_node_id == req.node_id && p.nonce == req.nonce)
        else {
            write_http(
                stream,
                "404 Not Found",
                b"Pairing session expired or not found.",
            );
            return;
        };
        if !ct_eq(rt.pending[pos].pin.as_bytes(), req.pin.as_bytes()) {
            write_http(stream, "403 Forbidden", b"Incorrect 6-digit PIN.");
            return;
        }
        let pending = rt.pending.remove(pos);
        let my_id = rt.config.node_id.clone();
        let my_name = rt.config.device_name.clone();
        let my_port = rt.config.tcp_port;
        let key = derive_shared_key(&req.pin, &req.nonce, &req.node_id, &my_id);
        let Ok(encrypted) = secrets::protect_secret(&hex_encode(&key)) else {
            write_http(
                stream,
                "500 Internal Server Error",
                b"DPAPI protection failed.",
            );
            return;
        };
        let peer = PairedPeer {
            node_id: req.node_id,
            name: req.name.chars().take(48).collect(),
            host: ip.to_string(),
            port: req.port,
            mac_address: req.mac_address.or(pending.from_mac),
            secret_encrypted: encrypted,
            allow_telemetry: true,
            allow_workspace: false,
            allow_alert_forwarding: true,
            paired_at_ms: now,
            last_seen_ms: Some(now),
        };
        let peer_name = peer.name.clone();
        rt.config.peers.retain(|p| p.node_id != peer.node_id);
        rt.config.peers.push(peer);
        self.persist_config(&rt.config);
        drop(rt);
        self.record_audit(
            &peer_name,
            "Paired",
            "Completed 6-digit PIN pairing",
            true,
            true,
        );
        let resp = serde_json::json!({
            "nodeId": my_id,
            "name": my_name,
            "port": my_port,
            "macAddress": self.mac_address,
        })
        .to_string();
        write_http(stream, "200 OK", resp.as_bytes());
    }

    fn authenticate_request(
        &self,
        headers: &HashMap<String, String>,
        method: &str,
        path: &str,
        body: &[u8],
    ) -> Result<(PairedPeer, [u8; 32]), String> {
        let node_id = headers
            .get("x-cw-node")
            .ok_or_else(|| "Missing peer node header.".to_owned())?;
        let ts_str = headers
            .get("x-cw-ts")
            .ok_or_else(|| "Missing timestamp header.".to_owned())?;
        let sig_hex = headers
            .get("x-cw-sig")
            .ok_or_else(|| "Missing signature header.".to_owned())?;
        let ts: i64 = ts_str
            .parse()
            .map_err(|_| "Invalid timestamp header.".to_owned())?;
        let now_secs = (now_ms() / 1000) as i64;
        let skew = (now_secs - ts).abs();
        if skew > REPLAY_WINDOW_SECS {
            return Err(format!(
                "Clock skew too large ({skew}s between PCs — sync Windows time in Settings)."
            ));
        }
        let peer = {
            let rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            rt.config
                .peers
                .iter()
                .find(|p| &p.node_id == node_id)
                .cloned()
                .ok_or_else(|| "Unknown peer node ID — unpair and re-pair both PCs.".to_owned())?
        };
        let key = peer_key(&peer)?;
        let expected = compute_request_sig(&key, method, path, ts_str, body);
        let provided = hex_decode(sig_hex).ok_or_else(|| "Malformed peer signature.".to_owned())?;
        if ct_eq(&expected, &provided) {
            Ok((peer, key))
        } else {
            Err("Invalid peer signature — unpair and re-pair both PCs.".to_owned())
        }
    }
}

fn run_udp_listener(me: Arc<LanMeshEngine>, port: u16, stop: Arc<AtomicBool>) {
    let Ok(sock) = UdpSocket::bind(("0.0.0.0", port)) else {
        return;
    };
    let _ = sock.set_read_timeout(Some(Duration::from_millis(500)));
    let mut buf = [0u8; 2048];
    while !stop.load(Ordering::Acquire) {
        let Ok((n, src)) = sock.recv_from(&mut buf) else {
            continue;
        };
        if !is_private_lan_ip(src.ip()) {
            continue;
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Beacon {
            node_id: String,
            name: String,
            port: u16,
            mac_address: Option<String>,
            version: String,
        }
        let Ok(b) = serde_json::from_slice::<Beacon>(&buf[..n]) else {
            continue;
        };
        let mut rt = me.runtime.lock().unwrap_or_else(|e| e.into_inner());
        if b.node_id == rt.config.node_id {
            continue;
        }
        let now = now_ms();
        let already_paired = rt.config.peers.iter().any(|p| p.node_id == b.node_id);
        let host = src.ip().to_string();
        if let Some(p) = rt.config.peers.iter_mut().find(|p| p.node_id == b.node_id) {
            p.host = host.clone();
            p.port = b.port;
            if b.mac_address.is_some() {
                p.mac_address = b.mac_address.clone();
            }
        }
        rt.discovered.insert(
            b.node_id.clone(),
            DiscoveredPeer {
                node_id: b.node_id,
                name: b.name,
                host,
                port: b.port,
                mac_address: b.mac_address,
                version: b.version,
                last_seen_ms: now,
                already_paired,
            },
        );
    }
}

fn run_udp_beacon(me: Arc<LanMeshEngine>, port: u16, stop: Arc<AtomicBool>) {
    let Ok(sock) = UdpSocket::bind("0.0.0.0:0") else {
        return;
    };
    let _ = sock.set_broadcast(true);
    let dest: SocketAddr = ([255, 255, 255, 255], port).into();
    while !stop.load(Ordering::Acquire) {
        let payload = {
            let rt = me.runtime.lock().unwrap_or_else(|e| e.into_inner());
            serde_json::json!({
                "nodeId": rt.config.node_id,
                "name": rt.config.device_name,
                "port": rt.config.tcp_port,
                "macAddress": me.mac_address,
                "version": env!("CARGO_PKG_VERSION"),
            })
            .to_string()
        };
        let _ = sock.send_to(payload.as_bytes(), dest);
        for _ in 0..16 {
            if stop.load(Ordering::Acquire) {
                break;
            }
            thread::sleep(Duration::from_millis(250));
        }
    }
}

pub fn is_private_lan_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            v4.is_loopback()
                || o[0] == 10
                || (o[0] == 172 && (16..=31).contains(&o[1]))
                || (o[0] == 192 && o[1] == 168)
                || (o[0] == 169 && o[1] == 254)
        }
        IpAddr::V6(v6) => {
            v6.is_loopback() || (v6.segments()[0] & 0xfe00) == 0xfc00 || v6.is_unicast_link_local()
        }
    }
}

fn validate_private_lan_host(host: &str) -> Result<(), String> {
    let ip: IpAddr = host
        .parse()
        .map_err(|_| "Enter a valid private LAN IPv4/IPv6 address.".to_owned())?;
    if !is_private_lan_ip(ip) {
        return Err("LAN Mesh only connects to private LAN or loopback IP addresses.".into());
    }
    Ok(())
}

fn derive_shared_key(pin: &str, nonce: &str, a: &str, b: &str) -> [u8; 32] {
    let (first, second) = if a <= b { (a, b) } else { (b, a) };
    let mut h = Sha256::new();
    h.update(b"CoreWatch-LAN-Mesh-v1|");
    h.update(pin.as_bytes());
    h.update(b"|");
    h.update(nonce.as_bytes());
    h.update(b"|");
    h.update(first.as_bytes());
    h.update(b"|");
    h.update(second.as_bytes());
    h.finalize().into()
}

fn peer_key(peer: &PairedPeer) -> Result<[u8; 32], String> {
    let hex = secrets::unprotect_secret(&peer.secret_encrypted)?;
    let raw = hex_decode(&hex).ok_or_else(|| "Corrupt peer key.".to_owned())?;
    raw.try_into()
        .map_err(|_| "Invalid peer key length.".to_owned())
}

pub fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut k_block = [0u8; 64];
    if key.len() > 64 {
        let digest: [u8; 32] = Sha256::digest(key).into();
        k_block[..32].copy_from_slice(&digest);
    } else {
        k_block[..key.len()].copy_from_slice(key);
    }
    let mut i_pad = [0x36u8; 64];
    let mut o_pad = [0x5cu8; 64];
    for i in 0..64 {
        i_pad[i] ^= k_block[i];
        o_pad[i] ^= k_block[i];
    }
    let mut inner = Sha256::new();
    inner.update(i_pad);
    inner.update(data);
    let inner_hash: [u8; 32] = inner.finalize().into();

    let mut outer = Sha256::new();
    outer.update(o_pad);
    outer.update(inner_hash);
    outer.finalize().into()
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn encrypt_payload(key: &[u8; 32], plaintext: &[u8]) -> Vec<u8> {
    let nonce = random_bytes(16);
    let mut ct = Vec::with_capacity(plaintext.len());
    for (idx, chunk) in plaintext.chunks(32).enumerate() {
        let mut ks = Sha256::new();
        ks.update(key);
        ks.update(&nonce);
        ks.update((idx as u32).to_le_bytes());
        let block: [u8; 32] = ks.finalize().into();
        for (b, k) in chunk.iter().zip(block.iter()) {
            ct.push(b ^ k);
        }
    }
    let mut mac_input = Vec::with_capacity(16 + ct.len());
    mac_input.extend_from_slice(&nonce);
    mac_input.extend_from_slice(&ct);
    let tag = hmac_sha256(key, &mac_input);
    let mut out = mac_input;
    out.extend_from_slice(&tag);
    out
}

pub fn decrypt_payload(key: &[u8; 32], blob: &[u8]) -> Result<Vec<u8>, String> {
    if blob.len() < 48 {
        return Err("Encrypted payload too short.".into());
    }
    let split = blob.len() - 32;
    let body = &blob[..split];
    let tag = &blob[split..];
    let expected = hmac_sha256(key, body);
    if !ct_eq(&expected, tag) {
        return Err("Payload MAC verification failed.".into());
    }
    let nonce = &body[..16];
    let ct = &body[16..];
    let mut plain = Vec::with_capacity(ct.len());
    for (idx, chunk) in ct.chunks(32).enumerate() {
        let mut ks = Sha256::new();
        ks.update(key);
        ks.update(nonce);
        ks.update((idx as u32).to_le_bytes());
        let block: [u8; 32] = ks.finalize().into();
        for (b, k) in chunk.iter().zip(block.iter()) {
            plain.push(b ^ k);
        }
    }
    Ok(plain)
}

fn compute_request_sig(
    key: &[u8; 32],
    method: &str,
    path: &str,
    ts: &str,
    body: &[u8],
) -> [u8; 32] {
    let body_hash: [u8; 32] = Sha256::digest(body).into();
    let msg = format!("{method}\n{path}\n{ts}\n{}", hex_encode(&body_hash));
    hmac_sha256(key, msg.as_bytes())
}

fn plain_peer_request(
    host: &str,
    port: u16,
    method: &str,
    path: &str,
    body: &[u8],
) -> Result<(u16, Vec<u8>), String> {
    let addr: SocketAddr = format!("{host}:{port}")
        .parse()
        .map_err(|_| "Invalid peer address.".to_owned())?;
    if !is_private_lan_ip(addr.ip()) {
        return Err("Refusing connection outside private LAN.".into());
    }
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(3))
        .map_err(|e| format!("Could not reach {addr}: {e}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host}:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream
        .write_all(req.as_bytes())
        .map_err(|e| e.to_string())?;
    stream.write_all(body).map_err(|e| e.to_string())?;
    read_http_response(&mut stream)
}

fn signed_peer_request(
    host: &str,
    port: u16,
    method: &str,
    path: &str,
    my_node_id: &str,
    key: &[u8; 32],
    body: &[u8],
) -> Result<(u16, Vec<u8>), String> {
    let addr: SocketAddr = format!("{host}:{port}")
        .parse()
        .map_err(|_| "Invalid peer address.".to_owned())?;
    if !is_private_lan_ip(addr.ip()) {
        return Err("Refusing connection outside private LAN.".into());
    }
    let ts = (now_ms() / 1000).to_string();
    let sig = hex_encode(&compute_request_sig(key, method, path, &ts, body));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(3))
        .map_err(|e| format!("Could not reach {addr}: {e}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host}:{port}\r\nX-Cw-Node: {my_node_id}\r\nX-Cw-Ts: {ts}\r\nX-Cw-Sig: {sig}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream
        .write_all(req.as_bytes())
        .map_err(|e| e.to_string())?;
    stream.write_all(body).map_err(|e| e.to_string())?;
    read_http_response(&mut stream)
}

type HttpRequestParts = (String, String, HashMap<String, String>, Vec<u8>);

fn read_http_request(stream: &mut TcpStream) -> Option<HttpRequestParts> {
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 4096];
    let mut header_end = None;
    while header_end.is_none() && buf.len() < 32 * 1024 {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        header_end = buf.windows(4).position(|w| w == b"\r\n\r\n");
    }
    let end = header_end?;
    let head = String::from_utf8_lossy(&buf[..end]);
    let mut lines = head.lines();
    let first = lines.next()?;
    let mut parts = first.split_whitespace();
    let method = parts.next()?.to_owned();
    let path = parts.next()?.to_owned();
    let mut headers = HashMap::new();
    let mut content_len = 0usize;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_owned();
            if key == "content-length" {
                content_len = val.parse().unwrap_or(0).min(MAX_FRAME_BYTES);
            }
            headers.insert(key, val);
        }
    }
    let mut body = buf[end + 4..].to_vec();
    while body.len() < content_len {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            break;
        }
        let need = (content_len - body.len()).min(n);
        body.extend_from_slice(&chunk[..need]);
    }
    body.truncate(content_len);
    Some((method, path, headers, body))
}

fn read_http_response(stream: &mut TcpStream) -> Result<(u16, Vec<u8>), String> {
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 4096];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                if buf.len() + n > MAX_FRAME_BYTES {
                    return Err("Response too large.".into());
                }
                buf.extend_from_slice(&chunk[..n]);
            }
            Err(e) => return Err(format!("Read error: {e}")),
        }
    }
    let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
        return Err("Malformed HTTP response.".into());
    };
    let head = String::from_utf8_lossy(&buf[..end]);
    let status = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(500);
    Ok((status, buf[end + 4..].to_vec()))
}

fn write_http(stream: &mut TcpStream, status: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
}

pub fn build_wol_magic_packet(mac: &str) -> Result<[u8; 102], String> {
    let clean: String = mac.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if clean.len() != 12 {
        return Err("Invalid MAC address for Wake-on-LAN.".into());
    }
    let mut bytes = [0u8; 6];
    for i in 0..6 {
        bytes[i] = u8::from_str_radix(&clean[i * 2..i * 2 + 2], 16)
            .map_err(|_| "Invalid MAC hex digit.".to_owned())?;
    }
    let mut pkt = [0xffu8; 102];
    for i in 0..16 {
        pkt[6 + i * 6..12 + i * 6].copy_from_slice(&bytes);
    }
    Ok(pkt)
}

fn send_wol_magic_packet(mac: &str) -> Result<String, String> {
    let pkt = build_wol_magic_packet(mac)?;
    let sock = UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    sock.set_broadcast(true).map_err(|e| e.to_string())?;
    sock.send_to(&pkt, ("255.255.255.255", 9))
        .map_err(|e| e.to_string())?;
    Ok(format!("Sent Wake-on-LAN magic packet to {mac}."))
}

fn launch_external_tool(name: &str, host: &str, tool: &str) -> Result<String, String> {
    match tool {
        "rdp" => {
            Command::new("mstsc.exe")
                .arg(format!("/v:{host}"))
                .spawn()
                .map_err(|e| format!("Failed launching Remote Desktop: {e}"))?;
            Ok(format!("Launched Windows RDP to {name} ({host})."))
        }
        "ssh" => {
            if Command::new("wt.exe").args(["ssh", host]).spawn().is_ok() {
                return Ok(format!(
                    "Launched SSH to {name} ({host}) in Windows Terminal."
                ));
            }
            Command::new("cmd.exe")
                .args(["/C", "start", "ssh", host])
                .spawn()
                .map_err(|e| format!("Failed launching SSH: {e}"))?;
            Ok(format!("Launched SSH to {name} ({host})."))
        }
        "deskflow" => launch_installed_companion(
            &[
                r"Deskflow\deskflow.exe",
                r"InputLeap\input-leap.exe",
                r"Barrier\barrier.exe",
            ],
            &["deskflow.exe", "input-leap.exe", "barrier.exe"],
            &[],
            "Deskflow / Input Leap",
            "Deskflow.Deskflow",
        ),
        "rustdesk" => launch_installed_companion(
            &[r"RustDesk\rustdesk.exe"],
            &["rustdesk.exe"],
            &["--connect", host],
            "RustDesk",
            "RustDesk.RustDesk",
        ),
        "moonlight" => launch_installed_companion(
            &[
                r"Moonlight Game Streaming\Moonlight.exe",
                r"Moonlight\Moonlight.exe",
            ],
            &["Moonlight.exe"],
            &[],
            "Moonlight",
            "MoonlightGameStreamingProject.Moonlight",
        ),
        _ => Err(format!("Unsupported remote tool '{tool}'.")),
    }
}

fn find_installed_companion(rel_paths: &[&str], path_bins: &[&str]) -> Option<PathBuf> {
    let mut roots = Vec::new();
    for var in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(p) = std::env::var_os(var) {
            roots.push(PathBuf::from(p));
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let lp = PathBuf::from(&local);
        roots.push(lp.join("Programs"));
        roots.push(lp);
    }
    for root in roots {
        for rel in rel_paths {
            let candidate = root.join(rel);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            for bin in path_bins {
                let candidate = dir.join(bin);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

fn detect_installed_tools() -> InstalledRemoteTools {
    let sys_root = std::env::var_os("SystemRoot").map(PathBuf::from);
    let rdp = sys_root
        .as_ref()
        .is_some_and(|r| r.join(r"System32\mstsc.exe").is_file())
        || find_installed_companion(&[], &["mstsc.exe"]).is_some();
    let ssh = sys_root
        .as_ref()
        .is_some_and(|r| r.join(r"System32\OpenSSH\ssh.exe").is_file())
        || find_installed_companion(&[], &["ssh.exe"]).is_some();
    let deskflow = find_installed_companion(
        &[
            r"Deskflow\deskflow.exe",
            r"InputLeap\input-leap.exe",
            r"Barrier\barrier.exe",
        ],
        &["deskflow.exe", "input-leap.exe", "barrier.exe"],
    )
    .is_some();
    let rustdesk =
        find_installed_companion(&[r"RustDesk\rustdesk.exe"], &["rustdesk.exe"]).is_some();
    let moonlight = find_installed_companion(
        &[
            r"Moonlight Game Streaming\Moonlight.exe",
            r"Moonlight\Moonlight.exe",
        ],
        &["Moonlight.exe"],
    )
    .is_some();
    InstalledRemoteTools {
        rdp,
        ssh,
        deskflow,
        rustdesk,
        moonlight,
    }
}

fn launch_installed_companion(
    rel_paths: &[&str],
    path_bins: &[&str],
    args: &[&str],
    label: &str,
    catalog_id: &str,
) -> Result<String, String> {
    if let Some(candidate) = find_installed_companion(rel_paths, path_bins) {
        Command::new(&candidate)
            .args(args)
            .spawn()
            .map_err(|e| format!("Failed launching {label}: {e}"))?;
        return Ok(format!("Launched {label}."));
    }
    crate::app_installer::install_curated_app_smart(catalog_id)
}

pub fn write_windows_clipboard_text(text: &str) -> Result<(), String> {
    use windows_sys::Win32::{
        Foundation::GlobalFree,
        System::{
            DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
        },
    };
    const CF_UNICODETEXT: u32 = 13;

    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = wide.len() * std::mem::size_of::<u16>();

    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return Err("Could not open Windows clipboard (in use by another app).".into());
        }
        struct ClipGuard;
        impl Drop for ClipGuard {
            fn drop(&mut self) {
                unsafe {
                    CloseClipboard();
                }
            }
        }
        let _guard = ClipGuard;

        if EmptyClipboard() == 0 {
            return Err("Could not clear Windows clipboard.".into());
        }
        let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes);
        if hmem.is_null() {
            return Err("Failed allocating clipboard memory.".into());
        }
        let dst = GlobalLock(hmem);
        if dst.is_null() {
            GlobalFree(hmem);
            return Err("Failed locking clipboard memory.".into());
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), dst.cast::<u16>(), wide.len());
        GlobalUnlock(hmem);
        if SetClipboardData(CF_UNICODETEXT, hmem).is_null() {
            GlobalFree(hmem);
            return Err("Failed setting Windows clipboard text.".into());
        }
        Ok(())
    }
}

pub fn sanitize_drop_filename(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or("drop.bin").trim();
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('.').trim();
    if trimmed.is_empty() {
        "drop.bin".to_owned()
    } else {
        trimmed.chars().take(96).collect()
    }
}

fn quick_drop_dir() -> Result<PathBuf, String> {
    let home = std::env::var_os("USERPROFILE").ok_or("USERPROFILE not set")?;
    let dir = PathBuf::from(home)
        .join("Downloads")
        .join("CoreWatch-Drops");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

fn unique_drop_path(dir: &Path, filename: &str) -> PathBuf {
    let candidate = dir.join(filename);
    if !candidate.exists() {
        return candidate;
    }
    let stem = Path::new(filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("drop");
    let ext = Path::new(filename).extension().and_then(|e| e.to_str());
    let ts = now_ms();
    match ext {
        Some(e) => dir.join(format!("{stem}-{ts}.{e}")),
        None => dir.join(format!("{stem}-{ts}")),
    }
}

fn default_device_name() -> String {
    std::env::var("COMPUTERNAME")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "CoreWatch-PC".into())
}

fn detect_primary_mac() -> Option<String> {
    crate::native::adapters()?.into_iter().find_map(|a| {
        if a.online {
            a.mac.filter(|m| m.len() >= 12)
        } else {
            None
        }
    })
}

fn random_bytes(len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(len);
    let mut counter = 0u64;
    while out.len() < len {
        counter += 1;
        let mut h = RandomState::new().build_hasher();
        h.write_u64(counter);
        let r = h.finish();
        let mut sha = Sha256::new();
        sha.update(r.to_le_bytes());
        sha.update(now_ms().to_le_bytes());
        sha.update(std::process::id().to_le_bytes());
        let block: [u8; 32] = sha.finalize().into();
        let take = (len - out.len()).min(32);
        out.extend_from_slice(&block[..take]);
    }
    out
}

fn random_hex(bytes: usize) -> String {
    hex_encode(&random_bytes(bytes))
}

fn generate_6_digit_pin() -> String {
    let b = random_bytes(4);
    let n = u32::from_le_bytes([b[0], b[1], b[2], b[3]]) % 1_000_000;
    format!("{n:06}")
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0xf) as usize] as char);
    }
    s
}

fn hex_decode(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    let mut out = Vec::with_capacity(s.len() / 2);
    for pair in s.as_bytes().as_chunks::<2>().0 {
        let hi = (pair[0] as char).to_digit(16)? as u8;
        let lo = (pair[1] as char).to_digit(16)? as u8;
        out.push((hi << 4) | lo);
    }
    Some(out)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    struct DummyCallbacks;
    impl MeshHostCallbacks for DummyCallbacks {
        fn local_telemetry(&self) -> PeerTelemetrySnapshot {
            PeerTelemetrySnapshot {
                cpu_pct: Some(24.5),
                cpu_temp_c: Some(54.0),
                gpu_temp_c: Some(46.0),
                ram_pct: Some(42.0),
                active_profile: "Normal".into(),
                version: "2.4.0-beta.3".into(),
                ..Default::default()
            }
        }
        fn local_diagx_brief(&self) -> RemoteDiagxBrief {
            RemoteDiagxBrief {
                score: Some(96),
                grade: "Healthy".into(),
                ..Default::default()
            }
        }
        fn on_forwarded_alert(&self, _: &str, _: &str, _: &str, _: &str) {}
        fn on_sync_request(
            &self,
            _: &str,
            _: Option<&str>,
            _: Option<&str>,
        ) -> Result<String, String> {
            Ok("Applied".into())
        }
        fn on_clipboard_received(&self, _: &str, _: &str) -> Result<(), String> {
            Ok(())
        }
        fn on_file_received(&self, _: &str, _: &Path) {}
    }

    #[test]
    fn private_lan_ip_filter_allows_rfc1918_and_blocks_public() {
        assert!(is_private_lan_ip(IpAddr::V4(Ipv4Addr::new(
            192, 168, 1, 50
        ))));
        assert!(is_private_lan_ip(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5))));
        assert!(is_private_lan_ip(IpAddr::V4(Ipv4Addr::new(172, 16, 4, 9))));
        assert!(is_private_lan_ip(IpAddr::V4(Ipv4Addr::LOCALHOST)));
        assert!(!is_private_lan_ip(IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8))));
        assert!(!is_private_lan_ip(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1))));
    }

    #[test]
    fn encrypted_payload_roundtrip_and_tamper_detection() {
        let key = [0x42u8; 32];
        let msg = b"CoreWatch secret clipboard drop!";
        let mut blob = encrypt_payload(&key, msg);
        assert_eq!(decrypt_payload(&key, &blob).unwrap(), msg);
        let last = blob.len() - 1;
        blob[last] ^= 0xff;
        assert!(decrypt_payload(&key, &blob).is_err());
    }

    #[test]
    fn wol_magic_packet_and_drop_filename_sanitize() {
        let pkt = build_wol_magic_packet("AA:BB:CC:DD:EE:FF").unwrap();
        assert_eq!(&pkt[0..6], &[0xff; 6]);
        assert_eq!(&pkt[6..12], &[0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff]);
        assert_eq!(&pkt[96..102], &[0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff]);
        assert!(build_wol_magic_packet("bad-mac").is_err());
        assert_eq!(sanitize_drop_filename(r"..\..\evil?.exe"), "evil_.exe");
    }

    #[test]
    fn loopback_pairing_telemetry_and_permission_enforcement() {
        let dir_a = tempfile::tempdir().unwrap();
        let dir_b = tempfile::tempdir().unwrap();
        let cb: Arc<dyn MeshHostCallbacks> = Arc::new(DummyCallbacks);
        let node_a = LanMeshEngine::open_with_ports(Some(dir_a.path()), 0, 0, cb.clone());
        let node_b = LanMeshEngine::open_with_ports(Some(dir_b.path()), 0, 0, cb);

        assert!(!node_a.is_enabled());
        let (state_b, _) = node_b
            .execute(LanMeshAction::SetEnabled { enabled: true })
            .unwrap();
        let (state_a, _) = node_a
            .execute(LanMeshAction::SetEnabled { enabled: true })
            .unwrap();

        node_a
            .execute(LanMeshAction::RequestPair {
                host: "127.0.0.1".into(),
                port: state_b.tcp_port,
            })
            .unwrap();
        let pin = node_b.snapshot().pending_requests[0].pin.clone();

        let (paired_a, _) = node_a
            .execute(LanMeshAction::ConfirmPair {
                host: "127.0.0.1".into(),
                port: state_b.tcp_port,
                pin,
            })
            .unwrap();
        assert_eq!(paired_a.peers.len(), 1);
        assert_eq!(node_b.snapshot().peers.len(), 1);

        // Tier 1 telemetry succeeds
        assert_eq!(node_a.poll_all_peers(), 1);
        assert_eq!(
            node_a.snapshot().peer_telemetry[&state_b.node_id].cpu_pct,
            Some(24.5)
        );

        // Tier 2 workspace actions are denied until explicitly enabled on target peer
        let denied = node_a.execute(LanMeshAction::PullDiagx {
            node_id: state_b.node_id.clone(),
        });
        assert!(denied.is_err());

        node_b
            .execute(LanMeshAction::UpdatePermissions {
                node_id: state_a.node_id,
                allow_telemetry: true,
                allow_workspace: true,
                allow_alert_forwarding: true,
            })
            .unwrap();
        let (_, diagx) = node_a
            .execute(LanMeshAction::PullDiagx {
                node_id: state_b.node_id,
            })
            .unwrap();
        assert!(diagx.contains("Score: 96"));

        node_a.stop();
        node_b.stop();
    }
}
