//! Phone Link Phase 1: Android Hub via USB & Wireless ADB + `scrcpy`
//!
//! - Discovers `adb.exe` and `scrcpy.exe` from PATH, WinGet Links, Scoop, Chocolatey, or Android SDK.
//! - Queries connected Android devices (`adb devices -l`), battery %, temp, charging state,
//!   Android version, storage (`/data`), and Wi-Fi IP (`ip route`).
//! - Launches `scrcpy` screen mirroring, wireless pairing (`adb pair` / `adb connect`),
//!   screenshots (`adb exec-out screencap -p`), file push (`adb push`), and media/nav keyevents.

use crate::dashboard_actions;
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneDevice {
    pub serial: String,
    pub state: String,
    pub model: String,
    pub android_version: String,
    pub transport: String,
    pub ip_address: Option<String>,
    pub battery_percent: Option<u8>,
    pub battery_temp_c: Option<f64>,
    pub charging: bool,
    pub storage_summary: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneLinkSnapshot {
    pub adb_available: bool,
    pub scrcpy_available: bool,
    pub adb_path: Option<String>,
    pub scrcpy_path: Option<String>,
    pub devices: Vec<PhoneDevice>,
    pub status_note: String,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PhoneLinkAction {
    MirrorScreen {
        serial: String,
        #[serde(default)]
        stay_awake: bool,
        #[serde(default)]
        turn_screen_off: bool,
        #[serde(default)]
        max_fps: u32,
    },
    WirelessPair {
        addr: String,
        code: String,
    },
    WirelessConnect {
        addr: String,
    },
    EnableTcpip {
        serial: String,
    },
    DisconnectDevice {
        addr: String,
    },
    TakeScreenshot {
        serial: String,
    },
    PushFile {
        serial: String,
        local_path: String,
    },
    MediaControl {
        serial: String,
        key: String,
    },
    InstallTool {
        tool: String,
    },
    OpenWindowsPhoneLink,
}

fn find_tool(exe_name: &str, extra_paths: &[PathBuf]) -> Option<PathBuf> {
    if let Ok(path_var) = env::var("PATH") {
        for dir in env::split_paths(&path_var) {
            let cand = dir.join(exe_name);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    if let Ok(local) = env::var("LOCALAPPDATA") {
        let winget_link = PathBuf::from(&local)
            .join(r"Microsoft\WinGet\Links")
            .join(exe_name);
        if winget_link.is_file() {
            return Some(winget_link);
        }
        let winget_pkgs = PathBuf::from(&local).join(r"Microsoft\WinGet\Packages");
        if let Ok(entries) = fs::read_dir(&winget_pkgs) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if name.contains("platformtools") || name.contains("scrcpy") {
                    let direct = entry.path().join(exe_name);
                    if direct.is_file() {
                        return Some(direct);
                    }
                    if let Ok(subs) = fs::read_dir(entry.path()) {
                        for sub in subs.flatten() {
                            let nested = sub.path().join(exe_name);
                            if nested.is_file() {
                                return Some(nested);
                            }
                        }
                    }
                }
            }
        }
    }
    if let Ok(user) = env::var("USERPROFILE") {
        let scoop_shim = PathBuf::from(user).join(r"scoop\shims").join(exe_name);
        if scoop_shim.is_file() {
            return Some(scoop_shim);
        }
    }
    if let Ok(prog_data) = env::var("ProgramData") {
        let choco_bin = PathBuf::from(prog_data)
            .join(r"chocolatey\bin")
            .join(exe_name);
        if choco_bin.is_file() {
            return Some(choco_bin);
        }
    }
    for p in extra_paths {
        if p.is_file() {
            return Some(p.clone());
        }
    }
    None
}

fn corewatch_tools_dir() -> Option<PathBuf> {
    env::var("LOCALAPPDATA")
        .ok()
        .map(|l| PathBuf::from(l).join(r"com.corewatch.rust.dashboard\tools"))
}

pub fn adb_executable() -> Option<PathBuf> {
    if let Some(tools) = corewatch_tools_dir() {
        for cand in [
            tools.join(r"platform-tools\adb.exe"),
            tools.join(r"scrcpy\adb.exe"),
        ] {
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    let mut extras = Vec::new();
    if let Ok(local) = env::var("LOCALAPPDATA") {
        extras.push(PathBuf::from(local).join(r"Android\Sdk\platform-tools\adb.exe"));
    }
    find_tool("adb.exe", &extras)
}

pub fn scrcpy_executable() -> Option<PathBuf> {
    if let Some(tools) = corewatch_tools_dir() {
        let sc_dir = tools.join("scrcpy");
        let direct = sc_dir.join("scrcpy.exe");
        if direct.is_file() {
            return Some(direct);
        }
        if let Ok(entries) = fs::read_dir(&sc_dir) {
            for entry in entries.flatten() {
                let nested = entry.path().join("scrcpy.exe");
                if nested.is_file() {
                    return Some(nested);
                }
            }
        }
    }
    find_tool("scrcpy.exe", &[])
}

fn valid_adb_target(s: &str) -> bool {
    let t = s.trim();
    !t.is_empty()
        && t.len() <= 96
        && !t.starts_with('-')
        && t.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | ':' | '-' | '_'))
}

fn adb_shell(adb: &Path, serial: &str, args: &[&str]) -> Option<String> {
    let mut cmd = Command::new(adb);
    cmd.args(["-s", serial, "shell"]).args(args);
    let out = cmd.creation_flags(CREATE_NO_WINDOW).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn parse_battery(dumpsys: &str) -> (Option<u8>, Option<f64>, bool) {
    let mut level: Option<u8> = None;
    let mut temp_c: Option<f64> = None;
    let mut charging = false;
    for line in dumpsys.lines() {
        let t = line.trim();
        if let Some(val) = t.strip_prefix("level:") {
            level = val.trim().parse::<u8>().ok();
        } else if let Some(val) = t.strip_prefix("temperature:") {
            if let Ok(tenths) = val.trim().parse::<f64>() {
                temp_c = Some((tenths / 10.0 * 10.0).round() / 10.0);
            }
        } else if let Some(val) = t.strip_prefix("AC powered:")
            && val.trim().eq_ignore_ascii_case("true")
        {
            charging = true;
        } else if let Some(val) = t.strip_prefix("USB powered:")
            && val.trim().eq_ignore_ascii_case("true")
        {
            charging = true;
        } else if let Some(val) = t.strip_prefix("Wireless powered:")
            && val.trim().eq_ignore_ascii_case("true")
        {
            charging = true;
        }
    }
    (level, temp_c, charging)
}

fn parse_storage(df_out: &str) -> Option<String> {
    for line in df_out.lines().skip(1) {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() >= 5 {
            return Some(format!("{} / {} ({})", cols[2], cols[1], cols[4]));
        }
    }
    None
}

fn parse_ip_route(route_out: &str) -> Option<String> {
    for line in route_out.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        for (i, &tok) in parts.iter().enumerate() {
            if tok == "src"
                && let Some(&ip) = parts.get(i + 1)
                && !ip.starts_with("127.")
            {
                return Some(ip.to_owned());
            }
        }
    }
    None
}

pub fn snapshot() -> PhoneLinkSnapshot {
    let adb = adb_executable();
    let scrcpy = scrcpy_executable();
    let Some(ref adb_path) = adb else {
        return PhoneLinkSnapshot {
            adb_available: false,
            scrcpy_available: scrcpy.is_some(),
            adb_path: None,
            scrcpy_path: scrcpy.map(|p| p.to_string_lossy().into_owned()),
            devices: Vec::new(),
            status_note: "ADB (Android Platform-Tools) is not installed — click 'ADB: OFF' above to install via WinGet.".into(),
        };
    };

    let out = Command::new(adb_path)
        .args(["devices", "-l"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();

    let Ok(res) = out else {
        return PhoneLinkSnapshot {
            adb_available: true,
            scrcpy_available: scrcpy.is_some(),
            adb_path: Some(adb_path.to_string_lossy().into_owned()),
            scrcpy_path: scrcpy.map(|p| p.to_string_lossy().into_owned()),
            devices: Vec::new(),
            status_note: "Failed running adb devices.".into(),
        };
    };

    let text = String::from_utf8_lossy(&res.stdout);
    let mut devices = Vec::new();
    for line in text.lines().skip(1) {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        let parts: Vec<&str> = t.split_whitespace().collect();
        if parts.len() < 2 {
            continue;
        }
        let serial = parts[0].to_owned();
        let state = parts[1].to_owned();
        let mut model = String::new();
        for tok in &parts[2..] {
            if let Some(m) = tok.strip_prefix("model:") {
                model = m.replace('_', " ");
            }
        }
        let transport = if serial.contains(':') {
            "Wi-Fi ADB".to_owned()
        } else {
            "USB".to_owned()
        };

        let mut android_version = String::new();
        let mut ip_address = serial
            .split(':')
            .next()
            .filter(|_| serial.contains(':'))
            .map(str::to_owned);
        let mut battery_percent = None;
        let mut battery_temp_c = None;
        let mut charging = false;
        let mut storage_summary = None;

        if state == "device" {
            if model.is_empty()
                && let Some(m) = adb_shell(adb_path, &serial, &["getprop", "ro.product.model"])
            {
                model = m.trim().to_owned();
            }
            if let Some(ver) =
                adb_shell(adb_path, &serial, &["getprop", "ro.build.version.release"])
            {
                android_version = ver.trim().to_owned();
            }
            if let Some(bat) = adb_shell(adb_path, &serial, &["dumpsys", "battery"]) {
                let (lvl, tmp, chg) = parse_battery(&bat);
                battery_percent = lvl;
                battery_temp_c = tmp;
                charging = chg;
            }
            if let Some(df) = adb_shell(adb_path, &serial, &["df", "-h", "/data"]) {
                storage_summary = parse_storage(&df);
            }
            if ip_address.is_none()
                && let Some(rt) = adb_shell(adb_path, &serial, &["ip", "route"])
            {
                ip_address = parse_ip_route(&rt);
            }
        }

        if model.is_empty() {
            model = serial.clone();
        }
        devices.push(PhoneDevice {
            serial,
            state,
            model,
            android_version,
            transport,
            ip_address,
            battery_percent,
            battery_temp_c,
            charging,
            storage_summary,
        });
    }

    let status_note = if devices.is_empty() {
        "No Android devices detected. Plug in via USB with USB Debugging enabled, or use Wireless Pair / Connect.".into()
    } else {
        format!("Detected {} Android device(s).", devices.len())
    };

    PhoneLinkSnapshot {
        adb_available: true,
        scrcpy_available: scrcpy.is_some(),
        adb_path: Some(adb_path.to_string_lossy().into_owned()),
        scrcpy_path: scrcpy.map(|p| p.to_string_lossy().into_owned()),
        devices,
        status_note,
    }
}

pub fn execute(action: PhoneLinkAction) -> Result<String, String> {
    match action {
        PhoneLinkAction::OpenWindowsPhoneLink => {
            dashboard_actions::shell_open("ms-phone:", None, false)?;
            Ok("Opened Windows Phone Link.".into())
        }
        PhoneLinkAction::InstallTool { tool } => install_phone_tool(&tool),
        PhoneLinkAction::MirrorScreen {
            serial,
            stay_awake,
            turn_screen_off,
            max_fps,
        } => {
            if !valid_adb_target(&serial) {
                return Err("Invalid Android device serial.".into());
            }
            let scrcpy = scrcpy_executable()
                .ok_or("scrcpy.exe is not installed. Click 'scrcpy: OFF' above to install it.")?;
            let mut cmd = Command::new(scrcpy);
            cmd.args(["-s", serial.trim()]);
            if stay_awake {
                cmd.arg("--stay-awake");
            }
            if turn_screen_off {
                cmd.arg("--turn-screen-off");
            }
            if max_fps > 0 {
                cmd.arg(format!("--max-fps={}", max_fps.min(240)));
            }
            cmd.creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .map_err(|e| format!("Failed starting scrcpy: {e}"))?;
            Ok(format!("Launched scrcpy screen mirror for {serial}."))
        }
        PhoneLinkAction::WirelessPair { addr, code } => {
            if !valid_adb_target(&addr) || !addr.contains(':') {
                return Err("Enter pairing IP:Port (e.g. 192.168.1.50:37123).".into());
            }
            let clean_code: String = code.chars().filter(|c| c.is_ascii_digit()).collect();
            if clean_code.len() < 4 || clean_code.len() > 8 {
                return Err("Enter the 6-digit Wireless Debugging pairing code.".into());
            }
            let adb = adb_executable().ok_or("ADB is not installed.")?;
            let out = Command::new(adb)
                .args(["pair", addr.trim(), &clean_code])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map_err(|e| format!("Failed running adb pair: {e}"))?;
            let msg = format!(
                "{} {}",
                String::from_utf8_lossy(&out.stdout).trim(),
                String::from_utf8_lossy(&out.stderr).trim()
            )
            .trim()
            .to_owned();
            if out.status.success() && !msg.to_ascii_lowercase().contains("failed") {
                Ok(if msg.is_empty() {
                    format!("Paired with {addr}.")
                } else {
                    msg
                })
            } else {
                Err(if msg.is_empty() {
                    "ADB wireless pairing failed.".into()
                } else {
                    msg
                })
            }
        }
        PhoneLinkAction::WirelessConnect { addr } => {
            if !valid_adb_target(&addr) {
                return Err("Enter device IP:Port (e.g. 192.168.1.50:5555).".into());
            }
            let target = if addr.contains(':') {
                addr.trim().to_owned()
            } else {
                format!("{}:5555", addr.trim())
            };
            let adb = adb_executable().ok_or("ADB is not installed.")?;
            let out = Command::new(adb)
                .args(["connect", &target])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map_err(|e| format!("Failed running adb connect: {e}"))?;
            let msg = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            if msg.to_ascii_lowercase().contains("connected to") {
                Ok(msg)
            } else {
                Err(if msg.is_empty() {
                    format!("Could not connect to {target}.")
                } else {
                    msg
                })
            }
        }
        PhoneLinkAction::EnableTcpip { serial } => {
            if !valid_adb_target(&serial) {
                return Err("Invalid Android device serial.".into());
            }
            let adb = adb_executable().ok_or("ADB is not installed.")?;
            let out = Command::new(adb)
                .args(["-s", serial.trim(), "tcpip", "5555"])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map_err(|e| format!("Failed enabling TCP/IP 5555: {e}"))?;
            if out.status.success() {
                Ok(format!(
                    "Enabled Wireless ADB on port 5555 for {serial}. You can now unplug USB and connect via IP:5555."
                ))
            } else {
                Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
            }
        }
        PhoneLinkAction::DisconnectDevice { addr } => {
            if !valid_adb_target(&addr) {
                return Err("Invalid device address.".into());
            }
            let adb = adb_executable().ok_or("ADB is not installed.")?;
            let out = Command::new(adb)
                .args(["disconnect", addr.trim()])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map_err(|e| format!("Failed disconnecting {addr}: {e}"))?;
            Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
        }
        PhoneLinkAction::TakeScreenshot { serial } => {
            if !valid_adb_target(&serial) {
                return Err("Invalid Android device serial.".into());
            }
            let adb = adb_executable().ok_or("ADB is not installed.")?;
            let out = Command::new(adb)
                .args(["-s", serial.trim(), "exec-out", "screencap", "-p"])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map_err(|e| format!("Failed capturing screenshot: {e}"))?;
            if !out.status.success() || out.stdout.len() < 64 {
                return Err("Device did not return a valid PNG screenshot.".into());
            }
            let pics = env::var("USERPROFILE")
                .map(|u| PathBuf::from(u).join("Pictures"))
                .unwrap_or_else(|_| env::temp_dir());
            let _ = fs::create_dir_all(&pics);
            let ts = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let dest = pics.join(format!("CoreWatch-Phone-{ts}.png"));
            fs::write(&dest, &out.stdout).map_err(|e| format!("Failed saving screenshot: {e}"))?;
            let b64 = crate::secrets::base64_encode(&out.stdout);
            Ok(format!("SCREENSHOT_READY|{}|{b64}", dest.display()))
        }
        PhoneLinkAction::PushFile { serial, local_path } => {
            if !valid_adb_target(&serial) {
                return Err("Invalid Android device serial.".into());
            }
            let p = Path::new(local_path.trim().trim_matches('"'));
            if !p.is_file() {
                return Err("Select an existing local file path to send to your phone.".into());
            }
            let adb = adb_executable().ok_or("ADB is not installed.")?;
            let out = Command::new(adb)
                .args([
                    "-s",
                    serial.trim(),
                    "push",
                    &p.to_string_lossy(),
                    "/sdcard/Download/",
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map_err(|e| format!("Failed pushing file via ADB: {e}"))?;
            if out.status.success() {
                Ok(format!(
                    "Sent {} to phone (/sdcard/Download/).",
                    p.file_name().and_then(|n| n.to_str()).unwrap_or("file")
                ))
            } else {
                Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
            }
        }
        PhoneLinkAction::MediaControl { serial, key } => {
            if !valid_adb_target(&serial) {
                return Err("Invalid Android device serial.".into());
            }
            let code = match key.trim() {
                "play_pause" => "85",
                "next" => "87",
                "prev" => "88",
                "vol_up" => "24",
                "vol_down" => "25",
                "wake" => "224",
                "home" => "3",
                "back" => "4",
                other => return Err(format!("Unsupported keyevent: {other}")),
            };
            let adb = adb_executable().ok_or("ADB is not installed.")?;
            let out = Command::new(adb)
                .args(["-s", serial.trim(), "shell", "input", "keyevent", code])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map_err(|e| format!("Failed sending keyevent: {e}"))?;
            if out.status.success() {
                Ok(format!("Sent {key} to {serial}."))
            } else {
                Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
            }
        }
    }
}

fn download_and_extract_zip(url: &str, dest_dir: &Path, zip_name: &str) -> Result<(), String> {
    let ps = crate::network::system_directory()
        .map(|d| d.join(r"WindowsPowerShell\v1.0\powershell.exe"))
        .ok()
        .filter(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from("powershell.exe"));

    let _ = fs::create_dir_all(dest_dir);
    let zip_path = env::temp_dir().join(zip_name);
    let zip_str = zip_path.to_string_lossy().replace('\'', "''");
    let dest_str = dest_dir.to_string_lossy().replace('\'', "''");
    let url_safe = url.trim().replace('\'', "''");

    let script = format!(
        "[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12; \
         Invoke-WebRequest -Uri '{url_safe}' -OutFile '{zip_str}' -UseBasicParsing; \
         Expand-Archive -LiteralPath '{zip_str}' -DestinationPath '{dest_str}' -Force; \
         Remove-Item -LiteralPath '{zip_str}' -Force -ErrorAction SilentlyContinue"
    );
    let out = Command::new(ps)
        .args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            &script,
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Failed launching PowerShell downloader: {e}"))?;

    if out.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        Err(if stderr.is_empty() {
            format!("Download/extract failed ({}).", out.status)
        } else {
            stderr
        })
    }
}

fn install_phone_tool(tool: &str) -> Result<String, String> {
    let tools_dir =
        corewatch_tools_dir().ok_or("Could not resolve %LOCALAPPDATA% for CoreWatch tools.")?;

    match tool.trim().to_ascii_lowercase().as_str() {
        "adb" => {
            download_and_extract_zip(
                "https://dl.google.com/android/repository/platform-tools-latest-windows.zip",
                &tools_dir,
                "cw-platform-tools.zip",
            )?;
            let exe = adb_executable()
                .ok_or("Extracted platform-tools ZIP, but adb.exe was not found.")?;
            Ok(format!(
                "Installed ADB (Android Platform-Tools) to {}.",
                exe.display()
            ))
        }
        "scrcpy" => {
            let resp = crate::secrets::http_request(
                "GET",
                "https://api.github.com/repos/Genymobile/scrcpy/releases/latest",
                &[("User-Agent", "RustCoreWatch")],
                None,
                8000,
                false,
                512 * 1024,
            )?;
            if !(200..300).contains(&resp.status) {
                return Err(format!(
                    "GitHub scrcpy release lookup returned HTTP {}.",
                    resp.status
                ));
            }
            let val: serde_json::Value = serde_json::from_slice(&resp.body)
                .map_err(|e| format!("Failed parsing scrcpy release metadata: {e}"))?;
            let zip_url = val["assets"]
                .as_array()
                .and_then(|arr| {
                    arr.iter().find_map(|a| {
                        let name = a["name"].as_str()?;
                        let url = a["browser_download_url"].as_str()?;
                        (name.starts_with("scrcpy-win64-") && name.ends_with(".zip"))
                            .then_some(url.to_owned())
                    })
                })
                .ok_or("Could not find scrcpy-win64-*.zip in the latest GitHub release.")?;

            let sc_dir = tools_dir.join("scrcpy");
            download_and_extract_zip(&zip_url, &sc_dir, "cw-scrcpy.zip")?;
            let exe =
                scrcpy_executable().ok_or("Extracted scrcpy ZIP, but scrcpy.exe was not found.")?;
            Ok(format!("Installed scrcpy to {}.", exe.display()))
        }
        other => Err(format!("Unsupported tool: {other}")),
    }
}
