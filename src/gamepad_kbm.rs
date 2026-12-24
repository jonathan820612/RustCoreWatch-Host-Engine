//! Zero-Injection Gamepad-to-Keyboard/Mouse Profile Builder (AntiMicroX Integration)
//!
//! Keeps `RustCoreWatch.exe` 100% free of synthetic input injection APIs by delegating
//! keyboard/mouse emulation to the open-source AntiMicroX mapper via generated
//! `.gamecontroller.amgp` XML profiles, while enforcing Anti-Cheat Safe Mode.

use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    env,
    fmt::Write as _,
    fs,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
};
use sysinfo::{ProcessesToUpdate, System};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct KbmBindingProfile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_ls_mode")]
    pub left_stick_mode: String,
    #[serde(default = "default_rs_mode")]
    pub right_stick_mode: String,
    #[serde(default = "default_mouse_speed")]
    pub mouse_speed: u32,
    #[serde(default = "default_kbm_dz")]
    pub deadzone_pct: u8,
    #[serde(default)]
    pub bindings: BTreeMap<String, String>,
}

fn default_ls_mode() -> String {
    "wasd".into()
}
fn default_rs_mode() -> String {
    "mouse".into()
}
fn default_mouse_speed() -> u32 {
    55
}
fn default_kbm_dz() -> u8 {
    12
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GamepadKbmStatus {
    pub antimicrox_installed: bool,
    pub antimicrox_path: Option<String>,
    pub antimicrox_running: bool,
    pub anticheat_active: Option<String>,
    pub profiles_dir: String,
    pub profiles: Vec<KbmBindingProfile>,
}

fn map_from(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|&(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
}

pub fn builtin_presets() -> Vec<KbmBindingProfile> {
    vec![
        KbmBindingProfile {
            id: "minecraft-java".into(),
            name: "Minecraft Java Edition".into(),
            description: "WASD move, Right Stick mouse look, RT mine/attack, LT use/place, bumpers hotbar scroll.".into(),
            left_stick_mode: "wasd".into(),
            right_stick_mode: "mouse".into(),
            mouse_speed: 55,
            deadzone_pct: 12,
            bindings: map_from(&[
                ("RT", "LeftClick"),
                ("LT", "RightClick"),
                ("RB", "WheelDown"),
                ("LB", "WheelUp"),
                ("A", "Space"),
                ("B", "Q"),
                ("X", "E"),
                ("Y", "F"),
                ("LS", "Ctrl"),
                ("RS", "Shift"),
                ("Start", "Esc"),
                ("Back", "Tab"),
                ("DUp", "F5"),
                ("DDown", "F3"),
                ("DLeft", "1"),
                ("DRight", "2"),
            ]),
        },
        KbmBindingProfile {
            id: "wasd-mouse".into(),
            name: "Universal WASD + Mouse".into(),
            description: "Standard PC FPS/action layout for games without native controller support.".into(),
            left_stick_mode: "wasd".into(),
            right_stick_mode: "mouse".into(),
            mouse_speed: 55,
            deadzone_pct: 12,
            bindings: map_from(&[
                ("RT", "LeftClick"),
                ("LT", "RightClick"),
                ("A", "Space"),
                ("B", "Ctrl"),
                ("X", "R"),
                ("Y", "E"),
                ("LB", "Q"),
                ("RB", "F"),
                ("LS", "Shift"),
                ("RS", "MiddleClick"),
                ("Start", "Esc"),
                ("Back", "Tab"),
                ("DUp", "1"),
                ("DDown", "2"),
                ("DLeft", "3"),
                ("DRight", "4"),
            ]),
        },
        KbmBindingProfile {
            id: "desktop-media".into(),
            name: "Desktop & Browser Control".into(),
            description: "Navigate desktop apps, scroll pages, and click with a controller.".into(),
            left_stick_mode: "arrows".into(),
            right_stick_mode: "mouse".into(),
            mouse_speed: 45,
            deadzone_pct: 14,
            bindings: map_from(&[
                ("A", "LeftClick"),
                ("B", "RightClick"),
                ("X", "Enter"),
                ("Y", "Esc"),
                ("LB", "WheelUp"),
                ("RB", "WheelDown"),
                ("LT", "Back"),
                ("RT", "Space"),
                ("Start", "Tab"),
                ("Back", "Alt"),
                ("DUp", "Up"),
                ("DDown", "Down"),
                ("DLeft", "Left"),
                ("DRight", "Right"),
            ]),
        },
    ]
}

pub fn profiles_dir() -> PathBuf {
    let base = env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(env::temp_dir);
    base.join("CoreWatch").join("gamepad-kbm-profiles")
}

fn sanitize_slug(raw: &str) -> String {
    let slug: String = raw
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = slug.trim_matches('-');
    if trimmed.is_empty() {
        "custom-profile".into()
    } else {
        trimmed.chars().take(48).collect()
    }
}

pub fn load_profiles(dir: &Path) -> Vec<KbmBindingProfile> {
    let mut presets = builtin_presets();
    let json_path = dir.join("profiles.json");
    let Ok(raw) = fs::read_to_string(&json_path) else {
        return presets;
    };
    let Ok(saved) = serde_json::from_str::<Vec<KbmBindingProfile>>(&raw) else {
        return presets;
    };
    for prof in saved {
        if let Some(existing) = presets.iter_mut().find(|p| p.id == prof.id) {
            *existing = prof;
        } else {
            presets.push(prof);
        }
    }
    presets
}

fn save_profiles_to(
    dir: &Path,
    mut profile: KbmBindingProfile,
) -> Result<Vec<KbmBindingProfile>, String> {
    profile.id = sanitize_slug(&profile.id);
    if profile.name.trim().is_empty() {
        profile.name = profile.id.clone();
    }
    profile.mouse_speed = profile.mouse_speed.clamp(10, 150);
    profile.deadzone_pct = profile.deadzone_pct.clamp(3, 45);

    fs::create_dir_all(dir).map_err(|e| format!("Failed creating profiles directory: {e}"))?;
    let json_path = dir.join("profiles.json");
    let mut custom: Vec<KbmBindingProfile> = fs::read_to_string(&json_path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    if let Some(slot) = custom.iter_mut().find(|p| p.id == profile.id) {
        *slot = profile;
    } else {
        custom.push(profile);
    }
    let body = serde_json::to_string_pretty(&custom)
        .map_err(|e| format!("Failed serializing KBM profiles: {e}"))?;
    crate::secrets::write_bytes_atomic(&json_path, body.as_bytes());
    Ok(load_profiles(dir))
}

#[derive(Clone, Copy)]
enum AmgpSlot {
    Keyboard(u32),
    MouseButton(u32),
}

fn parse_binding_slot(action: &str) -> Option<AmgpSlot> {
    match action.trim() {
        "" | "None" => None,
        "LeftClick" => Some(AmgpSlot::MouseButton(1)),
        "MiddleClick" => Some(AmgpSlot::MouseButton(2)),
        "RightClick" => Some(AmgpSlot::MouseButton(3)),
        "WheelUp" => Some(AmgpSlot::MouseButton(4)),
        "WheelDown" => Some(AmgpSlot::MouseButton(5)),
        "Space" => Some(AmgpSlot::Keyboard(0x20)),
        "Enter" => Some(AmgpSlot::Keyboard(0x0100_0004)),
        "Esc" => Some(AmgpSlot::Keyboard(0x0100_0000)),
        "Tab" => Some(AmgpSlot::Keyboard(0x0100_0001)),
        "Shift" => Some(AmgpSlot::Keyboard(0x0100_0020)),
        "Ctrl" => Some(AmgpSlot::Keyboard(0x0100_0021)),
        "Alt" => Some(AmgpSlot::Keyboard(0x0100_0023)),
        "Left" => Some(AmgpSlot::Keyboard(0x0100_0012)),
        "Up" => Some(AmgpSlot::Keyboard(0x0100_0013)),
        "Right" => Some(AmgpSlot::Keyboard(0x0100_0014)),
        "Down" => Some(AmgpSlot::Keyboard(0x0100_0015)),
        "F1" => Some(AmgpSlot::Keyboard(0x0100_0030)),
        "F2" => Some(AmgpSlot::Keyboard(0x0100_0031)),
        "F3" => Some(AmgpSlot::Keyboard(0x0100_0032)),
        "F4" => Some(AmgpSlot::Keyboard(0x0100_0033)),
        "F5" => Some(AmgpSlot::Keyboard(0x0100_0034)),
        "Back" => Some(AmgpSlot::Keyboard(0x0100_0003)),
        other => {
            let mut chars = other.chars();
            if let (Some(ch), None) = (chars.next(), chars.next())
                && ch.is_ascii_alphanumeric()
            {
                Some(AmgpSlot::Keyboard(u32::from(ch.to_ascii_uppercase() as u8)))
            } else {
                None
            }
        }
    }
}

fn write_slot_xml(out: &mut String, slot: AmgpSlot) {
    match slot {
        AmgpSlot::Keyboard(code) => {
            let _ = writeln!(
                out,
                "          <slot><code>0x{code:x}</code><mode>keyboard</mode></slot>"
            );
        }
        AmgpSlot::MouseButton(btn) => {
            let _ = writeln!(
                out,
                "          <slot><code>{btn}</code><mode>mousebutton</mode></slot>"
            );
        }
    }
}

fn write_stick_xml(out: &mut String, index: u8, mode: &str, dz_raw: u32, mouse_speed: u32) {
    let _ = writeln!(out, "      <stick index=\"{index}\">");
    let _ = writeln!(out, "        <deadZone>{dz_raw}</deadZone>");
    match mode {
        "wasd" | "arrows" => {
            let dirs: [(u8, &str); 4] = if mode == "arrows" {
                [(1, "Up"), (2, "Down"), (4, "Left"), (8, "Right")]
            } else {
                [(1, "W"), (2, "S"), (4, "A"), (8, "D")]
            };
            for (sb_idx, key) in dirs {
                if let Some(slot) = parse_binding_slot(key) {
                    let _ = writeln!(out, "        <stickbutton index=\"{sb_idx}\">");
                    let _ = writeln!(out, "          <slots>");
                    write_slot_xml(out, slot);
                    let _ = writeln!(out, "          </slots>");
                    let _ = writeln!(out, "        </stickbutton>");
                }
            }
        }
        "mouse" => {
            let spd = mouse_speed.clamp(10, 150);
            for sb_idx in [1u8, 2, 4, 8] {
                let _ = writeln!(out, "        <stickbutton index=\"{sb_idx}\">");
                let _ = writeln!(out, "          <mousespeedx>{spd}</mousespeedx>");
                let _ = writeln!(out, "          <mousespeedy>{spd}</mousespeedy>");
                let _ = writeln!(out, "          <slots>");
                let _ = writeln!(
                    out,
                    "            <slot><code>{sb_idx}</code><mode>mousemovement</mode></slot>"
                );
                let _ = writeln!(out, "          </slots>");
                let _ = writeln!(out, "        </stickbutton>");
            }
        }
        _ => {}
    }
    let _ = writeln!(out, "      </stick>");
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Generates an AntiMicroX `.gamecontroller.amgp` XML profile.
pub fn generate_amgp_xml(profile: &KbmBindingProfile) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <gamecontroller configversion=\"19\" appversion=\"3.4.0\">\n",
    );
    let _ = writeln!(
        out,
        "  <!-- Generated by RustCoreWatch: {} -->",
        xml_escape(&profile.name)
    );
    out.push_str("  <sets>\n    <set index=\"1\">\n");

    let dz_raw = u32::from(profile.deadzone_pct.clamp(3, 45)) * 327;
    let speed = profile.mouse_speed.clamp(10, 150);
    write_stick_xml(&mut out, 1, &profile.left_stick_mode, dz_raw, speed);
    write_stick_xml(&mut out, 2, &profile.right_stick_mode, dz_raw, speed);

    for (trigger_idx, key) in [(5u8, "LT"), (6u8, "RT")] {
        if let Some(slot) = profile
            .bindings
            .get(key)
            .and_then(|v| parse_binding_slot(v))
        {
            let _ = writeln!(out, "      <trigger index=\"{trigger_idx}\">");
            out.push_str("        <throttle>positivehalf</throttle>\n        <triggerbutton index=\"1\">\n          <slots>\n");
            write_slot_xml(&mut out, slot);
            out.push_str("          </slots>\n        </triggerbutton>\n      </trigger>\n");
        }
    }

    const BUTTON_MAP: [(&str, u8); 14] = [
        ("A", 1),
        ("B", 2),
        ("X", 3),
        ("Y", 4),
        ("Back", 5),
        ("Start", 7),
        ("LS", 8),
        ("RS", 9),
        ("LB", 10),
        ("RB", 11),
        ("DUp", 12),
        ("DDown", 13),
        ("DLeft", 14),
        ("DRight", 15),
    ];
    for (name, btn_idx) in BUTTON_MAP {
        if let Some(slot) = profile
            .bindings
            .get(name)
            .and_then(|v| parse_binding_slot(v))
        {
            let _ = writeln!(out, "      <button index=\"{btn_idx}\">");
            out.push_str("        <slots>\n");
            write_slot_xml(&mut out, slot);
            out.push_str("        </slots>\n      </button>\n");
        }
    }

    out.push_str("    </set>\n  </sets>\n</gamecontroller>\n");
    out
}

fn resolve_antimicrox_in_dir(dir: &Path) -> Option<PathBuf> {
    let direct = dir.join("antimicrox.exe");
    if direct.is_file() {
        return Some(direct);
    }
    let in_bin = dir.join("bin").join("antimicrox.exe");
    if in_bin.is_file() {
        return Some(in_bin);
    }
    None
}

pub fn detect_antimicrox_path() -> Option<PathBuf> {
    let mut roots = Vec::new();
    for var in ["ProgramFiles", "ProgramFiles(x86)", "LocalAppData"] {
        if let Some(val) = env::var_os(var) {
            let root = PathBuf::from(val);
            roots.push(root.join("AntiMicroX"));
            roots.push(root.join("Programs").join("AntiMicroX"));
        }
    }
    if let Some(home) = env::var_os("USERPROFILE") {
        let h = PathBuf::from(home);
        let shim = h.join("scoop").join("shims").join("antimicrox.exe");
        if shim.is_file() {
            return Some(shim);
        }
        roots.push(
            h.join("scoop")
                .join("apps")
                .join("antimicrox")
                .join("current"),
        );
    }
    for dir in roots {
        if let Some(found) = resolve_antimicrox_in_dir(&dir) {
            return Some(found);
        }
    }
    if let Some(path_env) = env::var_os("PATH") {
        for dir in env::split_paths(&path_env) {
            if let Some(found) = resolve_antimicrox_in_dir(&dir) {
                return Some(found);
            }
        }
    }
    for app in crate::installed_apps::list() {
        if app.name.to_ascii_lowercase().contains("antimicrox")
            && !app.install_location.is_empty()
            && let Some(found) = resolve_antimicrox_in_dir(Path::new(&app.install_location))
        {
            return Some(found);
        }
    }
    None
}

pub fn is_antimicrox_running() -> bool {
    let mut sys = System::new();
    sys.refresh_processes(ProcessesToUpdate::All, true);
    sys.processes().values().any(|p| {
        p.name()
            .to_string_lossy()
            .eq_ignore_ascii_case("antimicrox.exe")
    })
}

pub fn status() -> GamepadKbmStatus {
    let dir = profiles_dir();
    let exe = detect_antimicrox_path();
    GamepadKbmStatus {
        antimicrox_installed: exe.is_some(),
        antimicrox_path: exe.map(|p| p.to_string_lossy().into_owned()),
        antimicrox_running: is_antimicrox_running(),
        anticheat_active: crate::game_profiles::detect_active_anticheat_now().map(str::to_owned),
        profiles_dir: dir.to_string_lossy().into_owned(),
        profiles: load_profiles(&dir),
    }
}

pub fn save_profile(profile: KbmBindingProfile) -> Result<GamepadKbmStatus, String> {
    let dir = profiles_dir();
    save_profiles_to(&dir, profile)?;
    Ok(status())
}

pub fn export_profile_amgp(profile: &KbmBindingProfile) -> Result<PathBuf, String> {
    let dir = profiles_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("Failed creating profiles directory: {e}"))?;
    let slug = sanitize_slug(&profile.id);
    let path = dir.join(format!("{slug}.gamecontroller.amgp"));
    let xml = generate_amgp_xml(profile);
    crate::secrets::write_bytes_atomic(&path, xml.as_bytes());
    Ok(path)
}

pub fn launch_profile(profile: &KbmBindingProfile) -> Result<String, String> {
    if let Some(ac) = crate::game_profiles::detect_active_anticheat_now() {
        return Err(format!(
            "Anti-Cheat Safe Mode ({ac} active): Controller-to-Keyboard/Mouse mapping is blocked while an anti-cheat is running."
        ));
    }
    let exe = detect_antimicrox_path().ok_or_else(|| {
        "AntiMicroX is not installed yet. Click 'Install AntiMicroX' above to install it via App Center.".to_owned()
    })?;
    let amgp = export_profile_amgp(profile)?;
    Command::new(&exe)
        .args(["--tray", "--profile", &amgp.to_string_lossy()])
        .spawn()
        .map_err(|e| format!("Failed launching AntiMicroX: {e}"))?;
    Ok(format!(
        "Launched AntiMicroX with '{}' ({}).",
        profile.name,
        amgp.display()
    ))
}

pub fn stop_antimicrox() -> Result<String, String> {
    let taskkill = crate::network::system_directory()?.join("taskkill.exe");
    let out = Command::new(taskkill)
        .args(["/IM", "antimicrox.exe", "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Failed running taskkill: {e}"))?;
    if !out.status.success() && is_antimicrox_running() {
        return Err("Could not stop AntiMicroX process.".into());
    }
    Ok("Stopped AntiMicroX.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_valid_antimicrox_amgp_xml_for_minecraft_preset() {
        let presets = builtin_presets();
        let mc = presets
            .iter()
            .find(|p| p.id == "minecraft-java")
            .expect("minecraft preset");
        let xml = generate_amgp_xml(mc);
        assert!(xml.contains("<gamecontroller configversion=\"19\""));
        assert!(xml.contains("<stick index=\"1\">"));
        assert!(xml.contains("<stick index=\"2\">"));
        assert!(xml.contains("<mode>mousemovement</mode>"));
        assert!(xml.contains("<trigger index=\"6\">"));
        assert!(xml.contains("<code>1</code><mode>mousebutton</mode>"));
        assert!(xml.contains("<code>0x20</code><mode>keyboard</mode>"));
    }

    #[test]
    fn saves_and_loads_custom_kbm_profiles_cleanly() {
        let tmp = tempfile::tempdir().unwrap();
        let mut custom = builtin_presets().remove(0);
        custom.id = "Minecraft Modded!".into();
        custom.name = "Minecraft Modded".into();
        custom.bindings.insert("Y".into(), "Tab".into());

        let loaded = save_profiles_to(tmp.path(), custom).unwrap();
        let found = loaded
            .iter()
            .find(|p| p.id == "minecraft-modded")
            .expect("saved custom profile");
        assert_eq!(found.bindings.get("Y").map(String::as_str), Some("Tab"));
    }

    #[test]
    fn resolves_antimicrox_in_bin_subdirectory() {
        let tmp = tempfile::tempdir().unwrap();
        let bin = tmp.path().join("bin");
        fs::create_dir_all(&bin).unwrap();
        let exe = bin.join("antimicrox.exe");
        fs::write(&exe, b"stub").unwrap();
        assert_eq!(resolve_antimicrox_in_dir(tmp.path()), Some(exe));
    }
}
