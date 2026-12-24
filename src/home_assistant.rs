use crate::{homelab::ServerConnection, secrets};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};

const HA_RULES_FILE: &str = "ha-profile-rules.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HaProfileRule {
    pub id: String,
    pub enabled: bool,
    pub profile_id: String, // e.g. "gaming" | "work" | "night" | "normal"
    pub server_id: String,
    pub entity_id: String,
    pub action: String, // turn_on | turn_off | toggle | trigger
    #[serde(default)]
    pub label: String,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HomeAssistantAction {
    Overview {
        id: String,
    },
    ToggleEntity {
        id: String,
        entity_id: String,
    },
    SetEntityState {
        id: String,
        entity_id: String,
        turn_on: bool,
    },
    SetLight {
        id: String,
        entity_id: String,
        brightness_pct: Option<u8>,
        rgb_color: Option<[u8; 3]>,
        color_temp_kelvin: Option<u32>,
    },
    SetClimate {
        id: String,
        entity_id: String,
        temperature: Option<f64>,
        hvac_mode: Option<String>,
    },
    SetFanSpeed {
        id: String,
        entity_id: String,
        percentage: u8,
    },
    TriggerEntity {
        id: String,
        entity_id: String,
    },
    CallService {
        id: String,
        domain: String,
        service: String,
        service_data: serde_json::Value,
    },
    ListRules,
    SaveRule {
        rule: HaProfileRule,
    },
    DeleteRule {
        rule_id: String,
    },
    TestRule {
        rule_id: String,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeAssistantResponse {
    pub ok: bool,
    pub message: String,
    pub data: serde_json::Value,
}

pub struct HaRuleStore {
    file: Option<PathBuf>,
    rules: Mutex<Vec<HaProfileRule>>,
}

impl HaRuleStore {
    pub fn open(dir: Option<&Path>) -> Self {
        let file = dir.map(|d| d.join(HA_RULES_FILE));
        let rules = file
            .as_ref()
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|raw| serde_json::from_str::<Vec<HaProfileRule>>(&raw).ok())
            .unwrap_or_default();
        Self {
            file,
            rules: Mutex::new(rules),
        }
    }

    pub fn list(&self) -> Vec<HaProfileRule> {
        self.rules.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn save(&self, mut rule: HaProfileRule) -> Result<Vec<HaProfileRule>, String> {
        validate_entity_id(&rule.entity_id)?;
        rule.profile_id = rule.profile_id.trim().to_ascii_lowercase();
        if rule.profile_id.is_empty() || rule.server_id.trim().is_empty() {
            return Err("Profile ID and Home Assistant server are required.".into());
        }
        rule.action = match rule.action.trim().to_ascii_lowercase().as_str() {
            "turn_on" | "turn_off" | "toggle" | "trigger" => {
                rule.action.trim().to_ascii_lowercase()
            }
            _ => "turn_on".into(),
        };
        if rule.id.trim().is_empty() {
            rule.id = format!("harule-{}", now_ms());
        }
        let mut guard = self.rules.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = guard.iter_mut().find(|r| r.id == rule.id) {
            *existing = rule;
        } else {
            guard.push(rule);
        }
        if let Some(p) = &self.file {
            secrets::write_json_atomic(p, &*guard);
        }
        Ok(guard.clone())
    }

    pub fn delete(&self, rule_id: &str) -> Result<Vec<HaProfileRule>, String> {
        let mut guard = self.rules.lock().unwrap_or_else(|e| e.into_inner());
        let before = guard.len();
        guard.retain(|r| r.id != rule_id);
        if guard.len() == before {
            return Err("Automation rule not found.".into());
        }
        if let Some(p) = &self.file {
            secrets::write_json_atomic(p, &*guard);
        }
        Ok(guard.clone())
    }

    pub fn matching_rules(&self, profile_id: &str) -> Vec<HaProfileRule> {
        let pid = profile_id.trim().to_ascii_lowercase();
        self.list()
            .into_iter()
            .filter(|r| r.enabled && r.profile_id == pid)
            .collect()
    }
}

impl HomeAssistantAction {
    pub fn node_id(&self) -> Option<&str> {
        match self {
            Self::Overview { id }
            | Self::ToggleEntity { id, .. }
            | Self::SetEntityState { id, .. }
            | Self::SetLight { id, .. }
            | Self::SetClimate { id, .. }
            | Self::SetFanSpeed { id, .. }
            | Self::TriggerEntity { id, .. }
            | Self::CallService { id, .. } => Some(id.as_str()),
            Self::ListRules
            | Self::SaveRule { .. }
            | Self::DeleteRule { .. }
            | Self::TestRule { .. } => None,
        }
    }
}

pub fn execute_rule(c: &ServerConnection, rule: &HaProfileRule) -> Result<String, String> {
    let eid = validate_entity_id(&rule.entity_id)?;
    let (domain, service) = match rule.action.as_str() {
        "turn_off" => ("homeassistant", "turn_off"),
        "toggle" => ("homeassistant", "toggle"),
        "trigger" => {
            if eid.starts_with("scene.") {
                ("scene", "turn_on")
            } else if eid.starts_with("script.") {
                ("script", "turn_on")
            } else if eid.starts_with("automation.") {
                ("automation", "trigger")
            } else {
                ("homeassistant", "turn_on")
            }
        }
        _ => ("homeassistant", "turn_on"),
    };
    let _ = ha_post_json(
        c,
        &format!("/services/{domain}/{service}"),
        &serde_json::json!({ "entity_id": eid }),
        5000,
    )?;
    Ok(format!(
        "Triggered Home Assistant {domain}.{service} on {eid}."
    ))
}

pub fn execute(
    c: Option<&ServerConnection>,
    rules: &HaRuleStore,
    action: HomeAssistantAction,
) -> Result<HomeAssistantResponse, String> {
    match action {
        HomeAssistantAction::ListRules => {
            let list = rules.list();
            Ok(HomeAssistantResponse {
                ok: true,
                message: format!("Loaded {} Home Assistant profile rule(s).", list.len()),
                data: serde_json::json!({ "rules": list }),
            })
        }
        HomeAssistantAction::SaveRule { rule } => {
            let list = rules.save(rule)?;
            Ok(HomeAssistantResponse {
                ok: true,
                message: "Saved Home Assistant profile automation rule.".into(),
                data: serde_json::json!({ "rules": list }),
            })
        }
        HomeAssistantAction::DeleteRule { rule_id } => {
            let list = rules.delete(&rule_id)?;
            Ok(HomeAssistantResponse {
                ok: true,
                message: "Removed Home Assistant profile rule.".into(),
                data: serde_json::json!({ "rules": list }),
            })
        }
        HomeAssistantAction::TestRule { rule_id } => {
            let rule = rules
                .list()
                .into_iter()
                .find(|r| r.id == rule_id)
                .ok_or("Rule not found.")?;
            let conn = c.ok_or("Home Assistant server connection for this rule was not found.")?;
            let msg = execute_rule(conn, &rule)?;
            Ok(HomeAssistantResponse {
                ok: true,
                message: msg,
                data: serde_json::Value::Null,
            })
        }
        other => {
            let conn = c.ok_or("Home Assistant server connection not found.")?;
            execute_api(conn, other)
        }
    }
}

fn execute_api(
    c: &ServerConnection,
    action: HomeAssistantAction,
) -> Result<HomeAssistantResponse, String> {
    match action {
        HomeAssistantAction::Overview { .. } => {
            let cfg = ha_get(c, "/config", 5000, 128 * 1024)?;
            let states_raw = ha_get(c, "/states", 8000, 4 * 1024 * 1024)?;
            let entities = parse_entities(&states_raw);

            let mut counts = serde_json::Map::new();
            let mut active_lights = 0u64;
            let mut active_switches = 0u64;
            let mut total_power_w = 0.0f64;
            let mut power_sensors = 0u64;

            for e in &entities {
                let dom = e["domain"].as_str().unwrap_or("other");
                let prev = counts.get(dom).and_then(|v| v.as_u64()).unwrap_or(0);
                counts.insert(dom.to_owned(), serde_json::json!(prev + 1));
                if dom == "light" && e["state"].as_str() == Some("on") {
                    active_lights += 1;
                }
                if dom == "switch" && e["state"].as_str() == Some("on") {
                    active_switches += 1;
                }
                if dom == "sensor"
                    && e["deviceClass"].as_str() == Some("power")
                    && e["unit"].as_str() == Some("W")
                    && let Some(w) = e["state"].as_str().and_then(|s| s.parse::<f64>().ok())
                    && w.is_finite()
                    && w >= 0.0
                {
                    total_power_w += w;
                    power_sensors += 1;
                }
            }

            let loc = cfg
                .get("location_name")
                .and_then(|v| v.as_str())
                .unwrap_or(&c.name);
            let version = cfg.get("version").and_then(|v| v.as_str()).unwrap_or("");
            let msg = format!(
                "{loc} (HA {version}): {} entities · {active_lights} light(s) on · {active_switches} switch(es) on",
                entities.len()
            );

            Ok(HomeAssistantResponse {
                ok: true,
                message: msg,
                data: serde_json::json!({
                    "serverName": c.name,
                    "host": c.host,
                    "port": c.port,
                    "config": {
                        "locationName": loc,
                        "version": version,
                        "timeZone": cfg.get("time_zone").and_then(|v| v.as_str()).unwrap_or(""),
                        "state": cfg.get("state").and_then(|v| v.as_str()).unwrap_or("RUNNING"),
                        "tempUnit": cfg.get("unit_system").and_then(|u| u.get("temperature")).and_then(|v| v.as_str()).unwrap_or("°C"),
                    },
                    "summary": {
                        "totalEntities": entities.len(),
                        "activeLights": active_lights,
                        "activeSwitches": active_switches,
                        "powerSensors": power_sensors,
                        "totalPowerW": (total_power_w * 10.0).round() / 10.0,
                        "domainCounts": counts,
                    },
                    "entities": entities,
                }),
            })
        }
        HomeAssistantAction::ToggleEntity { entity_id, .. } => {
            let eid = validate_entity_id(&entity_id)?;
            let res = ha_post_json(
                c,
                "/services/homeassistant/toggle",
                &serde_json::json!({ "entity_id": eid }),
                6000,
            )?;
            Ok(HomeAssistantResponse {
                ok: true,
                message: format!("Toggled {eid}."),
                data: res,
            })
        }
        HomeAssistantAction::SetEntityState {
            entity_id, turn_on, ..
        } => {
            let eid = validate_entity_id(&entity_id)?;
            let svc = if turn_on { "turn_on" } else { "turn_off" };
            let res = ha_post_json(
                c,
                &format!("/services/homeassistant/{svc}"),
                &serde_json::json!({ "entity_id": eid }),
                6000,
            )?;
            Ok(HomeAssistantResponse {
                ok: true,
                message: format!("Turned {} {eid}.", if turn_on { "ON" } else { "OFF" }),
                data: res,
            })
        }
        HomeAssistantAction::SetLight {
            entity_id,
            brightness_pct,
            rgb_color,
            color_temp_kelvin,
            ..
        } => {
            let eid = validate_entity_id(&entity_id)?;
            let mut body = serde_json::json!({ "entity_id": eid });
            if let Some(obj) = body.as_object_mut() {
                if let Some(pct) = brightness_pct {
                    obj.insert("brightness_pct".into(), serde_json::json!(pct.min(100)));
                }
                if let Some(rgb) = rgb_color {
                    obj.insert("rgb_color".into(), serde_json::json!(rgb));
                }
                if let Some(k) = color_temp_kelvin {
                    obj.insert(
                        "color_temp_kelvin".into(),
                        serde_json::json!(k.clamp(1500, 9000)),
                    );
                }
            }
            let res = ha_post_json(c, "/services/light/turn_on", &body, 6000)?;
            Ok(HomeAssistantResponse {
                ok: true,
                message: format!("Updated light {eid}."),
                data: res,
            })
        }
        HomeAssistantAction::SetClimate {
            entity_id,
            temperature,
            hvac_mode,
            ..
        } => {
            let eid = validate_entity_id(&entity_id)?;
            let mut last = serde_json::Value::Null;
            if let Some(mode) = hvac_mode
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                validate_domain_or_service(mode, "HVAC mode")?;
                last = ha_post_json(
                    c,
                    "/services/climate/set_hvac_mode",
                    &serde_json::json!({ "entity_id": eid, "hvac_mode": mode }),
                    6000,
                )?;
            }
            if let Some(temp) = temperature {
                if !(4.0..=105.0).contains(&temp) {
                    return Err("Target temperature out of valid range.".into());
                }
                last = ha_post_json(
                    c,
                    "/services/climate/set_temperature",
                    &serde_json::json!({ "entity_id": eid, "temperature": temp }),
                    6000,
                )?;
            }
            Ok(HomeAssistantResponse {
                ok: true,
                message: format!("Updated climate {eid}."),
                data: last,
            })
        }
        HomeAssistantAction::SetFanSpeed {
            entity_id,
            percentage,
            ..
        } => {
            let eid = validate_entity_id(&entity_id)?;
            let pct = percentage.min(100);
            let res = ha_post_json(
                c,
                "/services/fan/set_percentage",
                &serde_json::json!({ "entity_id": eid, "percentage": pct }),
                6000,
            )?;
            Ok(HomeAssistantResponse {
                ok: true,
                message: format!("Set fan {eid} to {pct}%."),
                data: res,
            })
        }
        HomeAssistantAction::TriggerEntity { entity_id, .. } => {
            let eid = validate_entity_id(&entity_id)?;
            let (dom, svc) = if eid.starts_with("scene.") {
                ("scene", "turn_on")
            } else if eid.starts_with("script.") {
                ("script", "turn_on")
            } else if eid.starts_with("automation.") {
                ("automation", "trigger")
            } else if eid.starts_with("button.") {
                ("button", "press")
            } else {
                ("homeassistant", "turn_on")
            };
            let res = ha_post_json(
                c,
                &format!("/services/{dom}/{svc}"),
                &serde_json::json!({ "entity_id": eid }),
                6000,
            )?;
            Ok(HomeAssistantResponse {
                ok: true,
                message: format!("Triggered {eid}."),
                data: res,
            })
        }
        HomeAssistantAction::CallService {
            domain,
            service,
            service_data,
            ..
        } => {
            let dom = validate_domain_or_service(&domain, "domain")?;
            let svc = validate_domain_or_service(&service, "service")?;
            let res = ha_post_json(c, &format!("/services/{dom}/{svc}"), &service_data, 8000)?;
            Ok(HomeAssistantResponse {
                ok: true,
                message: format!("Called Home Assistant service {dom}.{svc}."),
                data: res,
            })
        }
        HomeAssistantAction::ListRules
        | HomeAssistantAction::SaveRule { .. }
        | HomeAssistantAction::DeleteRule { .. }
        | HomeAssistantAction::TestRule { .. } => unreachable!(),
    }
}

pub fn probe_summary(
    c: &ServerConnection,
) -> (bool, Option<u64>, String, Option<serde_json::Value>) {
    let url = ha_url(c, "/config");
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
            let cfg = serde_json::from_slice::<serde_json::Value>(&resp.body).unwrap_or_default();
            let loc = cfg
                .get("location_name")
                .and_then(|v| v.as_str())
                .unwrap_or("Home Assistant");
            let ver = cfg.get("version").and_then(|v| v.as_str()).unwrap_or("");
            let summary = format!("Home Assistant OK ({ms} ms) · {loc} · v{ver}");
            let tel = serde_json::json!({
                "kind": "homeassistant",
                "locationName": loc,
                "version": ver,
            });
            (true, Some(ms), summary, Some(tel))
        }
        Ok(resp) if resp.status == 401 || resp.status == 403 => (
            false,
            Some(resp.elapsed_ms),
            format!(
                "Home Assistant Auth Failed (HTTP {}) — check Long-Lived Access Token",
                resp.status
            ),
            None,
        ),
        Ok(resp) => (
            false,
            Some(resp.elapsed_ms),
            format!("Home Assistant HTTP {}", resp.status),
            None,
        ),
        Err(e) => (
            false,
            None,
            format!("Home Assistant unreachable ({e})"),
            None,
        ),
    }
}

fn ha_url(c: &ServerConnection, api_path: &str) -> String {
    let scheme = if c.port == 443 || c.port == 8443 {
        "https"
    } else {
        "http"
    };
    format!("{scheme}://{}:{}/api{api_path}", c.host, c.port)
}

fn ha_get(
    c: &ServerConnection,
    api_path: &str,
    timeout_ms: i32,
    max_bytes: usize,
) -> Result<serde_json::Value, String> {
    let url = ha_url(c, api_path);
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
    decode_ha_response("GET", api_path, &resp)
}

fn ha_post_json(
    c: &ServerConnection,
    api_path: &str,
    body: &serde_json::Value,
    timeout_ms: i32,
) -> Result<serde_json::Value, String> {
    let url = ha_url(c, api_path);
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
    decode_ha_response("POST", api_path, &resp)
}

fn decode_ha_response(
    method: &str,
    api_path: &str,
    resp: &secrets::HttpResponse,
) -> Result<serde_json::Value, String> {
    if !(200..300).contains(&resp.status) {
        let txt = String::from_utf8_lossy(&resp.body);
        let snippet: String = txt.chars().take(180).collect();
        if resp.status == 401 || resp.status == 403 {
            return Err(format!(
                "Home Assistant HTTP {} ({method} {api_path}) — check Long-Lived Access Token",
                resp.status
            ));
        }
        return Err(format!(
            "Home Assistant HTTP {} ({method} {api_path}) — {}",
            resp.status,
            snippet.trim()
        ));
    }
    if resp.body.is_empty() {
        return Ok(serde_json::Value::Null);
    }
    serde_json::from_slice::<serde_json::Value>(&resp.body)
        .map_err(|e| format!("Invalid Home Assistant JSON for {api_path}: {e}"))
}

fn parse_entities(raw: &serde_json::Value) -> Vec<serde_json::Value> {
    const INTERESTING_DOMAINS: &[&str] = &[
        "light",
        "switch",
        "scene",
        "script",
        "automation",
        "climate",
        "fan",
        "cover",
        "media_player",
        "lock",
        "button",
        "input_boolean",
        "sensor",
        "binary_sensor",
    ];
    let mut out: Vec<serde_json::Value> = raw
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|e| {
                    let eid = e.get("entity_id").and_then(|v| v.as_str())?;
                    let domain = eid.split('.').next().unwrap_or("");
                    if !INTERESTING_DOMAINS.contains(&domain) {
                        return None;
                    }
                    let attrs = e.get("attributes");
                    let name = attrs
                        .and_then(|a| a.get("friendly_name"))
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or(eid);
                    let state = e.get("state").and_then(|v| v.as_str()).unwrap_or("unknown");
                    let unit = attrs
                        .and_then(|a| a.get("unit_of_measurement"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let device_class = attrs
                        .and_then(|a| a.get("device_class"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let brightness_pct = attrs
                        .and_then(|a| a.get("brightness"))
                        .and_then(|v| v.as_f64())
                        .map(|b| ((b / 255.0) * 100.0).round() as u64);
                    let percentage = attrs
                        .and_then(|a| a.get("percentage"))
                        .and_then(|v| v.as_u64());
                    let current_temp = attrs
                        .and_then(|a| a.get("current_temperature"))
                        .and_then(|v| v.as_f64());
                    let target_temp = attrs
                        .and_then(|a| a.get("temperature"))
                        .and_then(|v| v.as_f64());
                    let hvac_modes = attrs
                        .and_then(|a| a.get("hvac_modes"))
                        .cloned()
                        .unwrap_or_else(|| serde_json::json!([]));
                    let hvac_action = attrs
                        .and_then(|a| a.get("hvac_action"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let rgb_color = attrs.and_then(|a| a.get("rgb_color")).cloned();
                    Some(serde_json::json!({
                        "entityId": eid,
                        "domain": domain,
                        "name": name,
                        "state": state,
                        "unit": unit,
                        "deviceClass": device_class,
                        "brightnessPct": brightness_pct,
                        "percentage": percentage,
                        "currentTemp": current_temp,
                        "targetTemp": target_temp,
                        "hvacModes": hvac_modes,
                        "hvacAction": hvac_action,
                        "rgbColor": rgb_color,
                        "lastChanged": e.get("last_changed").and_then(|v| v.as_str()).unwrap_or(""),
                    }))
                })
                .collect()
        })
        .unwrap_or_default();

    out.sort_by(|a, b| {
        let rank = |d: &str| match d {
            "light" => 0,
            "switch" | "input_boolean" => 1,
            "climate" | "fan" => 2,
            "scene" | "script" | "button" => 3,
            "automation" => 4,
            "media_player" | "cover" | "lock" => 5,
            _ => 6,
        };
        let ra = rank(a["domain"].as_str().unwrap_or(""));
        let rb = rank(b["domain"].as_str().unwrap_or(""));
        ra.cmp(&rb).then_with(|| {
            a["name"]
                .as_str()
                .unwrap_or("")
                .cmp(b["name"].as_str().unwrap_or(""))
        })
    });
    out
}

fn validate_entity_id(eid: &str) -> Result<&str, String> {
    let clean = eid.trim();
    let Some((dom, obj)) = clean.split_once('.') else {
        return Err(
            "Entity ID must be in 'domain.object_id' format (e.g. light.office_desk).".into(),
        );
    };
    validate_domain_or_service(dom, "entity domain")?;
    if obj.is_empty()
        || obj.len() > 100
        || !obj
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return Err("Invalid Home Assistant entity object ID.".into());
    }
    Ok(clean)
}

fn validate_domain_or_service<'a>(val: &'a str, label: &str) -> Result<&'a str, String> {
    let clean = val.trim();
    if clean.is_empty()
        || clean.len() > 64
        || !clean
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err(format!("Invalid Home Assistant {label}."));
    }
    Ok(clean)
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ha_entities_and_ranks_controllables_first() {
        let raw = serde_json::json!([
            { "entity_id": "sensor.pc_plug_power", "state": "245.5", "attributes": { "friendly_name": "PC Plug Power", "unit_of_measurement": "W", "device_class": "power" } },
            { "entity_id": "light.office_desk", "state": "on", "attributes": { "friendly_name": "Office Desk", "brightness": 128 } },
            { "entity_id": "scene.gaming_mode", "state": "scening", "attributes": { "friendly_name": "Gaming Mode" } },
            { "entity_id": "zone.home", "state": "1", "attributes": { "friendly_name": "Home" } }
        ]);
        let parsed = parse_entities(&raw);
        assert_eq!(parsed.len(), 3); // zone.home filtered out
        assert_eq!(parsed[0]["entityId"], "light.office_desk");
        assert_eq!(parsed[0]["brightnessPct"], 50);
        assert_eq!(parsed[1]["entityId"], "scene.gaming_mode");
        assert_eq!(parsed[2]["entityId"], "sensor.pc_plug_power");
    }

    #[test]
    fn validates_ha_entity_ids_and_rules_roundtrip() {
        assert!(validate_entity_id("light.office_lamp").is_ok());
        assert!(validate_entity_id("invalid_entity").is_err());
        assert!(validate_entity_id("light.bad/path").is_err());

        let store = HaRuleStore::open(None);
        let saved = store
            .save(HaProfileRule {
                id: String::new(),
                enabled: true,
                profile_id: "gaming".into(),
                server_id: "node-1".into(),
                entity_id: "scene.gaming_lights".into(),
                action: "trigger".into(),
                label: "Dim lights for gaming".into(),
            })
            .unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(store.matching_rules("gaming").len(), 1);
        assert_eq!(store.matching_rules("night").len(), 0);
    }
}
