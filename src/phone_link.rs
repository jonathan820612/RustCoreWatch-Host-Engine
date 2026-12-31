//! Phone Link Phase 1 & 2: Android Hub via USB & Wireless ADB + `scrcpy`
//!
//! - Discovers `adb.exe` and `scrcpy.exe` from PATH, WinGet Links, Scoop, Chocolatey, or Android SDK.
//! - Queries connected Android devices (`adb devices -l`), battery %, temp, charging state,
//!   Android version, storage (`/data`), and Wi-Fi IP (`ip route`).
//! - Launches `scrcpy` screen mirroring, wireless pairing (`adb pair` / `adb connect`),
//!   screenshots (`adb exec-out screencap -p`), file push (`adb push`), and media/nav keyevents.
//! - Phase 2: Mirrored notifications (`dumpsys notification`), SMS read/reply (`content://sms` +
//!   `SENDTO` intent), and native Win32 <-> Android clipboard sync (`cmd clipboard`).

use crate::dashboard_actions;
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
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

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneNotification {
    pub package: String,
    pub app_name: String,
    pub title: String,
    pub text: String,
    pub sub_text: String,
    pub post_time_ms: u64,
    pub ongoing: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneSms {
    pub id: String,
    pub thread_id: String,
    pub address: String,
    pub date_ms: u64,
    pub direction: String,
    pub body: String,
    pub source: String,
    pub app_name: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneThread {
    pub thread_id: String,
    pub addresses: Vec<String>,
    pub date_ms: u64,
    pub snippet: String,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneContact {
    pub name: String,
    pub phone: String,
    pub source: String,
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
    FetchNotifications {
        serial: String,
    },
    FetchSms {
        serial: String,
        #[serde(default)]
        limit: usize,
    },
    FetchThread {
        serial: String,
        thread_id: String,
        #[serde(default)]
        limit: usize,
    },
    PollSmsFingerprint {
        serial: String,
    },
    SendSms {
        serial: String,
        phone: String,
        body: String,
    },
    PushClipboard {
        serial: String,
        #[serde(default)]
        text: Option<String>,
    },
    PullClipboard {
        serial: String,
    },
    OpenGoogleMessagesWeb,
    MirrorMessagesApp {
        serial: String,
        #[serde(default)]
        stay_awake: bool,
        #[serde(default)]
        turn_screen_off: bool,
        #[serde(default)]
        max_fps: u32,
    },
    FetchContacts {
        serial: String,
    },
    SaveContact {
        name: String,
        phone: String,
    },
    DeleteContact {
        phone: String,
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

fn android_sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn sanitize_sms_phone(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Enter a phone number.".into());
    }
    let mut out = String::new();
    let mut digits = 0usize;
    for (i, ch) in trimmed.chars().enumerate() {
        if ch.is_ascii_digit() {
            out.push(ch);
            digits += 1;
        } else if ch == '+' && i == 0 {
            out.push(ch);
        } else if matches!(ch, ' ' | '-' | '(' | ')' | '.') {
            continue;
        } else {
            return Err("Phone number contains unsupported characters.".into());
        }
    }
    if !(3..=20).contains(&digits) {
        return Err("Phone number must contain 3 to 20 digits.".into());
    }
    Ok(out)
}

fn friendly_app_name(pkg: &str) -> String {
    let low = pkg.to_ascii_lowercase();
    let known = match low.as_str() {
        "com.whatsapp" => Some("WhatsApp"),
        "com.google.android.apps.messaging" => Some("Messages"),
        "com.samsung.android.messaging" => Some("Samsung Messages"),
        "com.discord" => Some("Discord"),
        "com.google.android.gm" => Some("Gmail"),
        "com.slack" => Some("Slack"),
        "com.microsoft.teams" => Some("Teams"),
        "org.telegram.messenger" => Some("Telegram"),
        "org.thoughtcrime.securesms" => Some("Signal"),
        "com.instagram.android" => Some("Instagram"),
        "com.facebook.orca" => Some("Messenger"),
        "com.google.android.dialer" | "com.samsung.android.dialer" => Some("Phone"),
        "com.spotify.music" => Some("Spotify"),
        "com.google.android.youtube" => Some("YouTube"),
        "com.android.systemui" => Some("System UI"),
        _ => None,
    };
    if let Some(name) = known {
        return name.to_owned();
    }
    let seg = pkg
        .split('.')
        .rfind(|s| !s.is_empty() && *s != "android" && *s != "app" && *s != "apps")
        .unwrap_or(pkg);
    let mut chars = seg.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => pkg.to_owned(),
    }
}

fn extract_dumpsys_extra(line: &str, key: &str) -> Option<String> {
    let idx = line.find(key)?;
    let rest = line[idx + key.len()..].trim();
    if let Some(inner) = rest.strip_prefix("String (") {
        return inner.strip_suffix(')').map(|s| s.trim().to_owned());
    }
    if let Some(inner) = rest.strip_prefix("SpannableString (") {
        return inner.strip_suffix(')').map(|s| s.trim().to_owned());
    }
    if rest == "null" || rest.is_empty() {
        return None;
    }
    if let Some(paren_start) = rest.find('(')
        && let Some(val) = rest[paren_start + 1..].strip_suffix(')')
    {
        return Some(val.trim().to_owned());
    }
    Some(rest.to_owned())
}

fn parse_dumpsys_notifications(raw: &str) -> Vec<PhoneNotification> {
    let mut out = Vec::new();
    let mut cur_pkg = String::new();
    let mut cur_title = String::new();
    let mut cur_text = String::new();
    let mut cur_sub = String::new();
    let mut cur_time = 0u64;
    let mut cur_ongoing = false;
    let mut in_record = false;

    let flush = |out: &mut Vec<PhoneNotification>,
                 pkg: &mut String,
                 title: &mut String,
                 text: &mut String,
                 sub: &mut String,
                 time: &mut u64,
                 ongoing: &mut bool| {
        if !pkg.is_empty() && (!title.is_empty() || !text.is_empty()) {
            let clean_pkg = std::mem::take(pkg);
            out.push(PhoneNotification {
                app_name: friendly_app_name(&clean_pkg),
                package: clean_pkg,
                title: std::mem::take(title),
                text: std::mem::take(text),
                sub_text: std::mem::take(sub),
                post_time_ms: *time,
                ongoing: *ongoing,
            });
        } else {
            pkg.clear();
            title.clear();
            text.clear();
            sub.clear();
        }
        *time = 0;
        *ongoing = false;
    };

    for line in raw.lines() {
        let t = line.trim();
        if t.starts_with("NotificationRecord(") {
            if in_record {
                flush(
                    &mut out,
                    &mut cur_pkg,
                    &mut cur_title,
                    &mut cur_text,
                    &mut cur_sub,
                    &mut cur_time,
                    &mut cur_ongoing,
                );
            }
            in_record = true;
            if let Some(pkg_part) = t.split("pkg=").nth(1) {
                cur_pkg = pkg_part
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .trim_matches(|c| c == ',' || c == ')')
                    .to_owned();
            }
            continue;
        }
        if !in_record {
            continue;
        }
        if let Some(rest) = t.strip_prefix("pkg=") {
            if cur_pkg.is_empty() {
                cur_pkg = rest.split_whitespace().next().unwrap_or("").to_owned();
            }
        } else if let Some(rest) = t.strip_prefix("when=") {
            let num = rest.split_whitespace().next().unwrap_or("");
            if cur_time == 0
                && let Ok(ms) = num.parse::<u64>()
                && ms > 1_000_000_000_000
            {
                cur_time = ms;
            }
        } else if t.contains("mUpdateTimeMs=") || t.contains("postTime=") {
            for token in t.split_whitespace() {
                if let Some(v) = token
                    .strip_prefix("postTime=")
                    .or_else(|| token.strip_prefix("mUpdateTimeMs="))
                    && let Ok(ms) = v.trim_matches(',').parse::<u64>()
                    && ms > cur_time
                {
                    cur_time = ms;
                }
            }
        } else if t.contains("FLAG_ONGOING_EVENT")
            || t.starts_with("isOngoing=true")
            || t.contains("mOngoingEvent=true")
        {
            cur_ongoing = true;
        } else if t.starts_with("android.title=") {
            if let Some(v) = extract_dumpsys_extra(t, "android.title=") {
                cur_title = v;
            }
        } else if t.starts_with("android.text=") {
            if let Some(v) = extract_dumpsys_extra(t, "android.text=") {
                cur_text = v;
            }
        } else if t.starts_with("android.subText=") {
            if let Some(v) = extract_dumpsys_extra(t, "android.subText=") {
                cur_sub = v;
            }
        } else if t.starts_with("RankingHelper:") || t.starts_with("Notification List:") && !out.is_empty() {
            flush(
                &mut out,
                &mut cur_pkg,
                &mut cur_title,
                &mut cur_text,
                &mut cur_sub,
                &mut cur_time,
                &mut cur_ongoing,
            );
            in_record = false;
        }
    }
    if in_record {
        flush(
            &mut out,
            &mut cur_pkg,
            &mut cur_title,
            &mut cur_text,
            &mut cur_sub,
            &mut cur_time,
            &mut cur_ongoing,
        );
    }

    let mut seen = std::collections::HashSet::new();
    out.retain(|n| seen.insert(format!("{}|{}|{}", n.package, n.title, n.text)));
    out.sort_by_key(|a| std::cmp::Reverse(a.post_time_ms));
    out.truncate(40);
    out
}

fn run_adb_with_timeout(
    adb: &Path,
    args: &[&str],
    timeout: Duration,
) -> Result<std::process::Output, String> {
    use std::io::Read;
    let mut child = Command::new(adb)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("Failed running ADB command: {e}"))?;
    let mut out_pipe = child.stdout.take();
    let mut err_pipe = child.stderr.take();
    let out_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut p) = out_pipe {
            let _ = p.read_to_end(&mut buf);
        }
        buf
    });
    let err_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut p) = err_pipe {
            let _ = p.read_to_end(&mut buf);
        }
        buf
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    // Detach readers on timeout so an orphaned grandchild holding pipe handles
                    // cannot block returning the timeout error.
                    drop(out_reader);
                    drop(err_reader);
                    return Err(format!(
                        "ADB command timed out after {}s (device unreachable or busy).",
                        timeout.as_secs().max(1)
                    ));
                }
                std::thread::sleep(Duration::from_millis(40));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                drop(out_reader);
                drop(err_reader);
                return Err(format!("Failed waiting on ADB command: {e}"));
            }
        }
    };
    let stdout = out_reader.join().unwrap_or_default();
    let stderr = err_reader.join().unwrap_or_default();
    Ok(std::process::Output {
        status,
        stdout,
        stderr,
    })
}

fn run_adb_shell_timeout(
    adb: &Path,
    serial: &str,
    shell_cmd: &str,
    timeout: Duration,
) -> Result<std::process::Output, String> {
    run_adb_with_timeout(adb, &["-s", serial.trim(), "shell", shell_cmd], timeout)
}

fn run_adb_shell(
    adb: &Path,
    serial: &str,
    shell_cmd: &str,
) -> Result<std::process::Output, String> {
    run_adb_shell_timeout(adb, serial, shell_cmd, Duration::from_secs(10))
}

fn parse_row_blocks(raw: &str) -> Vec<String> {
    let mut blocks: Vec<String> = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim_end_matches('\r');
        if trimmed.starts_with("Row: ") {
            blocks.push(trimmed.to_owned());
        } else if let Some(last) = blocks.last_mut()
            && !trimmed.is_empty()
        {
            last.push('\n');
            last.push_str(trimmed);
        }
    }
    blocks
}

fn extract_row_field(s: &str, key: &str, next_keys: &[&str]) -> String {
    let marker = format!("{key}=");
    let Some(start_idx) = s.find(&marker) else {
        return String::new();
    };
    let rest = &s[start_idx + marker.len()..];
    let mut end = rest.len();
    for nk in next_keys {
        let nmarker = format!(", {nk}=");
        if let Some(pos) = rest.find(&nmarker)
            && pos < end
        {
            end = pos;
        }
    }
    rest[..end].trim().to_owned()
}

fn parse_canonical_addresses(raw: &str) -> std::collections::HashMap<String, String> {
    let mut map = std::collections::HashMap::new();
    for blk in parse_row_blocks(raw) {
        let id = extract_row_field(&blk, "_id", &["address"]);
        let addr = extract_row_field(&blk, "address", &[]);
        if !id.is_empty() && !addr.is_empty() && addr != "NULL" {
            map.insert(id, addr);
        }
    }
    map
}

fn parse_adb_conversations(
    raw: &str,
    canon: &std::collections::HashMap<String, String>,
) -> Vec<PhoneThread> {
    let mut out = Vec::new();
    for blk in parse_row_blocks(raw) {
        let thread_id = extract_row_field(&blk, "_id", &["date", "recipient_ids", "snippet"]);
        if thread_id.is_empty() {
            continue;
        }
        let date_raw = extract_row_field(&blk, "date", &["recipient_ids", "snippet"])
            .parse::<u64>()
            .unwrap_or(0);
        let date_ms = if date_raw > 0 && date_raw < 10_000_000_000 {
            date_raw * 1000
        } else {
            date_raw
        };
        let rec_ids = extract_row_field(&blk, "recipient_ids", &["snippet"]);
        let addresses: Vec<String> = rec_ids
            .split_whitespace()
            .filter_map(|rid| canon.get(rid).cloned().or_else(|| (!rid.is_empty()).then(|| rid.to_owned())))
            .collect();
        let raw_snip = extract_row_field(&blk, "snippet", &[]);
        let snippet = if raw_snip == "NULL" {
            String::new()
        } else {
            raw_snip
        };
        out.push(PhoneThread {
            thread_id,
            addresses,
            date_ms,
            snippet,
            source: "sms".into(),
        });
    }
    out
}

fn parse_adb_content_sms(raw: &str, limit: usize) -> Vec<PhoneSms> {
    let max_rows = if limit == 0 { 100 } else { limit.min(200) };
    let mut out = Vec::new();
    for blk in parse_row_blocks(raw).into_iter().take(max_rows) {
        let id = extract_row_field(&blk, "_id", &["thread_id", "address", "date", "type", "body"]);
        let thread_id =
            extract_row_field(&blk, "thread_id", &["address", "date", "type", "body"]);
        let address = extract_row_field(&blk, "address", &["date", "type", "body"]);
        let date_ms = extract_row_field(&blk, "date", &["type", "body"])
            .parse::<u64>()
            .unwrap_or(0);
        let type_str = extract_row_field(&blk, "type", &["body"]);
        let direction = match type_str.as_str() {
            "1" => "inbox",
            "2" => "sent",
            _ => "other",
        }
        .to_owned();
        let body = extract_row_field(&blk, "body", &[]);
        if !address.is_empty() || !body.is_empty() {
            out.push(PhoneSms {
                id,
                thread_id,
                address,
                date_ms,
                direction,
                body,
                source: "sms".into(),
                app_name: "SMS".into(),
            });
        }
    }
    out
}

fn parse_adb_mms(raw: &str, limit: usize) -> Vec<(String, String, u64, String)> {
    let max_rows = if limit == 0 { 50 } else { limit.min(200) };
    let mut out = Vec::new();
    for blk in parse_row_blocks(raw).into_iter().take(max_rows) {
        let mid = extract_row_field(&blk, "_id", &["thread_id", "date", "msg_box"]);
        if mid.is_empty() {
            continue;
        }
        let thread_id = extract_row_field(&blk, "thread_id", &["date", "msg_box"]);
        let date_raw = extract_row_field(&blk, "date", &["msg_box"])
            .parse::<u64>()
            .unwrap_or(0);
        let date_ms = if date_raw > 0 && date_raw < 10_000_000_000 {
            date_raw * 1000
        } else {
            date_raw
        };
        let msg_box = extract_row_field(&blk, "msg_box", &[]);
        let direction = match msg_box.as_str() {
            "1" => "inbox",
            "2" => "sent",
            _ => "other",
        }
        .to_owned();
        out.push((mid, thread_id, date_ms, direction));
    }
    out
}

fn parse_adb_mms_parts(raw: &str) -> std::collections::HashMap<String, String> {
    let mut text_parts: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    let mut media_parts: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    for blk in parse_row_blocks(raw) {
        let mid = extract_row_field(&blk, "mid", &["ct", "text"]);
        if mid.is_empty() {
            continue;
        }
        let ct = extract_row_field(&blk, "ct", &["text"]).to_ascii_lowercase();
        let text = extract_row_field(&blk, "text", &[]);
        if ct == "text/plain" {
            if !text.is_empty() && text != "NULL" {
                text_parts
                    .entry(mid)
                    .and_modify(|cur| {
                        cur.push('\n');
                        cur.push_str(&text);
                    })
                    .or_insert(text);
            }
        } else if ct.starts_with("image/") {
            media_parts.entry(mid).or_insert_with(|| "[📎 Image]".into());
        } else if ct.starts_with("video/") {
            media_parts.entry(mid).or_insert_with(|| "[📎 Video]".into());
        } else if ct.starts_with("audio/") {
            media_parts.entry(mid).or_insert_with(|| "[📎 Audio]".into());
        } else if !ct.is_empty() && ct != "application/smil" {
            media_parts
                .entry(mid)
                .or_insert_with(|| "[📎 Attachment]".into());
        }
    }
    for (mid, label) in media_parts {
        text_parts.entry(mid).or_insert(label);
    }
    text_parts
}

fn fetch_mms_messages(
    adb: &Path,
    serial: &str,
    where_clause: Option<&str>,
    limit: usize,
    thread_addrs: &std::collections::HashMap<String, String>,
) -> Vec<PhoneSms> {
    let max_rows = if limit == 0 { 50 } else { limit.min(200) };
    let mut cmd =
        String::from("content query --uri content://mms --projection _id:thread_id:date:msg_box");
    if let Some(w) = where_clause {
        cmd.push_str(&format!(" --where '{w}'"));
    }
    cmd.push_str(&format!(" --sort 'date DESC LIMIT {max_rows}'"));
    let Ok(out) = run_adb_shell(adb, serial, &cmd) else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let mms_rows = parse_adb_mms(&String::from_utf8_lossy(&out.stdout), max_rows);
    if mms_rows.is_empty() {
        return Vec::new();
    }
    let mids: Vec<&str> = mms_rows.iter().map(|(m, _, _, _)| m.as_str()).collect();
    let part_cmd = format!(
        "content query --uri content://mms/part --projection mid:ct:text --where 'mid IN ({})'",
        mids.join(",")
    );
    let parts = run_adb_shell(adb, serial, &part_cmd)
        .ok()
        .filter(|o| o.status.success())
        .map(|o| parse_adb_mms_parts(&String::from_utf8_lossy(&o.stdout)))
        .unwrap_or_default();

    mms_rows
        .into_iter()
        .filter_map(|(mid, thread_id, date_ms, direction)| {
            let body = parts.get(&mid)?.clone();
            if body.trim().is_empty() {
                return None;
            }
            let address = thread_addrs.get(&thread_id).cloned().unwrap_or_default();
            Some(PhoneSms {
                id: format!("mms-{mid}"),
                thread_id,
                address,
                date_ms,
                direction,
                body,
                source: "mms".into(),
                app_name: "RCS / MMS".into(),
            })
        })
        .collect()
}

fn parse_lockscreen_state(window_dump: &str, power_dump: &str) -> (bool, bool) {
    let is_locked = window_dump.contains("isKeyguardShowing=true")
        || window_dump.contains("mShowingLockscreen=true")
        || window_dump.contains("mDreamingLockscreen=true");
    let is_asleep =
        power_dump.contains("mWakefulness=Asleep") || power_dump.contains("mWakefulness=Dozing");
    (is_locked, is_asleep)
}

fn xml_attr<'a>(node: &'a str, attr: &str) -> Option<&'a str> {
    let needle = format!("{attr}=\"");
    let start = node.find(&needle)? + needle.len();
    let end = node[start..].find('"')? + start;
    Some(&node[start..end])
}

fn parse_bounds_center(bounds: &str) -> Option<(i32, i32)> {
    let inner = bounds.strip_prefix('[')?;
    let (p1, rest) = inner.split_once("][")?;
    let p2 = rest.strip_suffix(']')?;
    let (x1, y1) = p1.split_once(',')?;
    let (x2, y2) = p2.split_once(',')?;
    let (x1, y1, x2, y2): (i32, i32, i32, i32) = (
        x1.parse().ok()?,
        y1.parse().ok()?,
        x2.parse().ok()?,
        y2.parse().ok()?,
    );
    (x2 > x1 && y2 > y1).then_some(((x1 + x2) / 2, (y1 + y2) / 2))
}

fn find_send_button_center(xml: &str) -> Option<(i32, i32)> {
    let mut best_id: Option<(i32, i32)> = None;
    let mut best_desc: Option<(i32, i32)> = None;

    for chunk in xml.split("<node ").skip(1) {
        let node = chunk.split('>').next().unwrap_or(chunk);
        if xml_attr(node, "enabled") == Some("false") {
            continue;
        }
        let Some(bounds) = xml_attr(node, "bounds") else {
            continue;
        };
        let Some(center) = parse_bounds_center(bounds) else {
            continue;
        };
        let res_id = xml_attr(node, "resource-id")
            .unwrap_or("")
            .to_ascii_lowercase();
        let desc = xml_attr(node, "content-desc")
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();

        if res_id.contains("send_message_button")
            || res_id.contains("compose_message_send")
            || res_id.contains("send_button")
        {
            if best_id.is_none() {
                best_id = Some(center);
            }
        } else if (desc == "send"
            || desc.contains("send sms")
            || desc.contains("send mms")
            || desc.contains("send rcs")
            || desc.contains("send message"))
            && best_desc.is_none()
        {
            best_desc = Some(center);
        }
    }

    best_id.or(best_desc)
}

const CONTACTS_FILE: &str = "phone_contacts.json";

fn is_messaging_package(pkg: &str) -> bool {
    let low = pkg.to_ascii_lowercase();
    matches!(
        low.as_str(),
        "com.google.android.apps.messaging"
            | "com.samsung.android.messaging"
            | "com.android.mms"
            | "com.whatsapp"
            | "org.telegram.messenger"
            | "org.thoughtcrime.securesms"
            | "com.facebook.orca"
            | "com.discord"
            | "com.textra"
            | "com.viber.voip"
            | "com.google.android.apps.dynamite"
    )
}

fn parse_adb_contacts(raw: &str) -> Vec<PhoneContact> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for line in raw.lines() {
        let t = line.trim();
        if !t.starts_with("Row: ") {
            continue;
        }
        let Some(name_idx) = t.find("display_name=") else {
            continue;
        };
        let after_name = &t[name_idx + "display_name=".len()..];
        let Some(data_rel) = after_name.find(", data1=") else {
            continue;
        };
        let name = after_name[..data_rel].trim();
        let phone_raw = after_name[data_rel + ", data1=".len()..].trim();
        if name.is_empty() {
            continue;
        }
        if let Ok(clean_phone) = sanitize_sms_phone(phone_raw)
            && seen.insert(clean_phone.clone())
        {
            out.push(PhoneContact {
                name: name.to_owned(),
                phone: clean_phone,
                source: "phone".into(),
            });
        }
    }
    out.sort_by_key(|c| c.name.to_ascii_lowercase());
    out
}

fn contacts_path(dir: Option<&Path>) -> Option<PathBuf> {
    dir.map(|d| d.join(CONTACTS_FILE))
}

fn load_saved_contacts(dir: Option<&Path>) -> Vec<PhoneContact> {
    let Some(path) = contacts_path(dir) else {
        return Vec::new();
    };
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

fn save_contacts_file(dir: Option<&Path>, list: &[PhoneContact]) -> Result<(), String> {
    let Some(path) = contacts_path(dir) else {
        return Err("Preferences directory is unavailable.".into());
    };
    crate::secrets::write_json_atomic(&path, list);
    Ok(())
}

fn launch_scrcpy(serial: &str, stay_awake: bool, turn_screen_off: bool, max_fps: u32) -> Result<(), String> {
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
    Ok(())
}

fn read_win_clipboard() -> Result<String, String> {
    use windows_sys::Win32::System::{
        DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard},
        Memory::{GlobalLock, GlobalUnlock},
    };
    const CF_UNICODETEXT: u32 = 13;
    const MAX_UTF16_LEN: usize = 64 * 1024;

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

        let handle = GetClipboardData(CF_UNICODETEXT);
        if handle.is_null() {
            return Ok(String::new());
        }
        let ptr = GlobalLock(handle) as *const u16;
        if ptr.is_null() {
            return Err("Failed locking Windows clipboard memory.".into());
        }
        struct LockGuard(*mut std::ffi::c_void);
        impl Drop for LockGuard {
            fn drop(&mut self) {
                unsafe {
                    GlobalUnlock(self.0);
                }
            }
        }
        let _lock = LockGuard(handle);

        let mut len = 0usize;
        while len < MAX_UTF16_LEN && *ptr.add(len) != 0 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(ptr, len);
        Ok(String::from_utf16_lossy(slice))
    }
}

fn write_win_clipboard(text: &str) -> Result<(), String> {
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
            return Err("Failed clearing Windows clipboard.".into());
        }
        let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes);
        if hmem.is_null() {
            return Err("Failed allocating memory for Windows clipboard.".into());
        }
        let dst = GlobalLock(hmem);
        if dst.is_null() {
            GlobalFree(hmem);
            return Err("Failed locking Windows clipboard allocation.".into());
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

pub fn execute(dir: Option<&Path>, action: PhoneLinkAction) -> Result<String, String> {
    match action {
        PhoneLinkAction::OpenWindowsPhoneLink => {
            dashboard_actions::shell_open("ms-phone:", None, false)?;
            Ok("Opened Windows Phone Link.".into())
        }
        PhoneLinkAction::OpenGoogleMessagesWeb => {
            dashboard_actions::shell_open("https://messages.google.com/web", None, false)?;
            Ok("Opened Google Messages for Web.".into())
        }
        PhoneLinkAction::MirrorMessagesApp {
            serial,
            stay_awake,
            turn_screen_off,
            max_fps,
        } => {
            if !valid_adb_target(&serial) {
                return Err("Invalid Android device serial.".into());
            }
            let adb = adb_executable().ok_or("ADB is not installed.")?;
            let open_res = Command::new(&adb)
                .args([
                    "-s",
                    serial.trim(),
                    "shell",
                    "am",
                    "start",
                    "-a",
                    "android.intent.action.MAIN",
                    "-c",
                    "android.intent.category.APP_MESSAGING",
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
            if !open_res.as_ref().is_ok_and(|o| o.status.success()) {
                let _ = Command::new(&adb)
                    .args([
                        "-s",
                        serial.trim(),
                        "shell",
                        "monkey",
                        "-p",
                        "com.google.android.apps.messaging",
                        "-c",
                        "android.intent.category.LAUNCHER",
                        "1",
                    ])
                    .creation_flags(CREATE_NO_WINDOW)
                    .output();
            }
            launch_scrcpy(&serial, stay_awake, turn_screen_off, max_fps)?;
            Ok(format!("Opened Messages app and launched scrcpy mirror for {serial}."))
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
            launch_scrcpy(&serial, stay_awake, turn_screen_off, max_fps)?;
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
        PhoneLinkAction::FetchNotifications { serial } => {
            if !valid_adb_target(&serial) {
                return Err("Invalid Android device serial.".into());
            }
            let adb = adb_executable().ok_or("ADB is not installed.")?;
            let out = run_adb_with_timeout(
                &adb,
                &["-s", serial.trim(), "shell", "dumpsys", "notification", "--noredact"],
                Duration::from_secs(12),
            )
            .map_err(|e| format!("Failed reading Android notifications: {e}"))?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
                return Err(if err.is_empty() {
                    "dumpsys notification failed.".into()
                } else {
                    err
                });
            }
            let text = String::from_utf8_lossy(&out.stdout);
            let list = parse_dumpsys_notifications(&text);
            Ok(serde_json::json!({
                "notifications": list,
                "total": list.len()
            })
            .to_string())
        }
        PhoneLinkAction::FetchSms { serial, limit } => {
            if !valid_adb_target(&serial) {
                return Err("Invalid Android device serial.".into());
            }
            let adb = adb_executable().ok_or("ADB is not installed.")?;
            let max_rows = if limit == 0 { 100 } else { limit.min(200) };

            let canon = run_adb_shell(
                &adb,
                &serial,
                "content query --uri content://mms-sms/canonical-addresses --projection _id:address",
            )
            .ok()
            .filter(|o| o.status.success())
            .map(|o| parse_canonical_addresses(&String::from_utf8_lossy(&o.stdout)))
            .unwrap_or_default();

            let mut threads = run_adb_shell(
                &adb,
                &serial,
                "content query --uri 'content://mms-sms/conversations?simple=true' --projection _id:date:recipient_ids:snippet --sort 'date DESC LIMIT 40'",
            )
            .ok()
            .filter(|o| o.status.success())
            .map(|o| parse_adb_conversations(&String::from_utf8_lossy(&o.stdout), &canon))
            .unwrap_or_default();

            let thread_addrs: std::collections::HashMap<String, String> = threads
                .iter()
                .map(|t| (t.thread_id.clone(), t.addresses.join(", ")))
                .collect();

            let sms_cmd = format!(
                "content query --uri content://sms --projection _id:thread_id:address:date:type:body --sort 'date DESC LIMIT {max_rows}'"
            );
            let out = run_adb_shell(&adb, &serial, &sms_cmd)
                .map_err(|e| format!("Failed querying Android SMS: {e}"))?;
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            let combined = format!("{stdout}\n{stderr}");
            let mut sms_restricted = false;
            let mut messages = if combined.contains("Permission Denial")
                || combined.contains("SecurityException")
                || !out.status.success()
            {
                sms_restricted = true;
                Vec::new()
            } else {
                parse_adb_content_sms(&stdout, max_rows)
            };

            let mms_msgs = fetch_mms_messages(&adb, &serial, None, 50, &thread_addrs);
            if !mms_msgs.is_empty() {
                messages.extend(mms_msgs);
                sms_restricted = false;
            }
            messages.sort_by_key(|m| std::cmp::Reverse(m.date_ms));

            // Fill blank conversation snippets (common for RCS/MMS) from latest loaded message.
            for t in &mut threads {
                if t.snippet.is_empty()
                    && let Some(m) = messages.iter().find(|m| m.thread_id == t.thread_id)
                {
                    t.snippet = m.body.clone();
                    if m.source == "mms" {
                        t.source = "mms".into();
                    }
                }
            }

            let mut notification_messages = Vec::new();
            if threads.is_empty() && messages.is_empty()
                && let Ok(nout) = run_adb_shell(&adb, &serial, "dumpsys notification --noredact")
                && nout.status.success()
            {
                let ntext = String::from_utf8_lossy(&nout.stdout);
                for (idx, n) in parse_dumpsys_notifications(&ntext)
                    .into_iter()
                    .filter(|n| is_messaging_package(&n.package) && !n.ongoing)
                    .enumerate()
                {
                    let sender = if n.title.trim().is_empty() {
                        n.app_name.clone()
                    } else {
                        n.title.clone()
                    };
                    notification_messages.push(PhoneSms {
                        id: format!("notif-{idx}-{}", n.post_time_ms),
                        thread_id: String::new(),
                        address: sender,
                        date_ms: n.post_time_ms,
                        direction: "inbox".into(),
                        body: n.text,
                        source: "notification".into(),
                        app_name: n.app_name,
                    });
                }
            }

            let fp_tid = threads
                .first()
                .map(|t| t.thread_id.as_str())
                .unwrap_or("0");
            let fp_date = threads
                .first()
                .map(|t| t.date_ms)
                .or_else(|| messages.first().map(|m| m.date_ms))
                .unwrap_or(0);
            let fingerprint = format!("{fp_tid}:{fp_date}");

            let note = if !threads.is_empty() {
                format!("Synced {} conversation(s) from device.", threads.len())
            } else if !messages.is_empty() {
                format!("Loaded {} message(s) from device.", messages.len())
            } else if !notification_messages.is_empty() {
                format!(
                    "Direct SMS access restricted — showing {} active messaging notification(s).",
                    notification_messages.len()
                )
            } else {
                "No conversations or active messaging notifications found.".into()
            };

            Ok(serde_json::json!({
                "threads": threads,
                "messages": messages,
                "notificationMessages": notification_messages,
                "smsRestricted": sms_restricted && threads.is_empty() && messages.is_empty(),
                "fingerprint": fingerprint,
                "note": note
            })
            .to_string())
        }
        PhoneLinkAction::FetchThread {
            serial,
            thread_id,
            limit,
        } => {
            if !valid_adb_target(&serial) {
                return Err("Invalid Android device serial.".into());
            }
            let tid = thread_id.trim();
            if tid.is_empty() || tid.len() > 20 || !tid.bytes().all(|b| b.is_ascii_digit()) {
                return Err("Invalid conversation thread ID.".into());
            }
            let adb = adb_executable().ok_or("ADB is not installed.")?;
            let max_rows = if limit == 0 { 80 } else { limit.min(200) };
            let sms_cmd = format!(
                "content query --uri content://sms --projection _id:thread_id:address:date:type:body --where 'thread_id={tid}' --sort 'date DESC LIMIT {max_rows}'"
            );
            let mut merged = run_adb_shell(&adb, &serial, &sms_cmd)
                .ok()
                .filter(|o| o.status.success())
                .map(|o| parse_adb_content_sms(&String::from_utf8_lossy(&o.stdout), max_rows))
                .unwrap_or_default();
            let mms_msgs = fetch_mms_messages(
                &adb,
                &serial,
                Some(&format!("thread_id={tid}")),
                max_rows,
                &std::collections::HashMap::new(),
            );
            merged.extend(mms_msgs);
            merged.sort_by(|a, b| a.date_ms.cmp(&b.date_ms).then_with(|| a.id.cmp(&b.id)));
            Ok(serde_json::json!({
                "threadId": tid,
                "messages": merged
            })
            .to_string())
        }
        PhoneLinkAction::PollSmsFingerprint { serial } => {
            if !valid_adb_target(&serial) {
                return Err("Invalid Android device serial.".into());
            }
            let adb = adb_executable().ok_or("ADB is not installed.")?;
            let mut tid = String::from("0");
            let mut date_ms: u64 = 0;

            if let Ok(out) = run_adb_shell_timeout(
                &adb,
                &serial,
                "content query --uri 'content://mms-sms/conversations?simple=true' --projection _id:date --sort 'date DESC LIMIT 1'",
                Duration::from_secs(5),
            ) && out.status.success()
            {
                let text = String::from_utf8_lossy(&out.stdout);
                if let Some(blk) = parse_row_blocks(&text).into_iter().next() {
                    let id = extract_row_field(&blk, "_id", &["date"]);
                    let d = extract_row_field(&blk, "date", &[])
                        .parse::<u64>()
                        .unwrap_or(0);
                    if !id.is_empty() || d > 0 {
                        tid = if id.is_empty() { "0".into() } else { id };
                        date_ms = if d > 0 && d < 10_000_000_000 {
                            d * 1000
                        } else {
                            d
                        };
                    }
                }
            }

            if date_ms == 0
                && let Ok(out) = run_adb_shell_timeout(
                    &adb,
                    &serial,
                    "content query --uri content://sms --projection _id:date --sort 'date DESC LIMIT 1'",
                    Duration::from_secs(5),
                )
                && out.status.success()
            {
                let text = String::from_utf8_lossy(&out.stdout);
                if let Some(blk) = parse_row_blocks(&text).into_iter().next() {
                    let id = extract_row_field(&blk, "_id", &["date"]);
                    let d = extract_row_field(&blk, "date", &[])
                        .parse::<u64>()
                        .unwrap_or(0);
                    tid = if id.is_empty() { "0".into() } else { id };
                    date_ms = d;
                }
            }

            Ok(serde_json::json!({
                "fingerprint": format!("{tid}:{date_ms}"),
                "threadId": tid,
                "dateMs": date_ms
            })
            .to_string())
        }
        PhoneLinkAction::FetchContacts { serial } => {
            let mut merged = load_saved_contacts(dir);
            let mut seen: std::collections::HashSet<String> =
                merged.iter().map(|c| c.phone.clone()).collect();
            let mut adb_blocked = false;
            if valid_adb_target(&serial)
                && let Some(adb) = adb_executable()
                && let Ok(out) = run_adb_with_timeout(
                    &adb,
                    &[
                        "-s",
                        serial.trim(),
                        "shell",
                        "content",
                        "query",
                        "--uri",
                        "content://com.android.contacts/data/phones",
                        "--projection",
                        "display_name:data1",
                    ],
                    Duration::from_secs(12),
                )
            {
                let stdout = String::from_utf8_lossy(&out.stdout);
                let stderr = String::from_utf8_lossy(&out.stderr);
                if stdout.contains("Permission Denial")
                    || stderr.contains("Permission Denial")
                    || stderr.contains("SecurityException")
                    || !out.status.success()
                {
                    adb_blocked = true;
                } else {
                    for c in parse_adb_contacts(&stdout) {
                        if seen.insert(c.phone.clone()) {
                            merged.push(c);
                        }
                    }
                }
            }
            merged.sort_by_key(|c| c.name.to_ascii_lowercase());
            Ok(serde_json::json!({
                "contacts": merged,
                "adbContactsBlocked": adb_blocked
            })
            .to_string())
        }
        PhoneLinkAction::SaveContact { name, phone } => {
            let clean_name = name.trim();
            if clean_name.is_empty() || clean_name.chars().count() > 64 {
                return Err("Enter a contact name (1–64 characters).".into());
            }
            let clean_phone = sanitize_sms_phone(&phone)?;
            let mut list = load_saved_contacts(dir);
            if let Some(existing) = list.iter_mut().find(|c| c.phone == clean_phone) {
                existing.name = clean_name.to_owned();
            } else {
                list.push(PhoneContact {
                    name: clean_name.to_owned(),
                    phone: clean_phone,
                    source: "saved".into(),
                });
            }
            list.sort_by_key(|c| c.name.to_ascii_lowercase());
            save_contacts_file(dir, &list)?;
            Ok(serde_json::json!({
                "message": format!("Saved contact {clean_name}."),
                "contacts": list
            })
            .to_string())
        }
        PhoneLinkAction::DeleteContact { phone } => {
            let clean_phone = sanitize_sms_phone(&phone)?;
            let mut list = load_saved_contacts(dir);
            let before = list.len();
            list.retain(|c| c.phone != clean_phone);
            if list.len() != before {
                save_contacts_file(dir, &list)?;
            }
            Ok(serde_json::json!({
                "message": "Removed saved contact.",
                "contacts": list
            })
            .to_string())
        }
        PhoneLinkAction::SendSms {
            serial,
            phone,
            body,
        } => {
            if !valid_adb_target(&serial) {
                return Err("Invalid Android device serial.".into());
            }
            let clean_phone = sanitize_sms_phone(&phone)?;
            let clean_body = body.replace(['\0', '\r'], "").trim().to_owned();
            if clean_body.is_empty() {
                return Err("Enter a message body to send.".into());
            }
            if clean_body.chars().count() > 1000 {
                return Err("Message body must be 1000 characters or fewer.".into());
            }
            let adb = adb_executable().ok_or("ADB is not installed.")?;
            let win_dump = run_adb_shell(&adb, &serial, "dumpsys window")
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                .unwrap_or_default();
            let pwr_dump = run_adb_shell(&adb, &serial, "dumpsys power")
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                .unwrap_or_default();
            let (is_locked, is_asleep) = parse_lockscreen_state(&win_dump, &pwr_dump);

            let sh_cmd = format!(
                "am start -a android.intent.action.SENDTO -d {} --es sms_body {} --ez exit_on_sent true",
                android_sh_quote(&format!("sms:{clean_phone}")),
                android_sh_quote(&clean_body)
            );

            if is_locked {
                let _ = run_adb_shell(&adb, &serial, &sh_cmd);
                return Ok(serde_json::json!({
                    "sent": false,
                    "locked": true,
                    "message": "Phone is locked — opened pre-filled draft. Unlock your phone to auto-send directly from CoreWatch."
                })
                .to_string());
            }

            if is_asleep {
                let _ = run_adb_shell(&adb, &serial, "input keyevent 224");
                std::thread::sleep(std::time::Duration::from_millis(350));
            }

            let out = run_adb_shell(&adb, &serial, &sh_cmd)
                .map_err(|e| format!("Failed opening SMS composer on phone: {e}"))?;
            if !out.status.success() {
                return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
            }

            for wait_ms in [750u64, 650u64] {
                std::thread::sleep(std::time::Duration::from_millis(wait_ms));
                let mut xml = run_adb_shell_timeout(
                    &adb,
                    &serial,
                    "uiautomator dump /dev/tty",
                    Duration::from_secs(6),
                )
                .ok()
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                .unwrap_or_default();
                if !xml.contains("<node ") {
                    xml = run_adb_shell_timeout(
                        &adb,
                        &serial,
                        "uiautomator dump /sdcard/cw_sms_ui.xml >/dev/null 2>&1 && cat /sdcard/cw_sms_ui.xml; rm -f /sdcard/cw_sms_ui.xml",
                        Duration::from_secs(6),
                    )
                    .ok()
                    .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                    .unwrap_or_default();
                }
                if let Some((cx, cy)) = find_send_button_center(&xml) {
                    let tap_res = run_adb_shell(&adb, &serial, &format!("input tap {cx} {cy}"))?;
                    if tap_res.status.success() {
                        std::thread::sleep(std::time::Duration::from_millis(500));
                        return Ok(serde_json::json!({
                            "sent": true,
                            "locked": false,
                            "message": format!("Sent message to {clean_phone}.")
                        })
                        .to_string());
                    }
                }
            }

            Ok(serde_json::json!({
                "sent": false,
                "locked": false,
                "message": format!("Opened message draft for {clean_phone} on phone (could not locate Send button automatically — tap Send on phone).")
            })
            .to_string())
        }
        PhoneLinkAction::PushClipboard { serial, text } => {
            if !valid_adb_target(&serial) {
                return Err("Invalid Android device serial.".into());
            }
            let payload = match text.map(|s| s.trim_end_matches('\0').to_owned()) {
                Some(s) if !s.trim().is_empty() => s,
                _ => read_win_clipboard()?,
            };
            if payload.is_empty() {
                return Err("Windows clipboard is empty (or does not contain text).".into());
            }
            if payload.chars().count() > 4096 {
                return Err("Clipboard text exceeds 4,096 characters.".into());
            }
            let adb = adb_executable().ok_or("ADB is not installed.")?;
            let sh_cmd = format!("cmd clipboard set {}", android_sh_quote(&payload));
            let out = Command::new(adb)
                .args(["-s", serial.trim(), "shell", &sh_cmd])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map_err(|e| format!("Failed pushing clipboard to Android: {e}"))?;
            let combined = format!(
                "{} {}",
                String::from_utf8_lossy(&out.stdout).trim(),
                String::from_utf8_lossy(&out.stderr).trim()
            );
            if !out.status.success()
                || combined.to_ascii_lowercase().contains("unknown command")
                || combined.to_ascii_lowercase().contains("no shell command")
            {
                return Err(
                    "Android clipboard CLI ('cmd clipboard set') is unsupported on this device (requires Android 12+)."
                        .into(),
                );
            }
            let preview: String = payload.chars().take(160).collect();
            Ok(serde_json::json!({
                "message": "Pushed clipboard to Android device.",
                "preview": preview
            })
            .to_string())
        }
        PhoneLinkAction::PullClipboard { serial } => {
            if !valid_adb_target(&serial) {
                return Err("Invalid Android device serial.".into());
            }
            let adb = adb_executable().ok_or("ADB is not installed.")?;
            let out = Command::new(adb)
                .args(["-s", serial.trim(), "shell", "cmd", "clipboard", "get"])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map_err(|e| format!("Failed reading Android clipboard: {e}"))?;
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            let err_low = format!("{stdout} {stderr}").to_ascii_lowercase();
            if !out.status.success()
                || err_low.contains("unknown command")
                || err_low.contains("no shell command")
            {
                return Err(
                    "Android clipboard CLI ('cmd clipboard get') is unsupported on this device (requires Android 12+)."
                        .into(),
                );
            }
            let text = stdout.trim_end_matches(&['\r', '\n'][..]).to_owned();
            if text.is_empty() {
                return Err("Android clipboard is empty (or app focus restricted reading).".into());
            }
            write_win_clipboard(&text)?;
            Ok(serde_json::json!({
                "message": "Pulled Android clipboard to Windows PC.",
                "text": text
            })
            .to_string())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dumpsys_notifications_and_ongoing_flags() {
        let sample = r#"
  Notification List:
    NotificationRecord(0xabc123: pkg=com.discord user=UserHandle{0} id=1)
      when=1735000000000
      mUpdateTimeMs=1735000005000
      flags=0x0
        android.title=String (Alex)
        android.text=String (Hop on voice chat?)
        android.subText=String (#general)
    NotificationRecord(0xdef456: pkg=com.spotify.music user=UserHandle{0} id=2)
      when=1735000001000
      flags=0x2 FLAG_ONGOING_EVENT
        android.title=String (Now Playing)
        android.text=String (Midnight City)
"#;
        let parsed = parse_dumpsys_notifications(sample);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].app_name, "Discord");
        assert_eq!(parsed[0].title, "Alex");
        assert_eq!(parsed[0].text, "Hop on voice chat?");
        assert_eq!(parsed[0].sub_text, "#general");
        assert!(!parsed[0].ongoing);
        assert_eq!(parsed[1].app_name, "Spotify");
        assert!(parsed[1].ongoing);
    }

    #[test]
    fn parses_multiline_sms_with_commas() {
        let sample = "Row: 0 _id=12, address=+15551234567, date=1735000100000, type=1, body=Hey, are you free?\nLet's game tonight.\nRow: 1 _id=11, address=+15551234567, date=1735000050000, type=2, body=Yep, see you at 8!\n";
        let sms = parse_adb_content_sms(sample, 10);
        assert_eq!(sms.len(), 2);
        assert_eq!(sms[0].direction, "inbox");
        assert_eq!(sms[0].address, "+15551234567");
        assert_eq!(sms[0].body, "Hey, are you free?\nLet's game tonight.");
        assert_eq!(sms[1].direction, "sent");
        assert_eq!(sms[1].body, "Yep, see you at 8!");
    }

    #[test]
    fn sanitizes_phone_and_quotes_android_shell() {
        assert_eq!(
            sanitize_sms_phone("+1 (555) 123-4567").unwrap(),
            "+15551234567"
        );
        assert!(sanitize_sms_phone("12").is_err());
        assert!(sanitize_sms_phone("555;rm -rf /").is_err());
        assert_eq!(android_sh_quote("it's ok"), "'it'\\''s ok'");
    }

    #[test]
    fn parses_adb_contacts_and_identifies_messaging_apps() {
        let raw = "Row: 0 display_name=Mom, data1=+1 (555) 222-3333\nRow: 1 display_name=Alex, data1=555-444-5555\nRow: 2 display_name=DupMom, data1=+15552223333\n";
        let contacts = parse_adb_contacts(raw);
        assert_eq!(contacts.len(), 2);
        assert_eq!(contacts[0].name, "Alex");
        assert_eq!(contacts[0].phone, "5554445555");
        assert_eq!(contacts[1].name, "Mom");
        assert_eq!(contacts[1].phone, "+15552223333");
        assert!(is_messaging_package("com.google.android.apps.messaging"));
        assert!(is_messaging_package("com.whatsapp"));
        assert!(!is_messaging_package("com.spotify.music"));
    }

    #[test]
    fn parses_conversations_canonical_addresses_and_mms_parts() {
        let canon_raw = "Row: 0 _id=4, address=+14423202254\nRow: 1 _id=769, address=+17604760890\n";
        let canon = parse_canonical_addresses(canon_raw);
        assert_eq!(canon.get("4").map(String::as_str), Some("+14423202254"));

        let conv_raw = "Row: 0 _id=514, date=1798457684000, recipient_ids=4, snippet=\nRow: 1 _id=795, date=1798428295000, recipient_ids=769, snippet=Shift Changed\nLine two\nRow: 2 _id=857, date=1798411356, recipient_ids=4 769, snippet=NULL\n";
        let convs = parse_adb_conversations(conv_raw, &canon);
        assert_eq!(convs.len(), 3);
        assert_eq!(convs[0].thread_id, "514");
        assert_eq!(convs[0].addresses, vec!["+14423202254"]);
        assert_eq!(convs[0].snippet, "");
        assert_eq!(convs[1].snippet, "Shift Changed\nLine two");
        assert_eq!(convs[2].date_ms, 1_798_411_356_000);
        assert_eq!(convs[2].addresses, vec!["+14423202254", "+17604760890"]);
        assert_eq!(convs[2].snippet, "");

        let parts_raw = "Row: 0 mid=26361, ct=application/smil, text=<smil/>\nRow: 1 mid=26361, ct=image/png, text=NULL\nRow: 2 mid=26361, ct=text/plain, text=Starting tonight\nRow: 3 mid=26362, ct=image/jpeg, text=NULL\n";
        let parts = parse_adb_mms_parts(parts_raw);
        assert_eq!(parts.get("26361").map(String::as_str), Some("Starting tonight"));
        assert_eq!(parts.get("26362").map(String::as_str), Some("[📎 Image]"));
    }

    #[test]
    fn finds_send_button_center_from_uiautomator_xml() {
        let xml = r#"<hierarchy><node index="0" resource-id="com.google.android.apps.messaging:id/send_message_button_icon" content-desc="Send SMS" enabled="false" bounds="[900,1900][1040,2040]" /><node index="1" content-desc="Send RCS message" enabled="true" bounds="[800,1800][920,1920]" /><node index="2" resource-id="com.google.android.apps.messaging:id/compose_message_send" content-desc="Send" enabled="true" bounds="[910,1810][1050,1950]" /></hierarchy>"#;
        assert_eq!(find_send_button_center(xml), Some((980, 1880)));

        let desc_only = r#"<hierarchy><node content-desc="Send message" enabled="true" bounds="[100,200][200,300]" /></hierarchy>"#;
        assert_eq!(find_send_button_center(desc_only), Some((150, 250)));

        let disabled_only = r#"<hierarchy><node resource-id="send_button" enabled="false" bounds="[100,200][200,300]" /></hierarchy>"#;
        assert_eq!(find_send_button_center(disabled_only), None);
    }

    #[test]
    fn detects_android_lockscreen_state() {
        assert_eq!(
            parse_lockscreen_state("isKeyguardShowing=false", "mWakefulness=Awake"),
            (false, false)
        );
        assert_eq!(
            parse_lockscreen_state("isKeyguardShowing=true", "mWakefulness=Asleep"),
            (true, true)
        );
        assert_eq!(
            parse_lockscreen_state("mDreamingLockscreen=true", "mWakefulness=Dozing"),
            (true, true)
        );
    }

    #[test]
    fn adb_command_timeout_kills_hung_subprocess() {
        let cmd = Path::new("cmd.exe");
        let start = Instant::now();
        let res = run_adb_with_timeout(
            cmd,
            &["/C", "ping -n 6 127.0.0.1 >nul"],
            Duration::from_millis(200),
        );
        assert!(res.is_err(), "expected timeout error");
        assert!(
            res.unwrap_err().contains("timed out"),
            "error should mention timeout"
        );
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "timed-out subprocess should be killed promptly"
        );
    }
}
