use crate::{homelab::ServerConnection, secrets};
use serde::{Deserialize, Serialize};
use std::net::IpAddr;

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OpnSenseAction {
    Overview {
        id: String,
    },
    WakeHost {
        id: String,
        mac: String,
        #[serde(default)]
        interface: String,
    },
    ServiceControl {
        id: String,
        service: String,
        command: String, // start | stop | restart
    },
    CheckFirmware {
        id: String,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpnSenseResponse {
    pub ok: bool,
    pub message: String,
    pub data: serde_json::Value,
}

impl OpnSenseAction {
    pub fn node_id(&self) -> &str {
        match self {
            Self::Overview { id }
            | Self::WakeHost { id, .. }
            | Self::ServiceControl { id, .. }
            | Self::CheckFirmware { id } => id.as_str(),
        }
    }
}

pub fn validate_opnsense_host(raw: &str) -> Result<String, String> {
    let host = raw.trim();
    if host.is_empty()
        || host.contains('/')
        || host.contains('?')
        || host.contains('#')
        || host.contains('@')
        || host.contains(' ')
    {
        return Err("Invalid OPNsense host or IP.".into());
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        if crate::lan_mesh::is_private_lan_ip(ip) {
            return Ok(host.to_owned());
        }
        return Err(
            "Refusing to connect to OPNsense over a public IP. Connect via local LAN or WireGuard/Tailscale VPN."
                .into(),
        );
    }
    Ok(host.to_owned())
}

pub fn basic_auth_header(token: &str) -> Result<String, String> {
    let trimmed = token.trim();
    let Some((key, secret)) = trimmed.split_once(':') else {
        return Err(
            "OPNsense token must be in 'API_KEY:API_SECRET' format (generated in System → Access → Users)."
                .into(),
        );
    };
    if key.trim().is_empty() || secret.trim().is_empty() {
        return Err("OPNsense API Key and Secret cannot be empty.".into());
    }
    let creds = format!("{}:{}", key.trim(), secret.trim());
    Ok(format!(
        "Basic {}",
        secrets::base64_encode(creds.as_bytes())
    ))
}

pub fn normalize_mac(raw: &str) -> Result<String, String> {
    let hex: String = raw.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if hex.len() != 12 {
        return Err("MAC address must contain 12 hex digits (e.g. AA:BB:CC:DD:EE:FF).".into());
    }
    let upper = hex.to_ascii_uppercase();
    let pairs = (0..6).map(|i| &upper[i * 2..i * 2 + 2]).collect::<Vec<_>>();
    Ok(pairs.join(":"))
}

fn validate_ident(raw: &str, label: &str) -> Result<String, String> {
    let s = raw.trim();
    if s.is_empty()
        || s.len() > 64
        || !s
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err(format!("Invalid {label}."));
    }
    Ok(s.to_owned())
}

fn base_url(c: &ServerConnection) -> Result<String, String> {
    let host = validate_opnsense_host(&c.host)?;
    let port = if c.port > 0 { c.port } else { 443 };
    let scheme = if port == 80 { "http" } else { "https" };
    Ok(format!("{scheme}://{host}:{port}/api"))
}

fn opn_headers(auth: &str, has_body: bool) -> Vec<(&'static str, &str)> {
    let mut headers = vec![("Authorization", auth), ("Accept", "application/json")];
    if has_body {
        headers.push(("Content-Type", "application/json"));
    }
    headers
}

fn opn_request(
    c: &ServerConnection,
    method: &str,
    api_path: &str,
    body: Option<&[u8]>,
    timeout_ms: i32,
    max_bytes: usize,
) -> Result<serde_json::Value, String> {
    let base = base_url(c)?;
    let auth = basic_auth_header(&c.token)?;
    let url = format!("{base}{api_path}");
    let headers = opn_headers(&auth, body.is_some());
    let resp = secrets::http_request(method, &url, &headers, body, timeout_ms, true, max_bytes)?;
    if resp.status == 401 || resp.status == 403 {
        return Err(format!(
            "OPNsense HTTP {} — check API Key/Secret or user ACL privileges.",
            resp.status
        ));
    }
    if resp.status >= 400 {
        let preview = String::from_utf8_lossy(&resp.body);
        return Err(format!(
            "OPNsense HTTP {} on {api_path}: {}",
            resp.status,
            preview.chars().take(160).collect::<String>()
        ));
    }
    if resp.body.is_empty() {
        return Ok(serde_json::json!({}));
    }
    serde_json::from_slice(&resp.body)
        .map_err(|e| format!("Invalid OPNsense JSON from {api_path}: {e}"))
}

const GRID_SEARCH_BODY: &[u8] = br#"{"current":1,"rowCount":-1,"sort":{},"searchPhrase":""}"#;

fn extract_rows(val: &serde_json::Value) -> Vec<serde_json::Value> {
    if let Some(arr) = val.get("rows").and_then(|v| v.as_array()) {
        return arr.clone();
    }
    if let Some(arr) = val.get("items").and_then(|v| v.as_array()) {
        return arr.clone();
    }
    if let Some(arr) = val.as_array() {
        return arr.clone();
    }
    Vec::new()
}

fn opn_search_grid(
    c: &ServerConnection,
    api_path: &str,
    timeout_ms: i32,
    max_bytes: usize,
) -> Result<Vec<serde_json::Value>, String> {
    let post_res = opn_request(
        c,
        "POST",
        api_path,
        Some(GRID_SEARCH_BODY),
        timeout_ms,
        max_bytes,
    );
    if let Ok(ref v) = post_res {
        let rows = extract_rows(v);
        if !rows.is_empty() {
            return Ok(rows);
        }
    }
    match opn_request(c, "GET", api_path, None, timeout_ms, max_bytes) {
        Ok(v) => Ok(extract_rows(&v)),
        Err(_) => match post_res {
            Ok(_) => Ok(Vec::new()),
            Err(e) => Err(e),
        },
    }
}

fn fetch_dhcp_leases(c: &ServerConnection) -> Result<Vec<serde_json::Value>, String> {
    let mut any_ok = false;
    let mut last_err = None;
    for path in [
        "/dnsmasq/leases/search",
        "/kea/leases4/search",
        "/dhcpv4/leases/searchLease",
    ] {
        match opn_search_grid(c, path, 4000, 512 * 1024) {
            Ok(rows) => {
                any_ok = true;
                if !rows.is_empty() {
                    return Ok(rows);
                }
            }
            Err(e) => last_err = Some(e),
        }
    }
    if any_ok {
        Ok(Vec::new())
    } else {
        Err(last_err.unwrap_or_else(|| "No OPNsense DHCP lease endpoint responded.".into()))
    }
}

pub fn probe_summary(
    c: &ServerConnection,
) -> (bool, Option<u64>, String, Option<serde_json::Value>) {
    if let Err(e) = validate_opnsense_host(&c.host) {
        return (false, None, e, None);
    }
    let started = std::time::Instant::now();
    match opn_request(c, "GET", "/core/firmware/status", None, 4000, 64 * 1024) {
        Ok(fw) => {
            let ms = started.elapsed().as_millis() as u64;
            let ver = fw
                .get("product_version")
                .or_else(|| fw.get("product").and_then(|p| p.get("product_version")))
                .and_then(|v| v.as_str())
                .unwrap_or("OPNsense")
                .to_owned();
            let status = fw
                .get("status_msg")
                .and_then(|v| v.as_str())
                .unwrap_or("Connected");
            (
                true,
                Some(ms),
                format!("{ver} · {status}"),
                Some(serde_json::json!({ "version": ver })),
            )
        }
        Err(e) => (false, None, e, None),
    }
}

pub fn execute(c: &ServerConnection, action: OpnSenseAction) -> Result<OpnSenseResponse, String> {
    match action {
        OpnSenseAction::Overview { .. } => {
            let (fw_res, gw_res, wg_res, wol_res, svc_res, dhcp_res) = std::thread::scope(|s| {
                let h_fw = s.spawn(|| {
                    opn_request(c, "GET", "/core/firmware/status", None, 5000, 128 * 1024)
                });
                let h_gw = s.spawn(|| {
                    opn_request(c, "GET", "/routes/gateway/status", None, 4000, 128 * 1024)
                });
                let h_wg = s.spawn(|| {
                    opn_request(c, "GET", "/wireguard/service/show", None, 4000, 256 * 1024)
                });
                let h_wol = s
                    .spawn(|| opn_request(c, "GET", "/wol/wol/searchHost", None, 4000, 256 * 1024));
                let h_svc = s.spawn(|| opn_search_grid(c, "/core/service/search", 4000, 256 * 1024));
                let h_dhcp = s.spawn(|| fetch_dhcp_leases(c));
                (
                    h_fw.join().unwrap_or_else(|_| Err("Thread failed".into())),
                    h_gw.join().unwrap_or_else(|_| Err("Thread failed".into())),
                    h_wg.join().unwrap_or_else(|_| Err("Thread failed".into())),
                    h_wol.join().unwrap_or_else(|_| Err("Thread failed".into())),
                    h_svc.join().unwrap_or_else(|_| Err("Thread failed".into())),
                    h_dhcp
                        .join()
                        .unwrap_or_else(|_| Err("Thread failed".into())),
                )
            });

            // Require at least one endpoint to succeed cleanly
            if fw_res.is_err()
                && gw_res.is_err()
                && wol_res.is_err()
                && svc_res.is_err()
                && wg_res.is_err()
            {
                return Err(fw_res
                    .err()
                    .unwrap_or_else(|| "Failed contacting OPNsense API.".into()));
            }

            let fw = fw_res.unwrap_or_else(|_| serde_json::json!({}));
            let gateways = gw_res
                .as_ref()
                .ok()
                .and_then(|v| v.get("items").or_else(|| v.get("rows")))
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let wg_rows = wg_res.as_ref().ok().map(extract_rows).unwrap_or_default();
            let wol_hosts = wol_res.as_ref().ok().map(extract_rows).unwrap_or_default();
            let services_error = svc_res.as_ref().err().cloned();
            let leases_error = dhcp_res.as_ref().err().cloned();
            let services = svc_res.unwrap_or_default();
            let leases = dhcp_res.unwrap_or_default();

            let version = fw
                .get("product_version")
                .or_else(|| fw.get("product").and_then(|p| p.get("product_version")))
                .and_then(|v| v.as_str())
                .unwrap_or("—")
                .to_owned();
            let status_msg = fw
                .get("status_msg")
                .and_then(|v| v.as_str())
                .unwrap_or("Connected")
                .to_owned();

            let msg = format!(
                "{}: OPNsense {version} · {} gateway(s) · {} WireGuard peer(s) · {} WoL host(s)",
                c.name,
                gateways.len(),
                wg_rows.len(),
                wol_hosts.len()
            );

            Ok(OpnSenseResponse {
                ok: true,
                message: msg,
                data: serde_json::json!({
                    "serverName": c.name,
                    "host": c.host,
                    "port": c.port,
                    "version": version,
                    "statusMsg": status_msg,
                    "gateways": gateways,
                    "wireguard": wg_rows,
                    "wolHosts": wol_hosts,
                    "services": services,
                    "servicesError": services_error,
                    "leases": leases,
                    "leasesError": leases_error,
                }),
            })
        }
        OpnSenseAction::WakeHost { mac, interface, .. } => {
            let clean_mac = normalize_mac(&mac)?;
            let iface = if interface.trim().is_empty() {
                "lan".to_owned()
            } else {
                validate_ident(&interface, "OPNsense interface")?
            };
            let payload = serde_json::json!({
                "wake": {
                    "interface": iface,
                    "mac": clean_mac,
                }
            })
            .to_string();
            let res = opn_request(
                c,
                "POST",
                "/wol/wol/set",
                Some(payload.as_bytes()),
                5000,
                64 * 1024,
            )?;
            Ok(OpnSenseResponse {
                ok: true,
                message: format!(
                    "Sent Wake-on-LAN packet to {clean_mac} via {} ({iface}).",
                    c.name
                ),
                data: res,
            })
        }
        OpnSenseAction::ServiceControl {
            service, command, ..
        } => {
            let svc = validate_ident(&service, "OPNsense service")?;
            let cmd = match command.trim().to_ascii_lowercase().as_str() {
                "start" => "start",
                "stop" => "stop",
                "restart" => "restart",
                _ => return Err("Service command must be start, stop, or restart.".into()),
            };
            let path = format!("/core/service/{cmd}/{svc}");
            let res = opn_request(c, "POST", &path, Some(b"{}"), 8000, 64 * 1024)?;
            Ok(OpnSenseResponse {
                ok: true,
                message: format!("OPNsense service '{svc}': {cmd} issued on {}.", c.name),
                data: res,
            })
        }
        OpnSenseAction::CheckFirmware { .. } => {
            let res = opn_request(c, "GET", "/core/firmware/status", None, 8000, 128 * 1024)?;
            let msg = res
                .get("status_msg")
                .and_then(|v| v.as_str())
                .unwrap_or("Firmware status checked.")
                .to_owned();
            Ok(OpnSenseResponse {
                ok: true,
                message: format!("{}: {msg}", c.name),
                data: res,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_opnsense_hosts_and_basic_auth() {
        assert!(validate_opnsense_host("192.168.1.1").is_ok());
        assert!(validate_opnsense_host("10.10.0.1").is_ok());
        assert!(validate_opnsense_host("100.64.1.5").is_ok());
        assert!(validate_opnsense_host("8.8.8.8").is_err());
        assert!(validate_opnsense_host("opnsense.local").is_ok());

        let auth = basic_auth_header("myKey:mySecret").unwrap();
        assert!(auth.starts_with("Basic "));
        assert!(basic_auth_header("missing_colon").is_err());
    }

    #[test]
    fn normalizes_wol_mac_addresses() {
        assert_eq!(
            normalize_mac("aa-bb-cc-dd-ee-ff").unwrap(),
            "AA:BB:CC:DD:EE:FF"
        );
        assert_eq!(normalize_mac("112233445566").unwrap(), "11:22:33:44:55:66");
        assert!(normalize_mac("1234").is_err());
    }

    #[test]
    fn omits_content_type_header_without_request_body() {
        let get_headers = opn_headers("Basic abc", false);
        assert!(!get_headers.iter().any(|(k, _)| *k == "Content-Type"));
        assert!(
            get_headers
                .iter()
                .any(|(k, v)| *k == "Accept" && *v == "application/json")
        );

        let post_headers = opn_headers("Basic abc", true);
        assert!(
            post_headers
                .iter()
                .any(|(k, v)| *k == "Content-Type" && *v == "application/json")
        );
    }

    #[test]
    fn extracts_rows_from_opnsense_grid_payloads() {
        let from_rows = serde_json::json!({ "total": 1, "rows": [{ "id": "unbound" }] });
        let from_items = serde_json::json!({ "items": [{ "name": "WAN_DHCP" }] });
        let from_arr = serde_json::json!([{ "id": "dnsmasq" }]);
        let empty = serde_json::json!({ "status": "ok" });

        assert_eq!(extract_rows(&from_rows).len(), 1);
        assert_eq!(extract_rows(&from_items).len(), 1);
        assert_eq!(extract_rows(&from_arr).len(), 1);
        assert!(extract_rows(&empty).is_empty());
    }
}
