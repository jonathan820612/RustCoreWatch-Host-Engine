use crate::secrets;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, hash_map::RandomState},
    fs,
    hash::{BuildHasher, Hasher},
    io::{Read, Write},
    net::{IpAddr, SocketAddr, TcpListener, TcpStream, UdpSocket},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const MESH_FILE: &str = "lan-mesh.json";
const DEFAULT_TCP_PORT: u16 = 9179;
const DISCOVERY_UDP_PORT: u16 = 9178;
const GRACEFUL_SHUTDOWN_SECS: u32 = 10;
const MAX_FRAME_BYTES: usize = 36 * 1024 * 1024;
const MAX_DROP_FILE_BYTES: usize = 25 * 1024 * 1024;
const MAX_UPDATE_BYTES: usize = 128 * 1024 * 1024;
const MAX_UPDATE_FRAME_BYTES: usize = MAX_UPDATE_BYTES + 4096;
const LAN_UPDATE_AUTO_APPLY_SECS: u64 = 5;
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
    #[serde(default)]
    pub rustdesk_id: Option<String>,
    #[serde(default)]
    pub rustdesk_direct_ip: bool,
    #[serde(default)]
    pub pending_shutdown_remaining_sec: Option<u32>,
    #[serde(default)]
    pub device_name: Option<String>,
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
pub struct PendingShutdownNotice {
    pub requested_by: String,
    pub scheduled_at_ms: u64,
    pub execute_at_ms: u64,
    pub total_seconds: u32,
    pub remaining_seconds: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingLanUpdate {
    pub id: String,
    pub from_peer: String,
    pub filename: String,
    pub version: String,
    pub sha256: String,
    pub size_bytes: u64,
    pub saved_path: String,
    pub received_ms: u64,
    #[serde(default)]
    pub auto_apply_at_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedMeshConfig {
    #[serde(default)]
    enabled: bool,
    node_id: String,
    device_name: String,
    #[serde(default)]
    custom_device_name: bool,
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
    pub rustdesk_direct_ip: bool,
    pub rustdesk_id: Option<String>,
    pub rustdesk_password: Option<String>,
    pub moonlight: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeshChatMessage {
    pub id: String,
    pub from_node_id: String,
    pub from_name: String,
    pub to_node_id: String,
    pub to_name: String,
    pub text: String,
    pub timestamp_ms: u64,
    pub outgoing: bool,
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
    pub chat_messages: Vec<MeshChatMessage>,
    pub active_peer: Option<ActivePeerNotice>,
    pub pending_shutdown: Option<PendingShutdownNotice>,
    pub peer_shutdowns: HashMap<String, u64>,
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
    WakeViaRelay {
        relay_node_id: String,
        target_mac: String,
        #[serde(default)]
        target_name: String,
    },
    LaunchTool {
        node_id: String,
        tool: String,
        #[serde(default)]
        target: Option<String>,
        #[serde(default)]
        password: Option<String>,
    },
    SetRustdeskDirectIp {
        enabled: bool,
    },
    RefreshRustdeskPassword,
    SendClipboard {
        node_id: String,
        text: String,
    },
    SendFile {
        node_id: String,
        file_path: String,
    },
    PushUpdate {
        node_id: String,
        installer_path: String,
    },
    DismissPendingUpdate,
    SendChat {
        node_id: String,
        text: String,
    },
    ClearChat,
    LockPeer {
        node_id: String,
    },
    ShutdownPeer {
        node_id: String,
        #[serde(default)]
        delay_minutes: u32,
    },
    CancelPeerShutdown {
        node_id: String,
    },
    CancelLocalShutdown,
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
    fn on_chat_received(&self, _peer_name: &str, _text: &str) {}
    fn on_lock_requested(&self, _peer_name: &str) -> Result<(), String> {
        Ok(())
    }
    fn on_shutdown_requested(&self, _peer_name: &str, _delay_seconds: u32) -> Result<(), String> {
        Ok(())
    }
    fn on_shutdown_cancel_requested(&self, _actor: &str) -> Result<(), String> {
        Ok(())
    }
    fn on_update_offered(&self, _update: &PendingLanUpdate, _cancel: Arc<AtomicBool>) {}
}

struct RuntimeState {
    config: PersistedMeshConfig,
    discovered: HashMap<String, DiscoveredPeer>,
    pending: Vec<PendingPairRequest>,
    outbound_nonces: HashMap<String, String>,
    peer_telemetry: HashMap<String, PeerTelemetrySnapshot>,
    peer_errors: HashMap<String, String>,
    chat_messages: Vec<MeshChatMessage>,
    active_peer: Option<ActivePeerNotice>,
    pending_shutdown: Option<PendingShutdownNotice>,
    pending_update: Option<PendingLanUpdate>,
    pending_update_cancel: Option<Arc<AtomicBool>>,
    peer_shutdowns: HashMap<String, u64>,
    host_shutdown_timers: HashMap<String, (u64, Arc<AtomicBool>)>,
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
                custom_device_name: false,
                tcp_port: default_tcp_port,
                peers: Vec::new(),
                audit_log: Vec::new(),
            });
        let mut config_dirty = false;
        if config.node_id.trim().is_empty() {
            config.node_id = random_hex(16);
            config_dirty = true;
        }
        let os_name = default_device_name();
        if (!config.custom_device_name || config.device_name.trim().is_empty())
            && config.device_name != os_name
        {
            config.device_name = os_name;
            config_dirty = true;
        }
        if default_tcp_port == 0 {
            config.tcp_port = 0;
        }
        if config_dirty
            && let Some(ref path) = file
            && let Ok(json) = serde_json::to_string_pretty(&config)
        {
            let _ = fs::write(path, json);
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
                chat_messages: Vec::new(),
                active_peer: None,
                pending_shutdown: None,
                pending_update: None,
                pending_update_cancel: None,
                peer_shutdowns: HashMap::new(),
                host_shutdown_timers: HashMap::new(),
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

    pub fn pending_shutdown_banner(&self) -> Option<PendingShutdownNotice> {
        let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
        let now = now_ms();
        if let Some(ref mut ps) = rt.pending_shutdown {
            if ps.execute_at_ms <= now {
                rt.pending_shutdown = None;
            } else {
                ps.remaining_seconds = ps.execute_at_ms.saturating_sub(now).div_ceil(1000) as u32;
            }
        }
        rt.pending_shutdown.clone()
    }

    pub fn pending_update(&self) -> Option<PendingLanUpdate> {
        let rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
        rt.pending_update.clone()
    }

    pub fn dismiss_pending_update(&self) -> Result<String, String> {
        let (removed, cancel) = {
            let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            (rt.pending_update.take(), rt.pending_update_cancel.take())
        };
        if let Some(flag) = cancel {
            flag.store(true, Ordering::SeqCst);
        }
        if let Some(upd) = removed {
            self.record_audit(
                &upd.from_peer,
                "Update Cancelled",
                &format!("Cancelled {}", upd.filename),
                true,
                false,
            );
            Ok(format!("Cancelled pending update '{}'.", upd.filename))
        } else {
            Ok("No pending LAN update to cancel.".into())
        }
    }

    pub fn prepare_pending_update_launch(&self) -> Result<(PendingLanUpdate, PathBuf), String> {
        let upd = {
            let rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            rt.pending_update
                .clone()
                .ok_or_else(|| "No pending LAN update is available.".to_owned())?
        };
        let clean_name = validate_lan_update_filename(&upd.filename)?;
        let path = PathBuf::from(&upd.saved_path);
        let meta = fs::metadata(&path)
            .map_err(|e| format!("Pending installer '{clean_name}' is missing: {e}"))?;
        if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_UPDATE_BYTES as u64 {
            return Err(format!(
                "Pending installer '{clean_name}' has an invalid size ({} bytes).",
                meta.len()
            ));
        }
        let bytes =
            fs::read(&path).map_err(|e| format!("Failed reading pending installer: {e}"))?;
        let actual_sha = sha256_hex(&bytes);
        if !actual_sha.eq_ignore_ascii_case(&upd.sha256) {
            return Err(format!(
                "Integrity check failed for '{clean_name}': SHA-256 changed since receipt. Refusing to launch."
            ));
        }
        let cancel = {
            let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            if rt
                .pending_update
                .as_ref()
                .is_some_and(|cur| cur.id == upd.id)
            {
                rt.pending_update = None;
            }
            rt.pending_update_cancel.take()
        };
        if let Some(flag) = cancel {
            flag.store(true, Ordering::SeqCst);
        }
        self.record_audit(
            &upd.from_peer,
            "Update Install",
            &format!("Verified {} — closing for upgrade", upd.filename),
            true,
            true,
        );
        Ok((upd, path))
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
        if let Some(ref mut ps) = rt.pending_shutdown {
            if ps.execute_at_ms <= now {
                rt.pending_shutdown = None;
            } else {
                ps.remaining_seconds = ps.execute_at_ms.saturating_sub(now).div_ceil(1000) as u32;
            }
        }
        let rt = &mut *rt;
        rt.peer_shutdowns.retain(|_, &mut exp| exp > now);
        rt.host_shutdown_timers
            .retain(|_, (exp, flag)| *exp > now && !flag.load(Ordering::Acquire));
        for (id, (exp, _)) in &rt.host_shutdown_timers {
            rt.peer_shutdowns.insert(id.clone(), *exp);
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
            chat_messages: rt.chat_messages.clone(),
            active_peer: rt.active_peer.clone(),
            pending_shutdown: rt.pending_shutdown.clone(),
            peer_shutdowns: rt.peer_shutdowns.clone(),
        }
    }

    pub fn stop(&self) {
        self.enabled_flag.store(false, Ordering::Release);
        {
            let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            for (_, (_, flag)) in rt.host_shutdown_timers.drain() {
                flag.store(true, Ordering::SeqCst);
            }
            if let Some(flag) = rt.pending_update_cancel.take() {
                flag.store(true, Ordering::SeqCst);
            }
            rt.peer_shutdowns.clear();
        }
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
                let new_name: String = clean.chars().take(48).collect();
                rt.config.custom_device_name =
                    !new_name.eq_ignore_ascii_case(&default_device_name());
                rt.config.device_name = new_name;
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
            LanMeshAction::WakeViaRelay {
                relay_node_id,
                target_mac,
                target_name,
            } => {
                let _ = build_wol_magic_packet(&target_mac)?;
                let (my_id, peer) = self.peer_with_id(&relay_node_id)?;
                let key = peer_key(&peer)?;
                let body = serde_json::json!({ "mac": target_mac }).to_string();
                let (status, resp) = signed_peer_request(
                    &peer.host,
                    peer.port,
                    "POST",
                    "/mesh/wake-relay",
                    &my_id,
                    &key,
                    body.as_bytes(),
                )?;
                if status >= 400 {
                    return Err(format!(
                        "Wake relay rejected by '{}' (HTTP {status}): {}",
                        peer.name,
                        String::from_utf8_lossy(&resp)
                    ));
                }
                let label = if target_name.trim().is_empty() {
                    target_mac
                } else {
                    format!("{} ({})", target_name.trim(), target_mac)
                };
                format!(
                    "Asked '{}' to broadcast Wake-on-LAN for {label}.",
                    peer.name
                )
            }
            LanMeshAction::LaunchTool {
                node_id,
                tool,
                target,
                password,
            } => {
                let (name, host) = self.peer_host(&node_id)?;
                launch_external_tool(&name, &host, &tool, target.as_deref(), password.as_deref())?
            }
            LanMeshAction::SetRustdeskDirectIp { enabled } => set_rustdesk_direct_ip(enabled)?,
            LanMeshAction::RefreshRustdeskPassword => refresh_rustdesk_password()?,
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
            LanMeshAction::PushUpdate {
                node_id,
                installer_path,
            } => self.push_update_to_peer(&node_id, &installer_path)?,
            LanMeshAction::DismissPendingUpdate => self.dismiss_pending_update()?,
            LanMeshAction::SendChat { node_id, text } => self.send_chat(&node_id, &text)?,
            LanMeshAction::ClearChat => {
                let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                rt.chat_messages.clear();
                "Cleared LAN Mesh messenger history.".into()
            }
            LanMeshAction::LockPeer { node_id } => self.lock_peer(&node_id)?,
            LanMeshAction::ShutdownPeer {
                node_id,
                delay_minutes,
            } => self.shutdown_peer(&node_id, delay_minutes)?,
            LanMeshAction::CancelPeerShutdown { node_id } => self.cancel_peer_shutdown(&node_id)?,
            LanMeshAction::CancelLocalShutdown => self.cancel_local_shutdown()?,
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
                        let now = now_ms();
                        let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                        if !rt.host_shutdown_timers.contains_key(&peer.node_id) {
                            if let Some(rem) = snap.pending_shutdown_remaining_sec
                                && rem > 0
                            {
                                rt.peer_shutdowns
                                    .insert(peer.node_id.clone(), now + (rem as u64) * 1000);
                            } else {
                                rt.peer_shutdowns.remove(&peer.node_id);
                            }
                        }
                        let remote_name = snap
                            .device_name
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned);
                        rt.peer_telemetry.insert(peer.node_id.clone(), snap);
                        rt.peer_errors.remove(&peer.node_id);
                        let mut name_changed = false;
                        if let Some(p) = rt
                            .config
                            .peers
                            .iter_mut()
                            .find(|p| p.node_id == peer.node_id)
                        {
                            p.last_seen_ms = Some(now);
                            if let Some(rn) = remote_name
                                && p.name != rn
                            {
                                p.name = rn;
                                name_changed = true;
                            }
                        }
                        if name_changed {
                            self.persist_config(&rt.config);
                        }
                        ok_count += 1;
                    }
                }
                Ok((status, body)) => {
                    let detail = String::from_utf8_lossy(&body).trim().to_owned();
                    let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                    rt.peer_errors
                        .insert(peer.node_id.clone(), format!("HTTP {status}: {detail}"));
                    if !rt.host_shutdown_timers.contains_key(&peer.node_id) {
                        rt.peer_shutdowns.remove(&peer.node_id);
                    }
                    if let Some(tel) = rt.peer_telemetry.get_mut(&peer.node_id) {
                        tel.pending_shutdown_remaining_sec = None;
                    }
                }
                Err(e) => {
                    let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                    rt.peer_errors.insert(peer.node_id.clone(), e);
                    if !rt.host_shutdown_timers.contains_key(&peer.node_id) {
                        rt.peer_shutdowns.remove(&peer.node_id);
                    }
                    if let Some(tel) = rt.peer_telemetry.get_mut(&peer.node_id) {
                        tel.pending_shutdown_remaining_sec = None;
                    }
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

    fn push_update_to_peer(&self, node_id: &str, installer_path: &str) -> Result<String, String> {
        let path = Path::new(installer_path.trim());
        let meta = fs::metadata(path).map_err(|e| format!("Cannot read installer: {e}"))?;
        if !meta.is_file() {
            return Err("Selected path is not a regular file.".into());
        }
        if meta.len() == 0 {
            return Err("Selected installer file is empty.".into());
        }
        if meta.len() > MAX_UPDATE_BYTES as u64 {
            return Err("Update installer limit is 128 MB.".into());
        }
        let raw_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| "Invalid installer filename.".to_owned())?;
        let clean_name = validate_lan_update_filename(raw_name)?;
        let version = extract_update_version(&clean_name);
        let raw_bytes = fs::read(path).map_err(|e| format!("Failed reading installer: {e}"))?;
        let sha256 = sha256_hex(&raw_bytes);
        let (my_id, peer) = self.peer_with_id(node_id)?;
        let key = peer_key(&peer)?;
        let encrypted = encrypt_payload(&key, &raw_bytes);
        let extra = [
            ("X-Cw-Filename", clean_name.as_str()),
            ("X-Cw-Version", version.as_str()),
            ("X-Cw-Sha256", sha256.as_str()),
        ];
        let (status, resp) = signed_peer_request_with_headers(
            &peer.host,
            peer.port,
            "POST",
            "/mesh/update-offer",
            &my_id,
            &key,
            &encrypted,
            "application/octet-stream",
            &extra,
        )?;
        if status == 404 {
            return Err(format!(
                "'{}' is running an older RustCoreWatch build that doesn't support Direct Update Push yet. Update '{}' once manually, then Push Update will work for all future releases.",
                peer.name, peer.name
            ));
        }
        if status >= 400 {
            return Err(format!(
                "Update push rejected by '{}' (HTTP {status}): {}",
                peer.name,
                String::from_utf8_lossy(&resp)
            ));
        }
        self.record_audit(
            &peer.name,
            "Push Update",
            &format!(
                "Sent {clean_name} ({:.1} MB, auto-closing in {LAN_UPDATE_AUTO_APPLY_SECS}s)",
                raw_bytes.len() as f64 / (1024.0 * 1024.0)
            ),
            true,
            false,
        );
        Ok(format!(
            "Update '{clean_name}' pushed to '{}' — auto-closing to install in {LAN_UPDATE_AUTO_APPLY_SECS}s (cancellable on target PC).",
            peer.name
        ))
    }

    fn push_chat_message(&self, msg: MeshChatMessage) {
        let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
        rt.chat_messages.push(msg);
        if rt.chat_messages.len() > 100 {
            let excess = rt.chat_messages.len() - 100;
            rt.chat_messages.drain(..excess);
        }
    }

    fn send_chat(&self, node_id: &str, raw_text: &str) -> Result<String, String> {
        let text = raw_text.trim();
        if text.is_empty() {
            return Err("Message cannot be empty.".into());
        }
        let text: String = text.chars().take(2000).collect();
        let (my_id, my_name, peer) = {
            let rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            let peer = rt
                .config
                .peers
                .iter()
                .find(|p| p.node_id == node_id)
                .cloned()
                .ok_or_else(|| "Paired peer not found.".to_owned())?;
            (
                rt.config.node_id.clone(),
                rt.config.device_name.clone(),
                peer,
            )
        };
        let key = peer_key(&peer)?;
        let encrypted = encrypt_payload(&key, text.as_bytes());
        let body = serde_json::json!({
            "blobB64": secrets::base64_encode(&encrypted),
        })
        .to_string();
        let (status, resp) = signed_peer_request(
            &peer.host,
            peer.port,
            "POST",
            "/mesh/chat",
            &my_id,
            &key,
            body.as_bytes(),
        )?;
        if status >= 400 {
            return Err(format!(
                "Message rejected by '{}' (HTTP {status}): {}",
                peer.name,
                String::from_utf8_lossy(&resp)
            ));
        }
        self.push_chat_message(MeshChatMessage {
            id: random_hex(8),
            from_node_id: my_id,
            from_name: my_name,
            to_node_id: peer.node_id.clone(),
            to_name: peer.name.clone(),
            text: text.clone(),
            timestamp_ms: now_ms(),
            outgoing: true,
        });
        self.record_audit(&peer.name, "LAN Chat", &text, true, false);
        Ok(format!("Sent message to '{}'.", peer.name))
    }

    fn lock_peer(&self, node_id: &str) -> Result<String, String> {
        let (my_id, peer) = self.peer_with_id(node_id)?;
        let key = peer_key(&peer)?;
        let (status, resp) = signed_peer_request(
            &peer.host,
            peer.port,
            "POST",
            "/mesh/lock",
            &my_id,
            &key,
            b"{}",
        )?;
        if status >= 400 {
            return Err(format!(
                "Remote lock rejected by '{}' (HTTP {status}): {}",
                peer.name,
                String::from_utf8_lossy(&resp)
            ));
        }
        self.record_audit(
            &peer.name,
            "Remote Lock",
            "Locked remote workstation",
            true,
            false,
        );
        Ok(format!("Locked '{}' workstation.", peer.name))
    }

    fn shutdown_peer(
        self: &Arc<Self>,
        node_id: &str,
        delay_minutes: u32,
    ) -> Result<String, String> {
        let (my_id, peer) = self.peer_with_id(node_id)?;
        let key = peer_key(&peer)?;
        let mins = delay_minutes.min(1440);
        if mins == 0 {
            if let Some((_, old_flag)) = self
                .runtime
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .host_shutdown_timers
                .remove(&peer.node_id)
            {
                old_flag.store(true, Ordering::SeqCst);
            }
            let body = serde_json::json!({ "delaySeconds": GRACEFUL_SHUTDOWN_SECS }).to_string();
            let (status, resp) = signed_peer_request(
                &peer.host,
                peer.port,
                "POST",
                "/mesh/shutdown",
                &my_id,
                &key,
                body.as_bytes(),
            )?;
            if status >= 400 {
                return Err(format!(
                    "Remote shutdown rejected by '{}' (HTTP {status}): {}",
                    peer.name,
                    String::from_utf8_lossy(&resp)
                ));
            }
            {
                let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                rt.peer_shutdowns.insert(
                    peer.node_id.clone(),
                    now_ms() + (GRACEFUL_SHUTDOWN_SECS as u64) * 1000,
                );
            }
            self.record_audit(
                &peer.name,
                "Remote Shutdown",
                "Sent 10s graceful shutdown request",
                true,
                false,
            );
            return Ok(format!(
                "Sent shutdown request to '{}' (10s graceful shutdown).",
                peer.name
            ));
        }

        // Timed shutdown: run the countdown locally on the host PC and only send the 10s
        // shutdown command to the remote PC once the timer reaches 0.
        let execute_at = now_ms() + (mins as u64) * 60_000;
        let cancelled = Arc::new(AtomicBool::new(false));
        {
            let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((_, old_flag)) = rt
                .host_shutdown_timers
                .insert(peer.node_id.clone(), (execute_at, Arc::clone(&cancelled)))
            {
                old_flag.store(true, Ordering::SeqCst);
            }
            rt.peer_shutdowns.insert(peer.node_id.clone(), execute_at);
        }

        let engine = Arc::clone(self);
        let target_id = peer.node_id.clone();
        let target_name = peer.name.clone();
        thread::spawn(move || {
            while !cancelled.load(Ordering::Acquire) && engine.enabled_flag.load(Ordering::Acquire)
            {
                let now = now_ms();
                if now >= execute_at {
                    break;
                }
                let sleep_ms = (execute_at - now).min(500);
                thread::sleep(Duration::from_millis(sleep_ms));
            }
            if cancelled.load(Ordering::Acquire) || !engine.enabled_flag.load(Ordering::Acquire) {
                return;
            }
            {
                let mut rt = engine.runtime.lock().unwrap_or_else(|e| e.into_inner());
                if let Some((exp, _)) = rt.host_shutdown_timers.get(&target_id)
                    && *exp == execute_at
                {
                    rt.host_shutdown_timers.remove(&target_id);
                }
                rt.peer_shutdowns.remove(&target_id);
            }
            let Ok((my_id, peer)) = engine.peer_with_id(&target_id) else {
                engine.record_audit(
                    &target_name,
                    "Remote Shutdown",
                    "Host timer reached 0, but peer was unpaired",
                    false,
                    false,
                );
                return;
            };
            let Ok(key) = peer_key(&peer) else {
                return;
            };
            let body = serde_json::json!({ "delaySeconds": GRACEFUL_SHUTDOWN_SECS }).to_string();
            match signed_peer_request(
                &peer.host,
                peer.port,
                "POST",
                "/mesh/shutdown",
                &my_id,
                &key,
                body.as_bytes(),
            ) {
                Ok((status, _resp)) if status < 400 => {
                    {
                        let mut rt = engine.runtime.lock().unwrap_or_else(|e| e.into_inner());
                        rt.peer_shutdowns.insert(
                            peer.node_id.clone(),
                            now_ms() + (GRACEFUL_SHUTDOWN_SECS as u64) * 1000,
                        );
                    }
                    engine.record_audit(
                        &peer.name,
                        "Remote Shutdown",
                        "Host timer reached 0 — sent 10s shutdown to peer",
                        true,
                        false,
                    );
                }
                Ok((status, resp)) => {
                    let detail = String::from_utf8_lossy(&resp).trim().to_owned();
                    engine.record_audit(
                        &peer.name,
                        "Remote Shutdown",
                        &format!("Host timer expired; peer rejected (HTTP {status}): {detail}"),
                        false,
                        false,
                    );
                }
                Err(e) => {
                    engine.record_audit(
                        &peer.name,
                        "Remote Shutdown",
                        &format!("Host timer expired; failed reaching peer: {e}"),
                        false,
                        false,
                    );
                }
            }
        });

        let summary = format!("Started {mins}-minute host-side shutdown timer");
        self.record_audit(&peer.name, "Timed Shutdown", &summary, true, false);
        Ok(format!(
            "Host timer started: '{}' will receive a 10s shutdown in {mins} minute(s).",
            peer.name
        ))
    }

    fn cancel_peer_shutdown(&self, node_id: &str) -> Result<String, String> {
        let (my_id, peer) = self.peer_with_id(node_id)?;
        let host_timer = {
            let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            let removed = rt.host_shutdown_timers.remove(&peer.node_id);
            if removed.is_some() {
                rt.peer_shutdowns.remove(&peer.node_id);
            }
            removed
        };
        if let Some((_, flag)) = host_timer {
            flag.store(true, Ordering::SeqCst);
            self.record_audit(
                &peer.name,
                "Cancel Shutdown",
                "Cancelled host-side timed shutdown",
                true,
                false,
            );
            return Ok(format!("Cancelled timed shutdown for '{}'.", peer.name));
        }
        let key = peer_key(&peer)?;
        let (status, resp) = signed_peer_request(
            &peer.host,
            peer.port,
            "POST",
            "/mesh/shutdown-cancel",
            &my_id,
            &key,
            b"{}",
        )?;
        if status >= 400 {
            return Err(format!(
                "Cancel shutdown rejected by '{}' (HTTP {status}): {}",
                peer.name,
                String::from_utf8_lossy(&resp)
            ));
        }
        {
            let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            rt.peer_shutdowns.remove(&peer.node_id);
            if let Some(tel) = rt.peer_telemetry.get_mut(&peer.node_id) {
                tel.pending_shutdown_remaining_sec = None;
            }
        }
        self.record_audit(
            &peer.name,
            "Cancel Shutdown",
            "Cancelled scheduled remote shutdown",
            true,
            false,
        );
        Ok(format!("Cancelled scheduled shutdown on '{}'.", peer.name))
    }

    fn cancel_local_shutdown(&self) -> Result<String, String> {
        self.callbacks.on_shutdown_cancel_requested("Local User")?;
        let requester = {
            let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            rt.pending_shutdown.take().map(|p| p.requested_by)
        };
        let label = requester.as_deref().unwrap_or("Local PC");
        self.record_audit(
            label,
            "Cancel Shutdown",
            "Cancelled scheduled shutdown locally",
            true,
            false,
        );
        Ok("Cancelled scheduled Windows shutdown.".into())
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
        // Windows TcpListener::accept() inherits non-blocking mode from the listener.
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(15)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(15)));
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
                let mut snap = self.callbacks.local_telemetry();
                snap.pending_shutdown_remaining_sec =
                    self.pending_shutdown_banner().map(|p| p.remaining_seconds);
                if snap.device_name.is_none() {
                    snap.device_name = Some(
                        self.runtime
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .config
                            .device_name
                            .clone(),
                    );
                }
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
            ("POST", "/mesh/update-offer") => {
                if !peer.allow_workspace {
                    self.record_audit(
                        &peer.name,
                        "Update Offer",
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
                let raw_name = headers
                    .get("x-cw-filename")
                    .map(String::as_str)
                    .unwrap_or("");
                let clean_name = match validate_lan_update_filename(raw_name) {
                    Ok(name) => name,
                    Err(e) => {
                        self.record_audit(&peer.name, "Update Offer", &e, false, true);
                        write_http(&mut stream, "400 Bad Request", e.as_bytes());
                        return;
                    }
                };
                let expected_sha = headers
                    .get("x-cw-sha256")
                    .map(|s| s.trim().to_ascii_lowercase())
                    .unwrap_or_default();
                if expected_sha.len() != 64
                    || !expected_sha.bytes().all(|b| b.is_ascii_hexdigit())
                {
                    write_http(
                        &mut stream,
                        "400 Bad Request",
                        b"Missing or invalid X-Cw-Sha256 header.",
                    );
                    return;
                }
                let Ok(plain) = decrypt_payload(&key, &body) else {
                    self.record_audit(
                        &peer.name,
                        "Update Offer",
                        "Tampered/invalid encrypted update payload",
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
                if plain.is_empty() || plain.len() > MAX_UPDATE_BYTES {
                    write_http(
                        &mut stream,
                        "400 Bad Request",
                        b"Update installer size out of range.",
                    );
                    return;
                }
                let actual_sha = sha256_hex(&plain);
                if !actual_sha.eq_ignore_ascii_case(&expected_sha) {
                    self.record_audit(
                        &peer.name,
                        "Update Offer",
                        "SHA-256 mismatch on received installer",
                        false,
                        true,
                    );
                    write_http(&mut stream, "400 Bad Request", b"SHA-256 checksum mismatch.");
                    return;
                }
                let Ok(dest_dir) = lan_update_dir() else {
                    write_http(
                        &mut stream,
                        "500 Internal Server Error",
                        b"Update staging directory unavailable.",
                    );
                    return;
                };
                let dest = unique_drop_path(&dest_dir, &clean_name);
                if fs::write(&dest, &plain).is_err() {
                    write_http(
                        &mut stream,
                        "500 Internal Server Error",
                        b"Failed writing staged update installer.",
                    );
                    return;
                }
                let version = headers
                    .get("x-cw-version")
                    .map(|s| s.trim().chars().take(32).collect::<String>())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| extract_update_version(&clean_name));
                let now = now_ms();
                let cancel = Arc::new(AtomicBool::new(false));
                let upd = PendingLanUpdate {
                    id: random_hex(8),
                    from_peer: peer.name.clone(),
                    filename: clean_name.clone(),
                    version: version.clone(),
                    sha256: actual_sha,
                    size_bytes: plain.len() as u64,
                    saved_path: dest.to_string_lossy().into_owned(),
                    received_ms: now,
                    auto_apply_at_ms: Some(now + LAN_UPDATE_AUTO_APPLY_SECS * 1000),
                };
                let prev_cancel = {
                    let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                    rt.pending_update = Some(upd.clone());
                    rt.pending_update_cancel.replace(cancel.clone())
                };
                if let Some(prev) = prev_cancel {
                    prev.store(true, Ordering::SeqCst);
                }
                let detail = if version.is_empty() {
                    format!(
                        "Staged {clean_name} ({:.1} MB) — auto-closing to install in {LAN_UPDATE_AUTO_APPLY_SECS}s",
                        plain.len() as f64 / (1024.0 * 1024.0)
                    )
                } else {
                    format!(
                        "Staged {clean_name} (v{version}, {:.1} MB) — auto-closing to install in {LAN_UPDATE_AUTO_APPLY_SECS}s",
                        plain.len() as f64 / (1024.0 * 1024.0)
                    )
                };
                self.record_audit(&peer.name, "Update Offer", &detail, true, true);
                self.callbacks.on_update_offered(&upd, cancel);
                let ok_json = serde_json::json!({ "ok": true, "id": upd.id }).to_string();
                write_http(&mut stream, "200 OK", ok_json.as_bytes());
            }
            ("POST", "/mesh/chat") => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct ChatReq {
                    blob_b64: String,
                }
                let Ok(req) = serde_json::from_slice::<ChatReq>(&body) else {
                    write_http(&mut stream, "400 Bad Request", b"Invalid chat payload.");
                    return;
                };
                let Some(blob) = secrets::base64_decode(&req.blob_b64) else {
                    write_http(&mut stream, "400 Bad Request", b"Invalid base64 blob.");
                    return;
                };
                let Ok(plain) = decrypt_payload(&key, &blob) else {
                    write_http(&mut stream, "403 Forbidden", b"Chat decryption failed.");
                    return;
                };
                let text: String = String::from_utf8_lossy(&plain)
                    .trim()
                    .chars()
                    .take(2000)
                    .collect();
                if text.is_empty() {
                    write_http(&mut stream, "400 Bad Request", b"Empty message.");
                    return;
                }
                let (my_id, my_name) = {
                    let rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                    (rt.config.node_id.clone(), rt.config.device_name.clone())
                };
                self.push_chat_message(MeshChatMessage {
                    id: random_hex(8),
                    from_node_id: peer.node_id.clone(),
                    from_name: peer.name.clone(),
                    to_node_id: my_id,
                    to_name: my_name,
                    text: text.clone(),
                    timestamp_ms: now_ms(),
                    outgoing: false,
                });
                self.callbacks.on_chat_received(&peer.name, &text);
                self.record_audit(&peer.name, "LAN Chat", &text, true, true);
                write_http(&mut stream, "200 OK", b"{\"ok\":true}");
            }
            ("POST", "/mesh/lock") => {
                if !peer.allow_workspace {
                    self.record_audit(
                        &peer.name,
                        "Remote Lock",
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
                match self.callbacks.on_lock_requested(&peer.name) {
                    Ok(()) => {
                        self.record_audit(
                            &peer.name,
                            "Remote Lock",
                            "Workstation locked by peer",
                            true,
                            true,
                        );
                        write_http(&mut stream, "200 OK", b"{\"ok\":true}");
                    }
                    Err(e) => {
                        self.record_audit(&peer.name, "Remote Lock", &e, false, true);
                        write_http(&mut stream, "500 Internal Server Error", e.as_bytes());
                    }
                }
            }
            ("POST", "/mesh/shutdown") => {
                if !peer.allow_workspace {
                    self.record_audit(
                        &peer.name,
                        "Remote Shutdown",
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
                #[derive(Deserialize, Default)]
                #[serde(rename_all = "camelCase")]
                struct ShutdownReq {
                    delay_seconds: Option<u32>,
                }
                let delay_secs = serde_json::from_slice::<ShutdownReq>(&body)
                    .ok()
                    .and_then(|r| r.delay_seconds)
                    .unwrap_or(GRACEFUL_SHUTDOWN_SECS)
                    .clamp(5, 86_400);
                match self.callbacks.on_shutdown_requested(&peer.name, delay_secs) {
                    Ok(()) => {
                        let now = now_ms();
                        {
                            let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                            rt.pending_shutdown = Some(PendingShutdownNotice {
                                requested_by: peer.name.clone(),
                                scheduled_at_ms: now,
                                execute_at_ms: now + (delay_secs as u64) * 1000,
                                total_seconds: delay_secs,
                                remaining_seconds: delay_secs,
                            });
                        }
                        let msg = if delay_secs >= 60 {
                            format!(
                                "Shutdown scheduled in {} minute(s) by peer",
                                delay_secs / 60
                            )
                        } else {
                            format!("Graceful {delay_secs}s shutdown scheduled by peer")
                        };
                        self.record_audit(&peer.name, "Remote Shutdown", &msg, true, true);
                        write_http(&mut stream, "200 OK", b"{\"ok\":true}");
                    }
                    Err(e) => {
                        self.record_audit(&peer.name, "Remote Shutdown", &e, false, true);
                        write_http(&mut stream, "500 Internal Server Error", e.as_bytes());
                    }
                }
            }
            ("POST", "/mesh/shutdown-cancel") => {
                if !peer.allow_workspace {
                    self.record_audit(
                        &peer.name,
                        "Cancel Shutdown",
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
                match self.callbacks.on_shutdown_cancel_requested(&peer.name) {
                    Ok(()) => {
                        {
                            let mut rt = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                            rt.pending_shutdown = None;
                        }
                        self.record_audit(
                            &peer.name,
                            "Cancel Shutdown",
                            "Scheduled shutdown cancelled by peer",
                            true,
                            true,
                        );
                        write_http(&mut stream, "200 OK", b"{\"ok\":true}");
                    }
                    Err(e) => {
                        self.record_audit(&peer.name, "Cancel Shutdown", &e, false, true);
                        write_http(&mut stream, "500 Internal Server Error", e.as_bytes());
                    }
                }
            }
            ("POST", "/mesh/wake-relay") => {
                if !peer.allow_workspace {
                    self.record_audit(
                        &peer.name,
                        "Wake Relay",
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
                struct RelayWakeReq {
                    mac: String,
                }
                let Ok(req) = serde_json::from_slice::<RelayWakeReq>(&body) else {
                    write_http(
                        &mut stream,
                        "400 Bad Request",
                        b"Invalid wake-relay payload.",
                    );
                    return;
                };
                match send_wol_magic_packet(&req.mac) {
                    Ok(msg) => {
                        self.record_audit(&peer.name, "Wake Relay", &msg, true, true);
                        write_http(&mut stream, "200 OK", b"{\"ok\":true}");
                    }
                    Err(e) => {
                        write_http(&mut stream, "400 Bad Request", e.as_bytes());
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
        let mut peer_renamed = false;
        if let Some(p) = rt.config.peers.iter_mut().find(|p| p.node_id == b.node_id) {
            p.host = host.clone();
            p.port = b.port;
            if !b.name.trim().is_empty() && p.name != b.name {
                p.name = b.name.clone();
                peer_renamed = true;
            }
            if b.mac_address.is_some() {
                p.mac_address = b.mac_address.clone();
            }
        }
        if peer_renamed {
            me.persist_config(&rt.config);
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
                || (o[0] == 100 && (64..=127).contains(&o[1]))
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
    signed_peer_request_with_headers(
        host,
        port,
        method,
        path,
        my_node_id,
        key,
        body,
        "application/json",
        &[],
    )
}

#[allow(clippy::too_many_arguments)]
fn signed_peer_request_with_headers(
    host: &str,
    port: u16,
    method: &str,
    path: &str,
    my_node_id: &str,
    key: &[u8; 32],
    body: &[u8],
    content_type: &str,
    extra_headers: &[(&str, &str)],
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
    let timeout = if path == "/mesh/update-offer" {
        Duration::from_secs(60)
    } else if path == "/mesh/quickdrop" {
        Duration::from_secs(15)
    } else {
        Duration::from_secs(5)
    };
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host}:{port}\r\nX-Cw-Node: {my_node_id}\r\nX-Cw-Ts: {ts}\r\nX-Cw-Sig: {sig}\r\n"
    );
    for (k, v) in extra_headers {
        let clean_v: String = v.chars().filter(|c| *c != '\r' && *c != '\n').collect();
        req.push_str(&format!("{k}: {clean_v}\r\n"));
    }
    req.push_str(&format!(
        "Content-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    ));
    stream
        .write_all(req.as_bytes())
        .map_err(|e| e.to_string())?;
    stream.write_all(body).map_err(|e| e.to_string())?;
    let _ = stream.flush();
    read_http_response(&mut stream)
}

type HttpRequestParts = (String, String, HashMap<String, String>, Vec<u8>);

fn read_http_request(stream: &mut TcpStream) -> Option<HttpRequestParts> {
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 4096];
    let mut header_end = None;
    while header_end.is_none() && buf.len() < 32 * 1024 {
        let n = match stream.read(&mut chunk) {
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        };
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
    let mut raw_content_len = 0usize;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_owned();
            if key == "content-length" {
                raw_content_len = val.parse().unwrap_or(0);
            }
            headers.insert(key, val);
        }
    }
    let max_body = if path == "/mesh/update-offer" {
        MAX_UPDATE_FRAME_BYTES
    } else {
        MAX_FRAME_BYTES
    };
    let content_len = raw_content_len.min(max_body);
    let mut body = buf[end + 4..].to_vec();
    while body.len() < content_len {
        let n = match stream.read(&mut chunk) {
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        };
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
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(format!("Read error: {e}")),
        }
    }
    let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
        if buf.is_empty() {
            return Err("Peer closed the connection before responding (make sure both PCs are running the latest RustCoreWatch build).".into());
        }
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

fn launch_external_tool(
    name: &str,
    host: &str,
    tool: &str,
    target: Option<&str>,
    password: Option<&str>,
) -> Result<String, String> {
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
        "rustdesk" => {
            let connect_target = target
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(host);
            let mut args = vec!["--connect", connect_target];
            let pw_clean = password.map(str::trim).filter(|s| !s.is_empty());
            if let Some(pw) = pw_clean {
                args.push("--password");
                args.push(pw);
            }
            if let Some(candidate) = find_rustdesk_binary() {
                Command::new(&candidate)
                    .args(&args)
                    .spawn()
                    .map_err(|e| format!("Failed launching RustDesk: {e}"))?;
                return Ok(format!(
                    "Launched RustDesk connecting to '{connect_target}' ({name})."
                ));
            }
            crate::app_installer::install_curated_app_smart("RustDesk.RustDesk")
        }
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

fn find_rustdesk_binary() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    for var in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(p) = std::env::var_os(var) {
            candidates.push(PathBuf::from(p).join("RustDesk").join("rustdesk.exe"));
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        candidates.push(
            PathBuf::from(local)
                .join("Programs")
                .join("RustDesk")
                .join("rustdesk.exe"),
        );
    }
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            candidates.push(dir.join("rustdesk.exe"));
        }
    }
    candidates
        .into_iter()
        .find(|p| std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() > 65_536))
}

fn rustdesk_config_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(appdata) = std::env::var_os("APPDATA") {
        paths.push(
            PathBuf::from(appdata)
                .join("RustDesk")
                .join("config")
                .join("RustDesk2.toml"),
        );
    }
    let svc_cfg = PathBuf::from(
        r"C:\Windows\ServiceProfiles\LocalService\AppData\Roaming\RustDesk\config\RustDesk2.toml",
    );
    if svc_cfg.is_file() {
        paths.push(svc_cfg);
    }
    paths
}

fn read_rustdesk_direct_ip_from_str(raw: &str) -> bool {
    let mut in_options = false;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_options = trimmed.eq_ignore_ascii_case("[options]");
            continue;
        }
        if (in_options || !raw.contains("[options]"))
            && let Some((k, v)) = trimmed.split_once('=')
            && k.trim() == "direct-server"
        {
            let val = v.trim().trim_matches(|c| c == '\'' || c == '"');
            return val.eq_ignore_ascii_case("Y") || val.eq_ignore_ascii_case("true") || val == "1";
        }
    }
    false
}

fn patch_rustdesk_direct_server(raw: &str, enabled: bool) -> String {
    let target_line = if enabled {
        "direct-server = 'Y'"
    } else {
        "direct-server = ''"
    };
    let mut out = Vec::new();
    let mut in_options = false;
    let mut saw_options = false;
    let mut replaced = false;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if in_options && !replaced {
                out.push(target_line.to_owned());
                replaced = true;
            }
            in_options = trimmed.eq_ignore_ascii_case("[options]");
            if in_options {
                saw_options = true;
            }
            out.push(line.to_owned());
            continue;
        }
        if in_options
            && let Some((k, _)) = trimmed.split_once('=')
            && k.trim() == "direct-server"
        {
            if !replaced {
                out.push(target_line.to_owned());
                replaced = true;
            }
            continue;
        }
        out.push(line.to_owned());
    }
    if !replaced {
        if !saw_options {
            if !out.is_empty() && !out.last().is_some_and(String::is_empty) {
                out.push(String::new());
            }
            out.push("[options]".into());
        }
        out.push(target_line.into());
    }
    let mut joined = out.join("\n");
    if !joined.ends_with('\n') {
        joined.push('\n');
    }
    joined
}

pub fn local_rustdesk_direct_ip() -> bool {
    find_rustdesk_binary().is_some() && read_rustdesk_direct_ip()
}

fn read_rustdesk_direct_ip() -> bool {
    rustdesk_config_paths().into_iter().any(|p| {
        fs::read_to_string(&p)
            .ok()
            .is_some_and(|raw| read_rustdesk_direct_ip_from_str(&raw))
    })
}

fn set_rustdesk_direct_ip(enabled: bool) -> Result<String, String> {
    let paths = rustdesk_config_paths();
    if paths.is_empty() {
        return Err(
            "Could not locate RustDesk config folder (%APPDATA%\\RustDesk\\config).".into(),
        );
    }
    let mut updated = 0usize;
    for (idx, p) in paths.iter().enumerate() {
        if idx > 0 && !p.is_file() {
            continue;
        }
        if let Some(parent) = p.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let existing = fs::read_to_string(p).unwrap_or_default();
        let next = patch_rustdesk_direct_server(&existing, enabled);
        if fs::write(p, next).is_ok() {
            updated += 1;
        }
    }
    if updated == 0 {
        return Err(
            "Failed updating RustDesk2.toml (try running as Administrator if using the system service config)."
                .into(),
        );
    }
    if enabled && crate::native::elevated() {
        let _ = Command::new("netsh")
            .args([
                "advfirewall",
                "firewall",
                "add",
                "rule",
                "name=CoreWatch RustDesk Direct IP",
                "dir=in",
                "action=allow",
                "protocol=TCP",
                "localport=21118",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }
    Ok(if enabled {
        "Enabled RustDesk Direct IP Access (direct-server = 'Y', TCP 21118). Restart RustDesk if open so it reloads."
            .into()
    } else {
        "Disabled RustDesk Direct IP Access (direct-server = '').".into()
    })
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

pub fn parse_rustdesk_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let digits: String = trimmed.chars().filter(|c| c.is_ascii_digit()).collect();
    if (6..=15).contains(&digits.len()) && digits.len() == trimmed.replace(' ', "").len() {
        Some(digits)
    } else {
        None
    }
}

pub fn local_rustdesk_id() -> Option<String> {
    type IdCache = Mutex<Option<(Instant, Option<String>)>>;
    static CACHE: OnceLock<IdCache> = OnceLock::new();
    let lock = CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = lock.lock()
        && let Some((ts, ref cached)) = *guard
        && ts.elapsed() < Duration::from_secs(60)
    {
        return cached.clone();
    }
    let resolved = find_rustdesk_binary().and_then(|exe| {
        Command::new(exe)
            .arg("--get-id")
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| parse_rustdesk_id(&String::from_utf8_lossy(&o.stdout)))
    });
    if let Ok(mut guard) = lock.lock() {
        *guard = Some((Instant::now(), resolved.clone()));
    }
    resolved
}

static LOCAL_RUSTDESK_PASSWORD: OnceLock<Mutex<Option<String>>> = OnceLock::new();

fn local_rustdesk_password() -> Option<String> {
    LOCAL_RUSTDESK_PASSWORD
        .get_or_init(|| Mutex::new(None))
        .lock()
        .ok()
        .and_then(|g| g.clone())
}

fn generate_rustdesk_password() -> String {
    const ALPHABET: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
    let hex = random_hex(8);
    let bytes = hex.as_bytes();
    let mut out = String::with_capacity(8);
    for i in 0..8 {
        let a = bytes.get(i * 2).copied().unwrap_or(b'0') as usize;
        let b = bytes.get(i * 2 + 1).copied().unwrap_or(b'1') as usize;
        let idx = (a.wrapping_mul(31).wrapping_add(b)) % ALPHABET.len();
        out.push(ALPHABET[idx] as char);
    }
    out
}

fn refresh_rustdesk_password() -> Result<String, String> {
    let exe = find_rustdesk_binary()
        .ok_or_else(|| "RustDesk is not installed on this PC.".to_string())?;
    let pw = generate_rustdesk_password();
    let out = Command::new(&exe)
        .args(["--password", &pw])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Failed running rustdesk.exe --password: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let msg = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let detail = if !err.is_empty() { err } else { msg };
        return Err(format!(
            "Failed updating RustDesk password (RustDesk's --password CLI requires Administrator privileges — restart RustCoreWatch as Admin in Settings → General). {detail}"
        ));
    }
    if let Ok(mut guard) = LOCAL_RUSTDESK_PASSWORD
        .get_or_init(|| Mutex::new(None))
        .lock()
    {
        *guard = Some(pw);
    }
    let _ = local_rustdesk_id();
    Ok("Rotated local RustDesk password via CLI (kept in memory for this session only).".into())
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
    let rustdesk = find_rustdesk_binary().is_some();
    let rustdesk_direct_ip = rustdesk && read_rustdesk_direct_ip();
    let rustdesk_id = if rustdesk { local_rustdesk_id() } else { None };
    let rustdesk_password = if rustdesk {
        local_rustdesk_password()
    } else {
        None
    };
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
        rustdesk_direct_ip,
        rustdesk_id,
        rustdesk_password,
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

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    hex_encode(&h.finalize())
}

fn validate_lan_update_filename(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Missing update installer filename.".into());
    }
    let clean = sanitize_drop_filename(trimmed);
    let lower = clean.to_ascii_lowercase();
    if !lower.ends_with(".exe") || !lower.contains("corewatch") {
        return Err("Only RustCoreWatch setup .exe installers are permitted.".into());
    }
    Ok(clean)
}

fn extract_update_version(filename: &str) -> String {
    let stem = Path::new(filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    let parts: Vec<&str> = stem.split(['_', '-', ' ']).collect();
    for (i, token) in parts.iter().enumerate() {
        let t = token.trim_start_matches(['v', 'V']);
        if t.contains('.') && t.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            if let Some(next) = parts.get(i + 1) {
                let nl = next.to_ascii_lowercase();
                if nl.starts_with("beta") || nl.starts_with("alpha") || nl.starts_with("rc") {
                    return format!("{t}-{next}").chars().take(32).collect();
                }
            }
            return t.chars().take(32).collect();
        }
    }
    String::new()
}

fn lan_update_dir() -> Result<PathBuf, String> {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|p| p.join("com.corewatch.rust.dashboard").join("lan-updates"))
        .unwrap_or_else(|| std::env::temp_dir().join("CoreWatch-LanUpdates"));
    fs::create_dir_all(&base).map_err(|e| e.to_string())?;
    Ok(base)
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
                version: "2.4.0-beta.4".into(),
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
        assert!(is_private_lan_ip(IpAddr::V4(Ipv4Addr::new(100, 64, 1, 2))));
        assert!(is_private_lan_ip(IpAddr::V4(Ipv4Addr::new(172, 16, 4, 9))));
        assert!(is_private_lan_ip(IpAddr::V4(Ipv4Addr::LOCALHOST)));
        assert!(!is_private_lan_ip(IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8))));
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

    #[test]
    fn toggles_rustdesk_direct_server_toml_cleanly() {
        let initial = "rendezvous_server = 'rs-ny.rustdesk.com'\n[options]\nallow-remote-config-modification = 'Y'\n";
        let enabled = patch_rustdesk_direct_server(initial, true);
        assert!(read_rustdesk_direct_ip_from_str(&enabled));
        assert!(enabled.contains("allow-remote-config-modification = 'Y'"));
        assert!(enabled.contains("direct-server = 'Y'"));

        let disabled = patch_rustdesk_direct_server(&enabled, false);
        assert!(!read_rustdesk_direct_ip_from_str(&disabled));
        assert!(disabled.contains("direct-server = ''"));
    }

    #[test]
    fn parses_rustdesk_id_cleanly() {
        assert_eq!(
            parse_rustdesk_id("1674449141").as_deref(),
            Some("1674449141")
        );
        assert_eq!(
            parse_rustdesk_id(" 1 674 449 141\n").as_deref(),
            Some("1674449141")
        );
        assert_eq!(parse_rustdesk_id("error: failed"), None);
        assert_eq!(parse_rustdesk_id("123"), None);
    }

    #[test]
    fn generates_valid_rustdesk_password() {
        let p1 = generate_rustdesk_password();
        let p2 = generate_rustdesk_password();
        assert_eq!(p1.len(), 8);
        assert!(p1.bytes().all(|b| b.is_ascii_alphanumeric()));
        assert_ne!(p1, p2);
    }

    #[test]
    fn quick_drop_transfers_multi_megabyte_file_over_loopback() {
        struct DropCapture {
            saved: Mutex<Option<PathBuf>>,
        }
        impl MeshHostCallbacks for DropCapture {
            fn local_telemetry(&self) -> PeerTelemetrySnapshot {
                PeerTelemetrySnapshot::default()
            }
            fn local_diagx_brief(&self) -> RemoteDiagxBrief {
                RemoteDiagxBrief::default()
            }
            fn on_clipboard_received(&self, _from: &str, _text: &str) -> Result<(), String> {
                Ok(())
            }
            fn on_file_received(&self, _from: &str, path: &Path) {
                *self.saved.lock().unwrap() = Some(path.to_path_buf());
            }
            fn on_forwarded_alert(
                &self,
                _peer_name: &str,
                _rule_name: &str,
                _severity: &str,
                _message: &str,
            ) {
            }
            fn on_sync_request(
                &self,
                _peer_name: &str,
                _rgb_preset: Option<&str>,
                _profile_id: Option<&str>,
            ) -> Result<String, String> {
                Ok("ok".into())
            }
        }

        let dir_a = tempfile::tempdir().unwrap();
        let dir_b = tempfile::tempdir().unwrap();
        let cap_b = Arc::new(DropCapture {
            saved: Mutex::new(None),
        });
        let node_a = LanMeshEngine::open_with_ports(
            Some(dir_a.path()),
            0,
            0,
            Arc::new(DropCapture {
                saved: Mutex::new(None),
            }),
        );
        let node_b = LanMeshEngine::open_with_ports(Some(dir_b.path()), 0, 0, cap_b.clone());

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
        node_a
            .execute(LanMeshAction::ConfirmPair {
                host: "127.0.0.1".into(),
                port: state_b.tcp_port,
                pin,
            })
            .unwrap();
        node_b
            .execute(LanMeshAction::UpdatePermissions {
                node_id: state_a.node_id,
                allow_telemetry: true,
                allow_workspace: true,
                allow_alert_forwarding: false,
            })
            .unwrap();

        let src_path = dir_a.path().join("payload_2mb.bin");
        let payload: Vec<u8> = (0..(2 * 1024 * 1024)).map(|i| (i % 251) as u8).collect();
        fs::write(&src_path, &payload).unwrap();

        let (_, msg) = node_a
            .execute(LanMeshAction::SendFile {
                node_id: state_b.node_id,
                file_path: src_path.to_string_lossy().into_owned(),
            })
            .unwrap();
        assert!(msg.contains("payload_2mb.bin"), "unexpected msg: {msg}");

        let recv_path = cap_b.saved.lock().unwrap().clone().expect("saved path");
        let recv_bytes = fs::read(&recv_path).unwrap();
        let _ = fs::remove_file(&recv_path);
        assert_eq!(recv_bytes.len(), payload.len());
        assert_eq!(recv_bytes, payload);

        node_a.stop();
        node_b.stop();
    }

    #[test]
    fn chat_messenger_and_remote_lock_enforce_permissions() {
        struct ChatLockCapture {
            chats: Mutex<Vec<(String, String)>>,
            locked: AtomicBool,
            shutdown_secs: std::sync::atomic::AtomicU32,
            shutdown_cancelled: std::sync::atomic::AtomicBool,
        }
        impl MeshHostCallbacks for ChatLockCapture {
            fn local_telemetry(&self) -> PeerTelemetrySnapshot {
                PeerTelemetrySnapshot::default()
            }
            fn local_diagx_brief(&self) -> RemoteDiagxBrief {
                RemoteDiagxBrief::default()
            }
            fn on_forwarded_alert(&self, _: &str, _: &str, _: &str, _: &str) {}
            fn on_sync_request(
                &self,
                _: &str,
                _: Option<&str>,
                _: Option<&str>,
            ) -> Result<String, String> {
                Ok("ok".into())
            }
            fn on_clipboard_received(&self, _: &str, _: &str) -> Result<(), String> {
                Ok(())
            }
            fn on_file_received(&self, _: &str, _: &Path) {}
            fn on_chat_received(&self, peer_name: &str, text: &str) {
                self.chats
                    .lock()
                    .unwrap()
                    .push((peer_name.to_owned(), text.to_owned()));
            }
            fn on_lock_requested(&self, _peer_name: &str) -> Result<(), String> {
                self.locked.store(true, Ordering::SeqCst);
                Ok(())
            }
            fn on_shutdown_requested(
                &self,
                _peer_name: &str,
                delay_seconds: u32,
            ) -> Result<(), String> {
                self.shutdown_secs.store(delay_seconds, Ordering::SeqCst);
                Ok(())
            }
            fn on_shutdown_cancel_requested(&self, _actor: &str) -> Result<(), String> {
                self.shutdown_cancelled.store(true, Ordering::SeqCst);
                self.shutdown_secs.store(0, Ordering::SeqCst);
                Ok(())
            }
        }

        let dir_a = tempfile::tempdir().unwrap();
        let dir_b = tempfile::tempdir().unwrap();
        let cap_b = Arc::new(ChatLockCapture {
            chats: Mutex::new(Vec::new()),
            locked: AtomicBool::new(false),
            shutdown_secs: std::sync::atomic::AtomicU32::new(0),
            shutdown_cancelled: std::sync::atomic::AtomicBool::new(false),
        });
        let node_a = LanMeshEngine::open_with_ports(
            Some(dir_a.path()),
            0,
            0,
            Arc::new(ChatLockCapture {
                chats: Mutex::new(Vec::new()),
                locked: AtomicBool::new(false),
                shutdown_secs: std::sync::atomic::AtomicU32::new(0),
                shutdown_cancelled: std::sync::atomic::AtomicBool::new(false),
            }),
        );
        let node_b = LanMeshEngine::open_with_ports(Some(dir_b.path()), 0, 0, cap_b.clone());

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
        node_a
            .execute(LanMeshAction::ConfirmPair {
                host: "127.0.0.1".into(),
                port: state_b.tcp_port,
                pin,
            })
            .unwrap();

        // Chat works for paired peers
        let (snap_a, _) = node_a
            .execute(LanMeshAction::SendChat {
                node_id: state_b.node_id.clone(),
                text: "Dinner is ready!".into(),
            })
            .unwrap();
        assert_eq!(snap_a.chat_messages.len(), 1);
        assert!(snap_a.chat_messages[0].outgoing);
        assert_eq!(cap_b.chats.lock().unwrap().len(), 1);
        assert_eq!(cap_b.chats.lock().unwrap()[0].1, "Dinner is ready!");
        assert_eq!(node_b.snapshot().chat_messages.len(), 1);
        assert!(!node_b.snapshot().chat_messages[0].outgoing);

        // Remote lock & shutdown are denied when Workspace permission is off
        let denied = node_a.execute(LanMeshAction::LockPeer {
            node_id: state_b.node_id.clone(),
        });
        assert!(denied.is_err());
        assert!(!cap_b.locked.load(Ordering::SeqCst));
        let denied_sd = node_a.execute(LanMeshAction::ShutdownPeer {
            node_id: state_b.node_id.clone(),
            delay_minutes: 0,
        });
        assert!(denied_sd.is_err());
        assert_eq!(cap_b.shutdown_secs.load(Ordering::SeqCst), 0);

        // Remote lock & shutdown succeed once Workspace permission is enabled
        node_b
            .execute(LanMeshAction::UpdatePermissions {
                node_id: state_a.node_id,
                allow_telemetry: true,
                allow_workspace: true,
                allow_alert_forwarding: false,
            })
            .unwrap();
        node_a
            .execute(LanMeshAction::LockPeer {
                node_id: state_b.node_id.clone(),
            })
            .unwrap();
        assert!(cap_b.locked.load(Ordering::SeqCst));
        // Timed shutdown runs on the host first (remote PC stays undisturbed until 0)
        node_a
            .execute(LanMeshAction::ShutdownPeer {
                node_id: state_b.node_id.clone(),
                delay_minutes: 15,
            })
            .unwrap();
        assert_eq!(cap_b.shutdown_secs.load(Ordering::SeqCst), 0);
        assert!(node_b.pending_shutdown_banner().is_none());
        assert!(
            node_a
                .snapshot()
                .peer_shutdowns
                .contains_key(&state_b.node_id)
        );

        // Cancelling host-side timed shutdown clears it locally without touching peer
        node_a
            .execute(LanMeshAction::CancelPeerShutdown {
                node_id: state_b.node_id.clone(),
            })
            .unwrap();
        assert!(!cap_b.shutdown_cancelled.load(Ordering::SeqCst));
        assert!(
            !node_a
                .snapshot()
                .peer_shutdowns
                .contains_key(&state_b.node_id)
        );

        // Immediate shutdown sends a 10-second graceful shutdown directly to peer
        node_a
            .execute(LanMeshAction::ShutdownPeer {
                node_id: state_b.node_id.clone(),
                delay_minutes: 0,
            })
            .unwrap();
        assert_eq!(cap_b.shutdown_secs.load(Ordering::SeqCst), 10);
        assert!(node_b.pending_shutdown_banner().is_some());
        assert!(
            node_a
                .snapshot()
                .peer_shutdowns
                .contains_key(&state_b.node_id)
        );

        // Remote cancel clears countdown on both peers
        node_a
            .execute(LanMeshAction::CancelPeerShutdown {
                node_id: state_b.node_id.clone(),
            })
            .unwrap();
        assert!(cap_b.shutdown_cancelled.load(Ordering::SeqCst));
        assert!(node_b.pending_shutdown_banner().is_none());
        assert!(
            !node_a
                .snapshot()
                .peer_shutdowns
                .contains_key(&state_b.node_id)
        );

        // Re-schedule immediate 10s shutdown and test local cancel on target PC
        cap_b.shutdown_cancelled.store(false, Ordering::SeqCst);
        node_a
            .execute(LanMeshAction::ShutdownPeer {
                node_id: state_b.node_id,
                delay_minutes: 0,
            })
            .unwrap();
        assert!(node_b.pending_shutdown_banner().is_some());
        node_b.execute(LanMeshAction::CancelLocalShutdown).unwrap();
        assert!(cap_b.shutdown_cancelled.load(Ordering::SeqCst));
        assert!(node_b.pending_shutdown_banner().is_none());

        node_a.stop();
        node_b.stop();
    }

    #[test]
    fn auto_syncs_stale_device_name_unless_custom() {
        let dir = tempfile::tempdir().unwrap();
        let cfg_path = dir.path().join(MESH_FILE);
        let stale = serde_json::json!({
            "enabled": false,
            "nodeId": "abc123",
            "deviceName": "DESKTOP-STALE99",
            "customDeviceName": false,
            "tcpPort": 0,
            "peers": [],
            "auditLog": []
        });
        fs::write(&cfg_path, stale.to_string()).unwrap();

        let eng = LanMeshEngine::open_with_ports(Some(dir.path()), 0, 0, Arc::new(DummyCallbacks));
        assert_eq!(eng.snapshot().device_name, default_device_name());

        eng.execute(LanMeshAction::SetDeviceName {
            name: "LivingRoom-HTPC".into(),
        })
        .unwrap();
        let eng2 = LanMeshEngine::open_with_ports(Some(dir.path()), 0, 0, Arc::new(DummyCallbacks));
        assert_eq!(eng2.snapshot().device_name, "LivingRoom-HTPC");
    }

    #[test]
    fn validates_lan_update_filenames_strictly() {
        assert_eq!(
            validate_lan_update_filename("RustCoreWatch-2.4.0-beta.8-Setup.exe").unwrap(),
            "RustCoreWatch-2.4.0-beta.8-Setup.exe"
        );
        assert_eq!(
            validate_lan_update_filename(r"..\..\RustCoreWatch_Setup.exe").unwrap(),
            "RustCoreWatch_Setup.exe"
        );
        assert_eq!(
            extract_update_version("RustCoreWatch-2.4.0-beta.8-Setup.exe"),
            "2.4.0-beta.8"
        );
        assert_eq!(
            extract_update_version("RustCoreWatch_v2.5.1_Setup.exe"),
            "2.5.1"
        );
        assert!(validate_lan_update_filename("").is_err());
        assert!(validate_lan_update_filename("malware.exe").is_err());
        assert!(validate_lan_update_filename("RustCoreWatch-Setup.msi").is_err());
        assert!(validate_lan_update_filename("RustCoreWatch.exe.txt").is_err());
    }

    #[test]
    fn lan_update_offer_transfers_encrypted_and_verifies_sha256_over_loopback() {
        struct UpdateCapture {
            offered: Mutex<Option<(PendingLanUpdate, Arc<AtomicBool>)>>,
        }
        impl MeshHostCallbacks for UpdateCapture {
            fn local_telemetry(&self) -> PeerTelemetrySnapshot {
                PeerTelemetrySnapshot::default()
            }
            fn local_diagx_brief(&self) -> RemoteDiagxBrief {
                RemoteDiagxBrief::default()
            }
            fn on_forwarded_alert(&self, _p: &str, _r: &str, _s: &str, _m: &str) {}
            fn on_sync_request(
                &self,
                _p: &str,
                _rgb: Option<&str>,
                _prof: Option<&str>,
            ) -> Result<String, String> {
                Ok("ok".into())
            }
            fn on_clipboard_received(&self, _p: &str, _t: &str) -> Result<(), String> {
                Ok(())
            }
            fn on_file_received(&self, _p: &str, _path: &Path) {}
            fn on_update_offered(&self, update: &PendingLanUpdate, cancel: Arc<AtomicBool>) {
                *self.offered.lock().unwrap() = Some((update.clone(), cancel));
            }
        }

        let dir_a = tempfile::tempdir().unwrap();
        let dir_b = tempfile::tempdir().unwrap();
        let cap_b = Arc::new(UpdateCapture {
            offered: Mutex::new(None),
        });
        let node_a = LanMeshEngine::open_with_ports(Some(dir_a.path()), 0, 0, Arc::new(DummyCallbacks));
        let node_b = LanMeshEngine::open_with_ports(Some(dir_b.path()), 0, 0, cap_b.clone());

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
        node_a
            .execute(LanMeshAction::ConfirmPair {
                host: "127.0.0.1".into(),
                port: state_b.tcp_port,
                pin,
            })
            .unwrap();

        let fake_setup = dir_a.path().join("RustCoreWatch-2.4.0-beta.8-Setup.exe");
        let payload: Vec<u8> = (0..(512 * 1024)).map(|i| (i % 251) as u8).collect();
        let expected_sha = sha256_hex(&payload);
        fs::write(&fake_setup, &payload).unwrap();

        // Denied while allow_workspace is false
        let denied = node_a.execute(LanMeshAction::PushUpdate {
            node_id: state_b.node_id.clone(),
            installer_path: fake_setup.to_string_lossy().into_owned(),
        });
        assert!(denied.is_err());
        assert!(node_b.pending_update().is_none());

        // Succeeds once allow_workspace is enabled
        node_b
            .execute(LanMeshAction::UpdatePermissions {
                node_id: state_a.node_id,
                allow_telemetry: true,
                allow_workspace: true,
                allow_alert_forwarding: false,
            })
            .unwrap();
        let (_, msg) = node_a
            .execute(LanMeshAction::PushUpdate {
                node_id: state_b.node_id,
                installer_path: fake_setup.to_string_lossy().into_owned(),
            })
            .unwrap();
        assert!(msg.contains("RustCoreWatch-2.4.0-beta.8-Setup.exe"));

        let pending = node_b.pending_update().expect("pending update staged");
        assert_eq!(pending.sha256, expected_sha);
        assert_eq!(pending.version, "2.4.0-beta.8");
        assert_eq!(pending.size_bytes, payload.len() as u64);
        assert!(pending.auto_apply_at_ms.is_some());
        let (_, cancel_flag) = cap_b
            .offered
            .lock()
            .unwrap()
            .clone()
            .expect("on_update_offered called");
        assert!(!cancel_flag.load(Ordering::Acquire));

        let staged_bytes = fs::read(&pending.saved_path).unwrap();
        assert_eq!(staged_bytes, payload);

        let _ = fs::remove_file(&pending.saved_path);
        node_b.execute(LanMeshAction::DismissPendingUpdate).unwrap();
        assert!(cancel_flag.load(Ordering::Acquire));
        assert!(node_b.pending_update().is_none());

        node_a.stop();
        node_b.stop();
    }
}
