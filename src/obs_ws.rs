use crate::secrets;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    net::{TcpStream, ToSocketAddrs},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const OBS_CONFIG_FILE: &str = "creator-obs.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ObsConfig {
    #[serde(default = "default_host")]
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub has_password: bool,
    #[serde(default)]
    pub auto_on_air_enabled: bool,
    #[serde(default = "default_true")]
    pub auto_quiet_fans: bool,
    #[serde(default = "default_true")]
    pub auto_key_lights: bool,
    #[serde(default = "default_true")]
    pub auto_streamer_mode: bool,
    #[serde(default = "default_quiet_preset")]
    pub quiet_thermal_preset: String,
}

impl Default for ObsConfig {
    fn default() -> Self {
        Self {
            host: default_host(),
            port: default_port(),
            password: None,
            has_password: false,
            auto_on_air_enabled: false,
            auto_quiet_fans: true,
            auto_key_lights: true,
            auto_streamer_mode: true,
            quiet_thermal_preset: default_quiet_preset(),
        }
    }
}

fn default_host() -> String {
    "127.0.0.1".into()
}
fn default_port() -> u16 {
    4455
}
fn default_true() -> bool {
    true
}
fn default_quiet_preset() -> String {
    "silent".into()
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ObsAction {
    GetConfig,
    SaveConfig {
        config: ObsConfig,
    },
    Status,
    SetScene {
        scene_name: String,
    },
    SetSceneItemEnabled {
        scene_name: String,
        scene_item_id: i64,
        enabled: bool,
    },
    SetInputMute {
        input_name: String,
        muted: bool,
    },
    SetInputVolume {
        input_name: String,
        volume_mul: f64,
    },
    StreamControl {
        command: String, // start | stop | toggle
    },
    RecordControl {
        command: String, // start | stop | pause | resume | toggle
    },
    SaveReplayBuffer,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ObsResponse {
    pub ok: bool,
    pub message: String,
    pub data: serde_json::Value,
}

pub struct ObsManager {
    file: Option<PathBuf>,
    cfg: Mutex<ObsConfig>,
}

impl ObsManager {
    pub fn open(dir: Option<&Path>) -> Self {
        let file = dir.map(|d| d.join(OBS_CONFIG_FILE));
        let cfg = file
            .as_ref()
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|raw| serde_json::from_str::<ObsConfig>(&raw).ok())
            .unwrap_or_default();
        Self {
            file,
            cfg: Mutex::new(cfg),
        }
    }

    pub fn config_for_ui(&self) -> ObsConfig {
        let mut copy = self.cfg.lock().unwrap_or_else(|e| e.into_inner()).clone();
        copy.has_password = copy
            .password
            .as_deref()
            .is_some_and(|p| !p.trim().is_empty());
        copy.password = None;
        copy
    }

    fn connection_params(&self) -> (String, u16, Option<String>) {
        let guard = self.cfg.lock().unwrap_or_else(|e| e.into_inner());
        let host = if guard.host.trim().is_empty() {
            "127.0.0.1".into()
        } else {
            guard.host.trim().to_owned()
        };
        let port = if guard.port == 0 { 4455 } else { guard.port };
        let pw = guard
            .password
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .and_then(|enc| secrets::unprotect_secret(enc).ok());
        (host, port, pw)
    }

    pub fn execute(&self, action: ObsAction) -> Result<ObsResponse, String> {
        match action {
            ObsAction::GetConfig => Ok(ObsResponse {
                ok: true,
                message: "Loaded OBS WebSocket v5 settings.".into(),
                data: serde_json::to_value(self.config_for_ui()).unwrap_or_default(),
            }),
            ObsAction::SaveConfig { mut config } => {
                let host = config.host.trim();
                if host.is_empty()
                    || !host
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':'))
                {
                    return Err("Invalid OBS WebSocket host.".into());
                }
                config.host = host.to_owned();
                if config.port == 0 {
                    config.port = 4455;
                }
                let mut guard = self.cfg.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(raw_pw) = config.password.take().map(|p| p.trim().to_owned())
                    && !raw_pw.is_empty()
                {
                    config.password = Some(secrets::protect_secret(&raw_pw)?);
                } else {
                    config.password = guard.password.clone();
                }
                config.has_password = config.password.is_some();
                *guard = config;
                if let Some(p) = &self.file {
                    secrets::write_json_atomic(p, &*guard);
                }
                drop(guard);
                Ok(ObsResponse {
                    ok: true,
                    message: "Saved OBS WebSocket v5 configuration (password DPAPI-encrypted)."
                        .into(),
                    data: serde_json::to_value(self.config_for_ui()).unwrap_or_default(),
                })
            }
            ObsAction::Status => {
                let (host, port, pw) = self.connection_params();
                let mut client = ObsWsClient::connect(&host, port, pw.as_deref())?;
                let stats = client.request("GetStats", None).unwrap_or_default();
                let stream = client.request("GetStreamStatus", None).unwrap_or_default();
                let record = client.request("GetRecordStatus", None).unwrap_or_default();
                let replay = client
                    .request("GetReplayBufferStatus", None)
                    .unwrap_or_default();
                let scenes = client.request("GetSceneList", None).unwrap_or_default();
                let inputs_res = client.request("GetInputList", None).unwrap_or_default();

                let current_scene = scenes
                    .get("currentProgramSceneName")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_owned();
                let scene_items = if !current_scene.is_empty() {
                    client
                        .request(
                            "GetSceneItemList",
                            Some(serde_json::json!({ "sceneName": current_scene })),
                        )
                        .ok()
                        .and_then(|v| v.get("sceneItems").cloned())
                        .unwrap_or_else(|| serde_json::json!([]))
                } else {
                    serde_json::json!([])
                };

                // Query audio inputs (mute + volume) up to 16 audio sources
                let mut audio_inputs = Vec::new();
                if let Some(arr) = inputs_res.get("inputs").and_then(|v| v.as_array()) {
                    for inp in arr.iter().take(24) {
                        let name = inp.get("inputName").and_then(|v| v.as_str()).unwrap_or("");
                        let kind = inp.get("inputKind").and_then(|v| v.as_str()).unwrap_or("");
                        if name.is_empty() {
                            continue;
                        }
                        if !(kind.contains("wasapi")
                            || kind.contains("audio")
                            || kind.contains("coreaudio")
                            || kind.contains("pulse"))
                        {
                            continue;
                        }
                        let muted = client
                            .request(
                                "GetInputMute",
                                Some(serde_json::json!({ "inputName": name })),
                            )
                            .ok()
                            .and_then(|v| v.get("inputMuted").and_then(|b| b.as_bool()))
                            .unwrap_or(false);
                        let vol_mul = client
                            .request(
                                "GetInputVolume",
                                Some(serde_json::json!({ "inputName": name })),
                            )
                            .ok()
                            .and_then(|v| v.get("inputVolumeMul").and_then(|f| f.as_f64()))
                            .unwrap_or(1.0);
                        audio_inputs.push(serde_json::json!({
                            "name": name,
                            "kind": kind,
                            "muted": muted,
                            "volumeMul": (vol_mul * 100.0).round() / 100.0,
                        }));
                    }
                }

                let triage = diagnose_obs_health(&stats, &stream);
                let streaming = stream
                    .get("outputActive")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let recording = record
                    .get("outputActive")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let msg = format!(
                    "OBS Connected ({host}:{port}) · Scene: {current_scene} · Stream: {} · Record: {}",
                    if streaming { "LIVE" } else { "Idle" },
                    if recording { "REC" } else { "Idle" }
                );
                Ok(ObsResponse {
                    ok: true,
                    message: msg,
                    data: serde_json::json!({
                        "connected": true,
                        "stats": stats,
                        "stream": stream,
                        "record": record,
                        "replayBuffer": replay,
                        "currentScene": current_scene,
                        "scenes": scenes.get("scenes").cloned().unwrap_or_else(|| serde_json::json!([])),
                        "sceneItems": scene_items,
                        "audioInputs": audio_inputs,
                        "triage": triage,
                    }),
                })
            }
            ObsAction::SetScene { scene_name } => {
                let (host, port, pw) = self.connection_params();
                let mut client = ObsWsClient::connect(&host, port, pw.as_deref())?;
                client.request(
                    "SetCurrentProgramScene",
                    Some(serde_json::json!({ "sceneName": scene_name })),
                )?;
                Ok(ObsResponse {
                    ok: true,
                    message: format!("Switched OBS scene to '{scene_name}'."),
                    data: serde_json::Value::Null,
                })
            }
            ObsAction::SetSceneItemEnabled {
                scene_name,
                scene_item_id,
                enabled,
            } => {
                let (host, port, pw) = self.connection_params();
                let mut client = ObsWsClient::connect(&host, port, pw.as_deref())?;
                client.request(
                    "SetSceneItemEnabled",
                    Some(serde_json::json!({
                        "sceneName": scene_name,
                        "sceneItemId": scene_item_id,
                        "sceneItemEnabled": enabled,
                    })),
                )?;
                Ok(ObsResponse {
                    ok: true,
                    message: format!(
                        "{} source #{scene_item_id} in '{scene_name}'.",
                        if enabled { "Shown" } else { "Hidden" }
                    ),
                    data: serde_json::Value::Null,
                })
            }
            ObsAction::SetInputMute { input_name, muted } => {
                let (host, port, pw) = self.connection_params();
                let mut client = ObsWsClient::connect(&host, port, pw.as_deref())?;
                client.request(
                    "SetInputMute",
                    Some(serde_json::json!({
                        "inputName": input_name,
                        "inputMuted": muted,
                    })),
                )?;
                Ok(ObsResponse {
                    ok: true,
                    message: format!(
                        "{} OBS audio '{}'.",
                        if muted { "Muted" } else { "Unmuted" },
                        input_name
                    ),
                    data: serde_json::Value::Null,
                })
            }
            ObsAction::SetInputVolume {
                input_name,
                volume_mul,
            } => {
                let (host, port, pw) = self.connection_params();
                let mut client = ObsWsClient::connect(&host, port, pw.as_deref())?;
                let clamped = volume_mul.clamp(0.0, 2.0);
                client.request(
                    "SetInputVolume",
                    Some(serde_json::json!({
                        "inputName": input_name,
                        "inputVolumeMul": clamped,
                    })),
                )?;
                Ok(ObsResponse {
                    ok: true,
                    message: format!("Set '{}' volume to {:.0}%.", input_name, clamped * 100.0),
                    data: serde_json::Value::Null,
                })
            }
            ObsAction::StreamControl { command } => {
                let req = match command.trim().to_ascii_lowercase().as_str() {
                    "start" => "StartStream",
                    "stop" => "StopStream",
                    "toggle" => "ToggleStream",
                    _ => return Err("Stream command must be start, stop, or toggle.".into()),
                };
                let (host, port, pw) = self.connection_params();
                let mut client = ObsWsClient::connect(&host, port, pw.as_deref())?;
                let data = client.request(req, None)?;
                Ok(ObsResponse {
                    ok: true,
                    message: format!("Sent {req} to OBS Studio."),
                    data,
                })
            }
            ObsAction::RecordControl { command } => {
                let req = match command.trim().to_ascii_lowercase().as_str() {
                    "start" => "StartRecord",
                    "stop" => "StopRecord",
                    "pause" => "PauseRecord",
                    "resume" => "ResumeRecord",
                    "toggle" => "ToggleRecord",
                    _ => {
                        return Err(
                            "Record command must be start, stop, pause, resume, or toggle.".into(),
                        );
                    }
                };
                let (host, port, pw) = self.connection_params();
                let mut client = ObsWsClient::connect(&host, port, pw.as_deref())?;
                let data = client.request(req, None)?;
                Ok(ObsResponse {
                    ok: true,
                    message: format!("Sent {req} to OBS Studio."),
                    data,
                })
            }
            ObsAction::SaveReplayBuffer => {
                let (host, port, pw) = self.connection_params();
                let mut client = ObsWsClient::connect(&host, port, pw.as_deref())?;
                let data = client.request("SaveReplayBuffer", None)?;
                Ok(ObsResponse {
                    ok: true,
                    message: "Saved OBS Replay Buffer clip!".into(),
                    data,
                })
            }
        }
    }
}

pub fn diagnose_obs_health(
    stats: &serde_json::Value,
    stream: &serde_json::Value,
) -> serde_json::Value {
    let render_total = stats
        .get("renderTotalFrames")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let render_missed = stats
        .get("renderSkippedFrames")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let output_total = stats
        .get("outputTotalFrames")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let output_skipped = stats
        .get("outputSkippedFrames")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let net_dropped = stream
        .get("outputSkippedFrames")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let net_total = stream
        .get("outputTotalFrames")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);

    let pct = |n: u64, d: u64| -> f64 {
        if d > 0 {
            ((n as f64 / d as f64) * 1000.0).round() / 10.0
        } else {
            0.0
        }
    };
    let net_pct = pct(net_dropped, net_total);
    let enc_pct = pct(output_skipped, output_total);
    let rnd_pct = pct(render_missed, render_total);

    let mut findings: Vec<String> = Vec::new();
    let mut severity = "ok";
    if net_pct >= 1.0 {
        severity = "crit";
        findings.push(format!(
            "Network Drops ({net_pct}%): Upload jitter or ingest congestion — check Ethernet, lower bitrate, or run Network Manager diagnostics."
        ));
    }
    if enc_pct >= 1.0 {
        severity = "crit";
        findings.push(format!(
            "Encoding Lag ({enc_pct}%): NVENC/AMF/x264 overloaded — switch to hardware encoder or lower preset (P4–P5)."
        ));
    }
    if rnd_pct >= 1.0 {
        if severity != "crit" {
            severity = "warn";
        }
        findings.push(format!(
            "Rendering Lag ({rnd_pct}%): GPU maxed at 100% — cap in-game FPS or run OBS as Administrator."
        ));
    }
    if findings.is_empty() {
        findings.push(
            "Broadcast pipeline clean — 0 significant network drops, encoding skips, or GPU render misses."
                .into(),
        );
    }

    serde_json::json!({
        "severity": severity,
        "networkDropped": net_dropped,
        "networkDroppedPct": net_pct,
        "encodingSkipped": output_skipped,
        "encodingSkippedPct": enc_pct,
        "renderMissed": render_missed,
        "renderMissedPct": rnd_pct,
        "findings": findings,
    })
}

/// Pure-Rust minimal RFC-6455 WebSocket client tailored for OBS WebSocket v5.
struct ObsWsClient {
    stream: TcpStream,
    next_id: u64,
}

impl ObsWsClient {
    fn connect(host: &str, port: u16, password: Option<&str>) -> Result<Self, String> {
        let addr = format!("{host}:{port}")
            .to_socket_addrs()
            .map_err(|e| format!("Cannot resolve OBS host '{host}:{port}': {e}"))?
            .next()
            .ok_or("OBS host resolved to no addresses.")?;
        let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(2500))
            .map_err(|e| format!("Cannot connect to OBS WebSocket at {host}:{port} (is OBS running with Tools → WebSocket Server enabled?): {e}"))?;
        let _ = stream.set_read_timeout(Some(Duration::from_millis(4000)));
        let _ = stream.set_write_timeout(Some(Duration::from_millis(4000)));

        let key_bytes = make_nonce_16();
        let ws_key = secrets::base64_encode(&key_bytes);
        let handshake = format!(
            "GET / HTTP/1.1\r\nHost: {host}:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {ws_key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
        );
        stream
            .write_all(handshake.as_bytes())
            .map_err(|e| format!("OBS WebSocket handshake write failed: {e}"))?;

        let mut hdr_buf = Vec::with_capacity(512);
        let mut byte = [0u8; 1];
        while !hdr_buf.ends_with(b"\r\n\r\n") && hdr_buf.len() < 8192 {
            stream
                .read_exact(&mut byte)
                .map_err(|e| format!("OBS WebSocket handshake read failed: {e}"))?;
            hdr_buf.push(byte[0]);
        }
        let hdr_str = String::from_utf8_lossy(&hdr_buf);
        if !hdr_str.contains("101") {
            return Err(format!(
                "OBS WebSocket upgrade rejected: {}",
                hdr_str.lines().next().unwrap_or("unknown response")
            ));
        }

        let mut client = Self { stream, next_id: 1 };
        // Step 1: Receive Hello (op 0)
        let hello = client.read_json()?;
        if hello.get("op").and_then(|v| v.as_u64()) != Some(0) {
            return Err("Unexpected OBS WebSocket greeting (expected Hello op 0).".into());
        }
        let mut ident_d = serde_json::json!({
            "rpcVersion": 1,
            "eventSubscriptions": 0
        });
        if let Some(auth_obj) = hello.get("d").and_then(|d| d.get("authentication")) {
            let challenge = auth_obj
                .get("challenge")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let salt = auth_obj.get("salt").and_then(|v| v.as_str()).unwrap_or("");
            let pw = password.ok_or(
                "OBS WebSocket server requires a password — enter it in OBS Connection Settings.",
            )?;
            let auth_str = compute_obs_auth(pw, salt, challenge);
            if let Some(m) = ident_d.as_object_mut() {
                m.insert("authentication".into(), serde_json::json!(auth_str));
            }
        }
        // Step 2: Send Identify (op 1)
        client.send_json(&serde_json::json!({ "op": 1, "d": ident_d }))?;
        // Step 3: Receive Identified (op 2)
        let identified = client.read_json()?;
        if identified.get("op").and_then(|v| v.as_u64()) != Some(2) {
            return Err(
                "OBS WebSocket authentication failed — verify your OBS WebSocket password.".into(),
            );
        }
        Ok(client)
    }

    fn request(
        &mut self,
        request_type: &str,
        request_data: Option<serde_json::Value>,
    ) -> Result<serde_json::Value, String> {
        let req_id = format!("cw-{}", self.next_id);
        self.next_id += 1;
        let mut d = serde_json::json!({
            "requestType": request_type,
            "requestId": req_id,
        });
        if let Some(data) = request_data
            && let Some(m) = d.as_object_mut()
        {
            m.insert("requestData".into(), data);
        }
        self.send_json(&serde_json::json!({ "op": 6, "d": d }))?;

        for _ in 0..16 {
            let msg = self.read_json()?;
            if msg.get("op").and_then(|v| v.as_u64()) != Some(7) {
                continue;
            }
            let resp_d = msg.get("d").cloned().unwrap_or_default();
            if resp_d.get("requestId").and_then(|v| v.as_str()) != Some(req_id.as_str()) {
                continue;
            }
            let ok = resp_d
                .get("requestStatus")
                .and_then(|s| s.get("result"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if !ok {
                let comment = resp_d
                    .get("requestStatus")
                    .and_then(|s| s.get("comment"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("request failed");
                let code = resp_d
                    .get("requestStatus")
                    .and_then(|s| s.get("code"))
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                return Err(format!("OBS {request_type} error ({code}): {comment}"));
            }
            return Ok(resp_d
                .get("responseData")
                .cloned()
                .unwrap_or(serde_json::Value::Null));
        }
        Err(format!(
            "Timed out waiting for OBS response to {request_type}."
        ))
    }

    fn send_json(&mut self, val: &serde_json::Value) -> Result<(), String> {
        let payload = serde_json::to_vec(val).map_err(|e| e.to_string())?;
        let mask = make_mask_4();
        let frame = encode_ws_frame(0x1, &payload, mask);
        self.stream
            .write_all(&frame)
            .map_err(|e| format!("OBS WebSocket send failed: {e}"))
    }

    fn read_json(&mut self) -> Result<serde_json::Value, String> {
        let mut full_payload = Vec::new();
        loop {
            let (fin, opcode, payload) = read_ws_frame(&mut self.stream)?;
            match opcode {
                0x8 => {
                    return Err(
                        "OBS WebSocket closed the connection (check password or OBS status)."
                            .into(),
                    );
                }
                0x9 => {
                    // Ping -> reply with Pong
                    let pong = encode_ws_frame(0xA, &payload, make_mask_4());
                    let _ = self.stream.write_all(&pong);
                    continue;
                }
                0xA => continue,
                0x1 | 0x0 => {
                    full_payload.extend_from_slice(&payload);
                    if fin {
                        break;
                    }
                }
                _ => continue,
            }
        }
        serde_json::from_slice(&full_payload).map_err(|e| format!("Invalid OBS JSON frame: {e}"))
    }
}

pub fn compute_obs_auth(password: &str, salt: &str, challenge: &str) -> String {
    let mut h1 = Sha256::new();
    h1.update(password.as_bytes());
    h1.update(salt.as_bytes());
    let secret = secrets::base64_encode(&h1.finalize());

    let mut h2 = Sha256::new();
    h2.update(secret.as_bytes());
    h2.update(challenge.as_bytes());
    secrets::base64_encode(&h2.finalize())
}

fn encode_ws_frame(opcode: u8, payload: &[u8], mask: [u8; 4]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 14);
    out.push(0x80 | (opcode & 0x0F));
    let len = payload.len();
    if len < 126 {
        out.push(0x80 | (len as u8));
    } else if len <= u16::MAX as usize {
        out.push(0x80 | 126);
        out.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        out.push(0x80 | 127);
        out.extend_from_slice(&(len as u64).to_be_bytes());
    }
    out.extend_from_slice(&mask);
    for (i, b) in payload.iter().enumerate() {
        out.push(b ^ mask[i % 4]);
    }
    out
}

fn read_ws_frame<R: Read>(r: &mut R) -> Result<(bool, u8, Vec<u8>), String> {
    let mut hdr = [0u8; 2];
    r.read_exact(&mut hdr)
        .map_err(|e| format!("OBS WebSocket read failed: {e}"))?;
    let fin = (hdr[0] & 0x80) != 0;
    let opcode = hdr[0] & 0x0F;
    let masked = (hdr[1] & 0x80) != 0;
    let mut len = (hdr[1] & 0x7F) as usize;
    if len == 126 {
        let mut ext = [0u8; 2];
        r.read_exact(&mut ext)
            .map_err(|e| format!("OBS frame length read failed: {e}"))?;
        len = u16::from_be_bytes(ext) as usize;
    } else if len == 127 {
        let mut ext = [0u8; 8];
        r.read_exact(&mut ext)
            .map_err(|e| format!("OBS frame length64 read failed: {e}"))?;
        len = u64::from_be_bytes(ext) as usize;
    }
    if len > 4 * 1024 * 1024 {
        return Err("OBS WebSocket frame exceeded 4 MiB safety cap.".into());
    }
    let mut mask = [0u8; 4];
    if masked {
        r.read_exact(&mut mask)
            .map_err(|e| format!("OBS frame mask read failed: {e}"))?;
    }
    let mut payload = vec![0u8; len];
    r.read_exact(&mut payload)
        .map_err(|e| format!("OBS frame payload read failed: {e}"))?;
    if masked {
        for (i, b) in payload.iter_mut().enumerate() {
            *b ^= mask[i % 4];
        }
    }
    Ok((fin, opcode, payload))
}

fn make_nonce_16() -> [u8; 16] {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut h = Sha256::new();
    h.update(nanos.to_le_bytes());
    h.update(std::process::id().to_le_bytes());
    let digest = h.finalize();
    let mut out = [0u8; 16];
    out.copy_from_slice(&digest[..16]);
    out
}

fn make_mask_4() -> [u8; 4] {
    let n = make_nonce_16();
    [n[0], n[1], n[2], n[3]]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn obs_v5_auth_digest_matches_official_spec_vector() {
        // Official OBS WebSocket v5 protocol specification vector:
        let auth = compute_obs_auth(
            "supersecretpassword",
            "lM1GncleQOaCu9lT1yeUZhFYnqhsLLP1G5lAGo3ixaI=",
            "+IxH4CnCiqpX1rM9scsNynZzbOe4KhDeYcTNS3PDaeY=",
        );
        assert_eq!(auth, "1Ct943GAT+6YQUUX47Ia/ncufilbe6+oD6lY+5kaCu4=");
    }

    #[test]
    fn ws_frame_encode_decode_roundtrip_small_and_medium() {
        for payload in [b"hello obs".as_slice(), &vec![b'A'; 300]] {
            let encoded = encode_ws_frame(0x1, payload, [0x12, 0x34, 0x56, 0x78]);
            let mut cursor = std::io::Cursor::new(encoded);
            let (fin, op, decoded) = read_ws_frame(&mut cursor).unwrap();
            assert!(fin);
            assert_eq!(op, 0x1);
            assert_eq!(decoded, payload);
        }
    }

    #[test]
    fn diagnoses_network_vs_encoding_vs_render_bottlenecks() {
        let diag = diagnose_obs_health(
            &serde_json::json!({
                "renderTotalFrames": 1000, "renderSkippedFrames": 25,
                "outputTotalFrames": 1000, "outputSkippedFrames": 0
            }),
            &serde_json::json!({ "outputTotalFrames": 1000, "outputSkippedFrames": 40 }),
        );
        assert_eq!(diag["severity"], "crit");
        assert_eq!(diag["networkDroppedPct"], 4.0);
        assert_eq!(diag["renderMissedPct"], 2.5);
    }
}
