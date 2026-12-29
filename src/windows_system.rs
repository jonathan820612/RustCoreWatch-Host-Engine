use crate::{native, system_controls};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    os::windows::process::CommandExt,
    path::PathBuf,
    process::Command,
    sync::Mutex,
    thread,
    time::Duration,
};
use windows_sys::Win32::System::Services::{
    SERVICE_AUTO_START, SERVICE_CHANGE_CONFIG, SERVICE_DISABLED, SERVICE_QUERY_STATUS,
    SERVICE_START, SERVICE_STOP,
};
use winreg::{
    RegKey,
    enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE},
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CLASSIC_MENU_CLSID: &str =
    r"Software\Classes\CLSID\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}";
const CLASSIC_MENU_INPROC: &str =
    r"Software\Classes\CLSID\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}\InprocServer32";
const USB_SUBGROUP_GUID: &str = "2a737441-1930-4402-8d77-b2bebba308a3";
const USB_SUSPEND_GUID: &str = "48e6b7a6-50f5-4782-a5d4-53bb8f07e226";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TweakItem {
    pub id: String,
    pub title: String,
    pub category: String,
    pub tier: String,
    pub description: String,
    pub warning: Option<String>,
    pub requires_admin: bool,
    pub win11_only: bool,
    pub needs_explorer_restart: bool,
    pub needs_reboot: bool,
    pub applicable: bool,
    pub enabled: bool,
    pub has_backup: bool,
    pub live_detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LockoutPolicy {
    pub threshold: u32,
    pub duration_min: u32,
    pub window_min: u32,
    pub max_pw_age_unlimited: bool,
    pub max_pw_age_days: Option<u32>,
    pub raw_ok: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresetDef {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub description: String,
    pub tweaks: BTreeMap<String, bool>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowsSystemSnapshot {
    pub os_caption: String,
    pub os_build: u32,
    pub os_display_version: String,
    pub is_win11: bool,
    pub is_admin: bool,
    pub rdp_enabled: bool,
    pub hello_pin_configured: Option<bool>,
    pub lockout_policy: LockoutPolicy,
    pub tweaks: Vec<TweakItem>,
    pub presets: Vec<PresetDef>,
    pub backup_count: usize,
    pub last_batch_count: usize,
    pub needs_explorer_restart: bool,
    pub needs_reboot: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WindowsSystemAction {
    ApplyBatch {
        changes: BTreeMap<String, bool>,
    },
    SetLockoutPolicy {
        threshold: u32,
        duration_min: Option<u32>,
        window_min: Option<u32>,
    },
    RevertOne {
        id: String,
    },
    UndoLastBatch,
    RestoreAllBackups,
    RestartExplorer,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowsSystemResponse {
    pub snapshot: WindowsSystemSnapshot,
    pub message: String,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RegValueBackup {
    hive: String,
    subkey: String,
    name: String,
    existed: bool,
    value_kind: String,
    dword: Option<u32>,
    string: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum TweakBackup {
    RegValues {
        values: Vec<RegValueBackup>,
    },
    ClsidKey {
        existed: bool,
        default_val: Option<String>,
    },
    ServiceStart {
        name: String,
        start_type: u32,
        was_running: bool,
    },
    LockoutThreshold {
        threshold: u32,
    },
    MaxPwAge {
        unlimited: bool,
        days: Option<u32>,
    },
    Hibernation {
        enabled: bool,
    },
    UsbSuspend {
        ac_value: u32,
    },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BackupStore {
    backups: BTreeMap<String, TweakBackup>,
    last_batch: Vec<String>,
}

impl BackupStore {
    fn capture_once(&mut self, tweak_id: &str, backup: TweakBackup) {
        self.backups.entry(tweak_id.to_owned()).or_insert(backup);
    }
}

#[derive(Clone, Copy)]
enum Hive {
    Hkcu,
    Hklm,
}

impl Hive {
    fn as_str(self) -> &'static str {
        match self {
            Hive::Hkcu => "HKCU",
            Hive::Hklm => "HKLM",
        }
    }

    fn root(self) -> RegKey {
        match self {
            Hive::Hkcu => RegKey::predef(HKEY_CURRENT_USER),
            Hive::Hklm => RegKey::predef(HKEY_LOCAL_MACHINE),
        }
    }
}

#[derive(Clone, Copy)]
enum RegSpecVal {
    Dword(u32),
    Sz(&'static str),
}

#[derive(Clone, Copy)]
struct RegEntry {
    hive: Hive,
    subkey: &'static str,
    name: &'static str,
    on: RegSpecVal,
    off: RegSpecVal,
}

#[derive(Clone, Copy)]
enum TweakKind {
    Reg(&'static [RegEntry]),
    ClassicContextMenu,
    DiagTrackService,
    LockoutThreshold,
    MaxPwAge,
    Hibernation,
    UsbSuspend,
}

struct TweakDef {
    id: &'static str,
    title: &'static str,
    category: &'static str,
    tier: &'static str,
    description: &'static str,
    warning: Option<&'static str>,
    requires_admin: bool,
    win11_only: bool,
    needs_explorer_restart: bool,
    needs_reboot: bool,
    kind: TweakKind,
}

const REG_TELEMETRY_MIN: &[RegEntry] = &[RegEntry {
    hive: Hive::Hklm,
    subkey: r"SOFTWARE\Policies\Microsoft\Windows\DataCollection",
    name: "AllowTelemetry",
    on: RegSpecVal::Dword(0),
    off: RegSpecVal::Dword(1),
}];

const REG_ADVERTISING_ID: &[RegEntry] = &[RegEntry {
    hive: Hive::Hkcu,
    subkey: r"Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo",
    name: "Enabled",
    on: RegSpecVal::Dword(0),
    off: RegSpecVal::Dword(1),
}];

const REG_START_SUGGESTIONS: &[RegEntry] = &[
    RegEntry {
        hive: Hive::Hkcu,
        subkey: r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager",
        name: "SubscribedContent-338388Enabled",
        on: RegSpecVal::Dword(0),
        off: RegSpecVal::Dword(1),
    },
    RegEntry {
        hive: Hive::Hkcu,
        subkey: r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager",
        name: "SubscribedContent-338389Enabled",
        on: RegSpecVal::Dword(0),
        off: RegSpecVal::Dword(1),
    },
    RegEntry {
        hive: Hive::Hkcu,
        subkey: r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager",
        name: "SubscribedContent-353694Enabled",
        on: RegSpecVal::Dword(0),
        off: RegSpecVal::Dword(1),
    },
    RegEntry {
        hive: Hive::Hkcu,
        subkey: r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager",
        name: "SubscribedContent-353696Enabled",
        on: RegSpecVal::Dword(0),
        off: RegSpecVal::Dword(1),
    },
    RegEntry {
        hive: Hive::Hkcu,
        subkey: r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager",
        name: "SoftLandingEnabled",
        on: RegSpecVal::Dword(0),
        off: RegSpecVal::Dword(1),
    },
    RegEntry {
        hive: Hive::Hkcu,
        subkey: r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager",
        name: "SystemPaneSuggestionsEnabled",
        on: RegSpecVal::Dword(0),
        off: RegSpecVal::Dword(1),
    },
];

const REG_ACTIVITY_HISTORY: &[RegEntry] = &[
    RegEntry {
        hive: Hive::Hklm,
        subkey: r"SOFTWARE\Policies\Microsoft\Windows\System",
        name: "EnableActivityFeed",
        on: RegSpecVal::Dword(0),
        off: RegSpecVal::Dword(1),
    },
    RegEntry {
        hive: Hive::Hklm,
        subkey: r"SOFTWARE\Policies\Microsoft\Windows\System",
        name: "PublishUserActivities",
        on: RegSpecVal::Dword(0),
        off: RegSpecVal::Dword(1),
    },
    RegEntry {
        hive: Hive::Hklm,
        subkey: r"SOFTWARE\Policies\Microsoft\Windows\System",
        name: "UploadUserActivities",
        on: RegSpecVal::Dword(0),
        off: RegSpecVal::Dword(1),
    },
];

const REG_FEEDBACK_NEVER: &[RegEntry] = &[RegEntry {
    hive: Hive::Hkcu,
    subkey: r"Software\Microsoft\Siuf\Rules",
    name: "NumberOfSIUFInPeriod",
    on: RegSpecVal::Dword(0),
    off: RegSpecVal::Dword(1),
}];

const REG_BING_START_SEARCH: &[RegEntry] = &[
    RegEntry {
        hive: Hive::Hkcu,
        subkey: r"Software\Policies\Microsoft\Windows\Explorer",
        name: "DisableSearchBoxSuggestions",
        on: RegSpecVal::Dword(1),
        off: RegSpecVal::Dword(0),
    },
    RegEntry {
        hive: Hive::Hkcu,
        subkey: r"Software\Microsoft\Windows\CurrentVersion\Search",
        name: "BingSearchEnabled",
        on: RegSpecVal::Dword(0),
        off: RegSpecVal::Dword(1),
    },
];

const REG_TAILORED_EXPERIENCES: &[RegEntry] = &[RegEntry {
    hive: Hive::Hkcu,
    subkey: r"Software\Microsoft\Windows\CurrentVersion\Privacy",
    name: "TailoredExperiencesWithDiagnosticDataEnabled",
    on: RegSpecVal::Dword(0),
    off: RegSpecVal::Dword(1),
}];

const REG_LOCKSCREEN_TIPS: &[RegEntry] = &[
    RegEntry {
        hive: Hive::Hkcu,
        subkey: r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager",
        name: "RotatingLockScreenOverlayEnabled",
        on: RegSpecVal::Dword(0),
        off: RegSpecVal::Dword(1),
    },
    RegEntry {
        hive: Hive::Hkcu,
        subkey: r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager",
        name: "SubscribedContent-338387Enabled",
        on: RegSpecVal::Dword(0),
        off: RegSpecVal::Dword(1),
    },
];

const REG_REQUIRE_CAD: &[RegEntry] = &[RegEntry {
    hive: Hive::Hklm,
    subkey: r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System",
    name: "DisableCAD",
    on: RegSpecVal::Dword(0),
    off: RegSpecVal::Dword(1),
}];

const REG_HIDE_FAST_USER_SWITCH: &[RegEntry] = &[RegEntry {
    hive: Hive::Hklm,
    subkey: r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System",
    name: "HideFastUserSwitching",
    on: RegSpecVal::Dword(1),
    off: RegSpecVal::Dword(0),
}];

const REG_SHOW_FILE_EXT: &[RegEntry] = &[RegEntry {
    hive: Hive::Hkcu,
    subkey: r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
    name: "HideFileExt",
    on: RegSpecVal::Dword(0),
    off: RegSpecVal::Dword(1),
}];

const REG_SHOW_HIDDEN_FILES: &[RegEntry] = &[RegEntry {
    hive: Hive::Hkcu,
    subkey: r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
    name: "Hidden",
    on: RegSpecVal::Dword(1),
    off: RegSpecVal::Dword(2),
}];

const REG_EXPLORER_THIS_PC: &[RegEntry] = &[RegEntry {
    hive: Hive::Hkcu,
    subkey: r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
    name: "LaunchTo",
    on: RegSpecVal::Dword(1),
    off: RegSpecVal::Dword(2),
}];

const REG_TASKBAR_LEFT: &[RegEntry] = &[RegEntry {
    hive: Hive::Hkcu,
    subkey: r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
    name: "TaskbarAl",
    on: RegSpecVal::Dword(0),
    off: RegSpecVal::Dword(1),
}];

const REG_HIDE_WIDGETS: &[RegEntry] = &[RegEntry {
    hive: Hive::Hkcu,
    subkey: r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
    name: "TaskbarDa",
    on: RegSpecVal::Dword(0),
    off: RegSpecVal::Dword(1),
}];

const REG_HIDE_TASKVIEW: &[RegEntry] = &[RegEntry {
    hive: Hive::Hkcu,
    subkey: r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
    name: "ShowTaskViewButton",
    on: RegSpecVal::Dword(0),
    off: RegSpecVal::Dword(1),
}];

const REG_TASKBAR_END_TASK: &[RegEntry] = &[RegEntry {
    hive: Hive::Hkcu,
    subkey: r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced\TaskbarDeveloperSettings",
    name: "TaskbarEndTask",
    on: RegSpecVal::Dword(1),
    off: RegSpecVal::Dword(0),
}];

const REG_CLIPBOARD_HISTORY: &[RegEntry] = &[RegEntry {
    hive: Hive::Hkcu,
    subkey: r"Software\Microsoft\Clipboard",
    name: "EnableClipboardHistory",
    on: RegSpecVal::Dword(1),
    off: RegSpecVal::Dword(0),
}];

const REG_LONG_PATHS: &[RegEntry] = &[RegEntry {
    hive: Hive::Hklm,
    subkey: r"SYSTEM\CurrentControlSet\Control\FileSystem",
    name: "LongPathsEnabled",
    on: RegSpecVal::Dword(1),
    off: RegSpecVal::Dword(0),
}];

const REG_DISABLE_MOUSE_ACCEL: &[RegEntry] = &[
    RegEntry {
        hive: Hive::Hkcu,
        subkey: r"Control Panel\Mouse",
        name: "MouseSpeed",
        on: RegSpecVal::Sz("0"),
        off: RegSpecVal::Sz("1"),
    },
    RegEntry {
        hive: Hive::Hkcu,
        subkey: r"Control Panel\Mouse",
        name: "MouseThreshold1",
        on: RegSpecVal::Sz("0"),
        off: RegSpecVal::Sz("6"),
    },
    RegEntry {
        hive: Hive::Hkcu,
        subkey: r"Control Panel\Mouse",
        name: "MouseThreshold2",
        on: RegSpecVal::Sz("0"),
        off: RegSpecVal::Sz("10"),
    },
];

const REG_DISABLE_STICKY_KEYS: &[RegEntry] = &[RegEntry {
    hive: Hive::Hkcu,
    subkey: r"Control Panel\Accessibility\StickyKeys",
    name: "Flags",
    on: RegSpecVal::Sz("506"),
    off: RegSpecVal::Sz("510"),
}];

const REG_DISABLE_GAME_DVR: &[RegEntry] = &[
    RegEntry {
        hive: Hive::Hkcu,
        subkey: r"System\GameConfigStore",
        name: "GameDVR_Enabled",
        on: RegSpecVal::Dword(0),
        off: RegSpecVal::Dword(1),
    },
    RegEntry {
        hive: Hive::Hkcu,
        subkey: r"Software\Microsoft\Windows\CurrentVersion\GameDVR",
        name: "AppCaptureEnabled",
        on: RegSpecVal::Dword(0),
        off: RegSpecVal::Dword(1),
    },
];

const REG_HAGS_ENABLED: &[RegEntry] = &[RegEntry {
    hive: Hive::Hklm,
    subkey: r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers",
    name: "HwSchMode",
    on: RegSpecVal::Dword(2),
    off: RegSpecVal::Dword(1),
}];

const REG_DISABLE_FAST_STARTUP: &[RegEntry] = &[RegEntry {
    hive: Hive::Hklm,
    subkey: r"SYSTEM\CurrentControlSet\Control\Session Manager\Power",
    name: "HiberbootEnabled",
    on: RegSpecVal::Dword(0),
    off: RegSpecVal::Dword(1),
}];

const REG_WU_NO_AUTO_REBOOT: &[RegEntry] = &[RegEntry {
    hive: Hive::Hklm,
    subkey: r"SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate\AU",
    name: "NoAutoRebootWithLoggedOnUsers",
    on: RegSpecVal::Dword(1),
    off: RegSpecVal::Dword(0),
}];

const REG_WU_EXCLUDE_DRIVERS: &[RegEntry] = &[RegEntry {
    hive: Hive::Hklm,
    subkey: r"SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate",
    name: "ExcludeWUDriversInQualityUpdate",
    on: RegSpecVal::Dword(1),
    off: RegSpecVal::Dword(0),
}];

const REG_WU_DISABLE_P2P: &[RegEntry] = &[RegEntry {
    hive: Hive::Hklm,
    subkey: r"SOFTWARE\Policies\Microsoft\Windows\DeliveryOptimization",
    name: "DODownloadMode",
    on: RegSpecVal::Dword(0),
    off: RegSpecVal::Dword(1),
}];

const REG_EDGE_NO_BG: &[RegEntry] = &[
    RegEntry {
        hive: Hive::Hklm,
        subkey: r"SOFTWARE\Policies\Microsoft\Edge",
        name: "StartupBoostEnabled",
        on: RegSpecVal::Dword(0),
        off: RegSpecVal::Dword(1),
    },
    RegEntry {
        hive: Hive::Hklm,
        subkey: r"SOFTWARE\Policies\Microsoft\Edge",
        name: "BackgroundModeEnabled",
        on: RegSpecVal::Dword(0),
        off: RegSpecVal::Dword(1),
    },
];

const REG_DISABLE_BG_APPS: &[RegEntry] = &[RegEntry {
    hive: Hive::Hkcu,
    subkey: r"Software\Microsoft\Windows\CurrentVersion\BackgroundAccessApplications",
    name: "GlobalUserDisabled",
    on: RegSpecVal::Dword(1),
    off: RegSpecVal::Dword(0),
}];

const REG_DISABLE_STARTUP_SOUND: &[RegEntry] = &[RegEntry {
    hive: Hive::Hklm,
    subkey: r"SOFTWARE\Microsoft\Windows\CurrentVersion\Authentication\LogonUI\BootAnimation",
    name: "DisableStartupSound",
    on: RegSpecVal::Dword(1),
    off: RegSpecVal::Dword(0),
}];

const TWEAKS: &[TweakDef] = &[
    // Privacy & Telemetry
    TweakDef {
        id: "telemetry_min",
        title: "Minimum Diagnostic Telemetry",
        category: "privacy",
        tier: "standard",
        description: "Set AllowTelemetry policy to the minimum level supported on this Windows edition (0 = Security on Ent/Edu, Basic on Home/Pro).",
        warning: None,
        requires_admin: true,
        win11_only: false,
        needs_explorer_restart: false,
        needs_reboot: false,
        kind: TweakKind::Reg(REG_TELEMETRY_MIN),
    },
    TweakDef {
        id: "advertising_id",
        title: "Disable Advertising ID",
        category: "privacy",
        tier: "safe",
        description: "Stop Windows from using a per-user advertising ID to personalize app ads.",
        warning: None,
        requires_admin: false,
        win11_only: false,
        needs_explorer_restart: false,
        needs_reboot: false,
        kind: TweakKind::Reg(REG_ADVERTISING_ID),
    },
    TweakDef {
        id: "start_suggestions",
        title: "Disable Start & Settings Suggestions",
        category: "privacy",
        tier: "safe",
        description: "Turn off promoted apps, tips, tricks, and suggestion banners in Start and Settings.",
        warning: None,
        requires_admin: false,
        win11_only: false,
        needs_explorer_restart: false,
        needs_reboot: false,
        kind: TweakKind::Reg(REG_START_SUGGESTIONS),
    },
    TweakDef {
        id: "activity_history",
        title: "Disable Activity History & Sync",
        category: "privacy",
        tier: "standard",
        description: "Stop Windows from collecting or uploading Timeline/Activity History events.",
        warning: None,
        requires_admin: true,
        win11_only: false,
        needs_explorer_restart: false,
        needs_reboot: false,
        kind: TweakKind::Reg(REG_ACTIVITY_HISTORY),
    },
    TweakDef {
        id: "feedback_never",
        title: "Silence Windows Feedback Prompts",
        category: "privacy",
        tier: "safe",
        description: "Set Windows feedback request frequency to Never.",
        warning: None,
        requires_admin: false,
        win11_only: false,
        needs_explorer_restart: false,
        needs_reboot: false,
        kind: TweakKind::Reg(REG_FEEDBACK_NEVER),
    },
    TweakDef {
        id: "bing_start_search",
        title: "Local-Only Start Search (No Bing)",
        category: "privacy",
        tier: "safe",
        description: "Disable web/Bing search suggestions inside Start Menu and taskbar search.",
        warning: None,
        requires_admin: false,
        win11_only: false,
        needs_explorer_restart: true,
        needs_reboot: false,
        kind: TweakKind::Reg(REG_BING_START_SEARCH),
    },
    TweakDef {
        id: "tailored_experiences",
        title: "Disable Tailored Experiences",
        category: "privacy",
        tier: "safe",
        description: "Prevent Windows from using diagnostic data for personalized tips and ads.",
        warning: None,
        requires_admin: false,
        win11_only: false,
        needs_explorer_restart: false,
        needs_reboot: false,
        kind: TweakKind::Reg(REG_TAILORED_EXPERIENCES),
    },
    TweakDef {
        id: "lockscreen_tips",
        title: "Disable Lock Screen Tips & Ads",
        category: "privacy",
        tier: "safe",
        description: "Hide Spotlight trivia overlays and Store suggestions on the lock screen.",
        warning: None,
        requires_admin: false,
        win11_only: false,
        needs_explorer_restart: false,
        needs_reboot: false,
        kind: TweakKind::Reg(REG_LOCKSCREEN_TIPS),
    },
    TweakDef {
        id: "diagtrack_service",
        title: "Disable DiagTrack Telemetry Service",
        category: "privacy",
        tier: "advanced",
        description: "Stop and disable Connected User Experiences and Telemetry (DiagTrack) via Win32 SCM.",
        warning: Some("Disabling DiagTrack may prevent optional Windows Insider previews and certain Microsoft Store diagnostic features."),
        requires_admin: true,
        win11_only: false,
        needs_explorer_restart: false,
        needs_reboot: false,
        kind: TweakKind::DiagTrackService,
    },
    // Account & Sign-In Safety
    TweakDef {
        id: "disable_account_lockout",
        title: "Disable Account Lockout (Threshold = 0)",
        category: "account",
        tier: "advanced",
        description: "Prevent Windows from locking local accounts after repeated failed sign-in attempts.",
        warning: Some("Reduces brute-force protection. Only disable on trusted home PCs without exposed RDP/remote sign-in."),
        requires_admin: true,
        win11_only: false,
        needs_explorer_restart: false,
        needs_reboot: false,
        kind: TweakKind::LockoutThreshold,
    },
    TweakDef {
        id: "never_expire_local_pw",
        title: "Never Expire Local Passwords",
        category: "account",
        tier: "standard",
        description: "Set maximum password age to unlimited so local accounts are not forced into surprise resets.",
        warning: None,
        requires_admin: true,
        win11_only: false,
        needs_explorer_restart: false,
        needs_reboot: false,
        kind: TweakKind::MaxPwAge,
    },
    TweakDef {
        id: "require_ctrl_alt_del",
        title: "Require Ctrl+Alt+Delete at Sign-In",
        category: "account",
        tier: "standard",
        description: "Force the Secure Attention Sequence before entering credentials on the lock screen.",
        warning: None,
        requires_admin: true,
        win11_only: false,
        needs_explorer_restart: false,
        needs_reboot: false,
        kind: TweakKind::Reg(REG_REQUIRE_CAD),
    },
    TweakDef {
        id: "hide_fast_user_switch",
        title: "Hide Fast User Switching",
        category: "account",
        tier: "standard",
        description: "Remove the quick account switcher from the sign-in screen and Start Menu.",
        warning: None,
        requires_admin: true,
        win11_only: false,
        needs_explorer_restart: false,
        needs_reboot: false,
        kind: TweakKind::Reg(REG_HIDE_FAST_USER_SWITCH),
    },
    // Explorer, Shell & Taskbar UX
    TweakDef {
        id: "classic_context_menu",
        title: "Classic Right-Click Context Menu",
        category: "explorer",
        tier: "safe",
        description: "Restore the full Windows 10-style context menu without clicking 'Show more options'.",
        warning: None,
        requires_admin: false,
        win11_only: true,
        needs_explorer_restart: true,
        needs_reboot: false,
        kind: TweakKind::ClassicContextMenu,
    },
    TweakDef {
        id: "show_file_extensions",
        title: "Show File Extensions",
        category: "explorer",
        tier: "safe",
        description: "Always display full extensions (e.g., .exe, .ps1, .json) in File Explorer.",
        warning: None,
        requires_admin: false,
        win11_only: false,
        needs_explorer_restart: false,
        needs_reboot: false,
        kind: TweakKind::Reg(REG_SHOW_FILE_EXT),
    },
    TweakDef {
        id: "show_hidden_files",
        title: "Show Hidden Files & Folders",
        category: "explorer",
        tier: "safe",
        description: "Reveal hidden items such as AppData and dotfiles inside File Explorer.",
        warning: None,
        requires_admin: false,
        win11_only: false,
        needs_explorer_restart: false,
        needs_reboot: false,
        kind: TweakKind::Reg(REG_SHOW_HIDDEN_FILES),
    },
    TweakDef {
        id: "explorer_this_pc",
        title: "Open Explorer to 'This PC'",
        category: "explorer",
        tier: "safe",
        description: "Default new File Explorer windows to This PC instead of Home/Quick Access.",
        warning: None,
        requires_admin: false,
        win11_only: false,
        needs_explorer_restart: false,
        needs_reboot: false,
        kind: TweakKind::Reg(REG_EXPLORER_THIS_PC),
    },
    TweakDef {
        id: "taskbar_left_align",
        title: "Left-Align Taskbar Icons",
        category: "explorer",
        tier: "safe",
        description: "Align Windows 11 taskbar icons to the left edge instead of center.",
        warning: None,
        requires_admin: false,
        win11_only: true,
        needs_explorer_restart: false,
        needs_reboot: false,
        kind: TweakKind::Reg(REG_TASKBAR_LEFT),
    },
    TweakDef {
        id: "hide_taskbar_widgets",
        title: "Hide Taskbar Widgets Button",
        category: "explorer",
        tier: "safe",
        description: "Remove the weather/news Widgets button from the Windows 11 taskbar.",
        warning: None,
        requires_admin: false,
        win11_only: true,
        needs_explorer_restart: false,
        needs_reboot: false,
        kind: TweakKind::Reg(REG_HIDE_WIDGETS),
    },
    TweakDef {
        id: "hide_taskbar_taskview",
        title: "Hide Task View Button",
        category: "explorer",
        tier: "safe",
        description: "Hide the Task View desktop switcher button from the taskbar.",
        warning: None,
        requires_admin: false,
        win11_only: false,
        needs_explorer_restart: false,
        needs_reboot: false,
        kind: TweakKind::Reg(REG_HIDE_TASKVIEW),
    },
    TweakDef {
        id: "taskbar_end_task",
        title: "Enable 'End Task' on Taskbar",
        category: "explorer",
        tier: "safe",
        description: "Add the native Windows 11 'End task' action directly to taskbar icon right-click menus.",
        warning: None,
        requires_admin: false,
        win11_only: true,
        needs_explorer_restart: false,
        needs_reboot: false,
        kind: TweakKind::Reg(REG_TASKBAR_END_TASK),
    },
    TweakDef {
        id: "clipboard_history",
        title: "Enable Clipboard History (Win+V)",
        category: "explorer",
        tier: "safe",
        description: "Keep multiple copied snippets accessible through the native Win+V history panel.",
        warning: None,
        requires_admin: false,
        win11_only: false,
        needs_explorer_restart: false,
        needs_reboot: false,
        kind: TweakKind::Reg(REG_CLIPBOARD_HISTORY),
    },
    TweakDef {
        id: "long_paths",
        title: "Enable Win32 Long Paths (>260 chars)",
        category: "explorer",
        tier: "standard",
        description: "Remove the legacy MAX_PATH limitation for Rust, Node, Git, and deep project trees.",
        warning: None,
        requires_admin: true,
        win11_only: false,
        needs_explorer_restart: false,
        needs_reboot: false,
        kind: TweakKind::Reg(REG_LONG_PATHS),
    },
    // Performance, Gaming & Power
    TweakDef {
        id: "disable_mouse_accel",
        title: "Disable Mouse Acceleration (1:1 Raw)",
        category: "performance",
        tier: "safe",
        description: "Turn off Enhance Pointer Precision for consistent 1:1 mouse tracking.",
        warning: None,
        requires_admin: false,
        win11_only: false,
        needs_explorer_restart: false,
        needs_reboot: false,
        kind: TweakKind::Reg(REG_DISABLE_MOUSE_ACCEL),
    },
    TweakDef {
        id: "disable_sticky_keys",
        title: "Disable Sticky Keys 5x Shift Shortcut",
        category: "performance",
        tier: "safe",
        description: "Stop accidental Sticky Keys popups when tapping Shift rapidly in games.",
        warning: None,
        requires_admin: false,
        win11_only: false,
        needs_explorer_restart: false,
        needs_reboot: false,
        kind: TweakKind::Reg(REG_DISABLE_STICKY_KEYS),
    },
    TweakDef {
        id: "disable_game_dvr",
        title: "Disable Background Game DVR Capture",
        category: "performance",
        tier: "safe",
        description: "Turn off Xbox Game Bar background video capture when using OBS or Capture & Compare.",
        warning: None,
        requires_admin: false,
        win11_only: false,
        needs_explorer_restart: false,
        needs_reboot: false,
        kind: TweakKind::Reg(REG_DISABLE_GAME_DVR),
    },
    TweakDef {
        id: "hags_enabled",
        title: "Hardware-Accelerated GPU Scheduling (HAGS)",
        category: "performance",
        tier: "standard",
        description: "Let the GPU manage its own scheduling queue (required for DLSS Frame Generation). Reboot required.",
        warning: None,
        requires_admin: true,
        win11_only: false,
        needs_explorer_restart: false,
        needs_reboot: true,
        kind: TweakKind::Reg(REG_HAGS_ENABLED),
    },
    TweakDef {
        id: "disable_fast_startup",
        title: "Disable Windows Fast Startup",
        category: "performance",
        tier: "standard",
        description: "Perform clean kernel shutdowns instead of hybrid hibernation — fixes Wake-on-LAN, dual-boot, and USB quirks.",
        warning: None,
        requires_admin: true,
        win11_only: false,
        needs_explorer_restart: false,
        needs_reboot: false,
        kind: TweakKind::Reg(REG_DISABLE_FAST_STARTUP),
    },
    TweakDef {
        id: "disable_hibernation",
        title: "Disable Hibernation (Reclaim hiberfil.sys)",
        category: "performance",
        tier: "standard",
        description: "Run powercfg /h off to remove hiberfil.sys and reclaim 16–32 GB on SSDs.",
        warning: None,
        requires_admin: true,
        win11_only: false,
        needs_explorer_restart: false,
        needs_reboot: false,
        kind: TweakKind::Hibernation,
    },
    TweakDef {
        id: "disable_usb_suspend",
        title: "Disable USB Selective Suspend (AC)",
        category: "performance",
        tier: "standard",
        description: "Prevent USB DACs, headsets, capture cards, and AIO headers from randomly disconnecting.",
        warning: None,
        requires_admin: true,
        win11_only: false,
        needs_explorer_restart: false,
        needs_reboot: false,
        kind: TweakKind::UsbSuspend,
    },
    // Windows Update & Reboot Sanity
    TweakDef {
        id: "wu_no_auto_reboot",
        title: "No Auto-Restart While Signed In",
        category: "updates",
        tier: "standard",
        description: "Prevent Windows Update from forcibly rebooting while a user session is active.",
        warning: None,
        requires_admin: true,
        win11_only: false,
        needs_explorer_restart: false,
        needs_reboot: false,
        kind: TweakKind::Reg(REG_WU_NO_AUTO_REBOOT),
    },
    TweakDef {
        id: "wu_exclude_drivers",
        title: "Exclude Drivers from Windows Update",
        category: "updates",
        tier: "advanced",
        description: "Stop Windows Update from overwriting AMD/NVIDIA/chipset drivers with older store builds.",
        warning: Some("You will need to update GPU, network, and chipset drivers directly from the vendor or Device Manager."),
        requires_admin: true,
        win11_only: false,
        needs_explorer_restart: false,
        needs_reboot: false,
        kind: TweakKind::Reg(REG_WU_EXCLUDE_DRIVERS),
    },
    TweakDef {
        id: "wu_disable_p2p",
        title: "Disable P2P Delivery Optimization",
        category: "updates",
        tier: "standard",
        description: "Download Windows Updates over direct HTTP only without uploading to peer PCs.",
        warning: None,
        requires_admin: true,
        win11_only: false,
        needs_explorer_restart: false,
        needs_reboot: false,
        kind: TweakKind::Reg(REG_WU_DISABLE_P2P),
    },
    // Background Noise & Cleanup
    TweakDef {
        id: "edge_no_background",
        title: "Disable Edge Pre-Launch & Background Mode",
        category: "background",
        tier: "standard",
        description: "Keep Microsoft Edge from boosting at boot or staying resident in RAM after closing.",
        warning: None,
        requires_admin: true,
        win11_only: false,
        needs_explorer_restart: false,
        needs_reboot: false,
        kind: TweakKind::Reg(REG_EDGE_NO_BG),
    },
    TweakDef {
        id: "disable_bg_store_apps",
        title: "Disable Background Store Apps",
        category: "background",
        tier: "safe",
        description: "Stop idle Microsoft Store apps from waking CPU and network in the background.",
        warning: None,
        requires_admin: false,
        win11_only: false,
        needs_explorer_restart: false,
        needs_reboot: false,
        kind: TweakKind::Reg(REG_DISABLE_BG_APPS),
    },
    TweakDef {
        id: "disable_startup_sound",
        title: "Disable Windows Startup Sound",
        category: "background",
        tier: "standard",
        description: "Mute the Windows boot chime on the sign-in screen.",
        warning: None,
        requires_admin: true,
        win11_only: false,
        needs_explorer_restart: false,
        needs_reboot: false,
        kind: TweakKind::Reg(REG_DISABLE_STARTUP_SOUND),
    },
];

fn builtin_presets() -> Vec<PresetDef> {
    let mk = |pairs: &[(&str, bool)]| -> BTreeMap<String, bool> {
        pairs.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect()
    };
    vec![
        PresetDef {
            id: "fresh_safe".into(),
            name: "Fresh Install Safe".into(),
            icon: "✨".into(),
            description: "High-value reversible UX & privacy defaults with zero security compromises.".into(),
            tweaks: mk(&[
                ("advertising_id", true),
                ("start_suggestions", true),
                ("feedback_never", true),
                ("bing_start_search", true),
                ("tailored_experiences", true),
                ("lockscreen_tips", true),
                ("classic_context_menu", true),
                ("show_file_extensions", true),
                ("explorer_this_pc", true),
                ("hide_taskbar_widgets", true),
                ("taskbar_end_task", true),
                ("clipboard_history", true),
                ("disable_sticky_keys", true),
                ("disable_bg_store_apps", true),
            ]),
        },
        PresetDef {
            id: "gaming_clean".into(),
            name: "Gaming Clean".into(),
            icon: "🎮".into(),
            description: "Raw 1:1 mouse input, no Game DVR overhead, HAGS on, clean USB power & quiet background.".into(),
            tweaks: mk(&[
                ("disable_mouse_accel", true),
                ("disable_sticky_keys", true),
                ("disable_game_dvr", true),
                ("hags_enabled", true),
                ("disable_usb_suspend", true),
                ("disable_fast_startup", true),
                ("wu_no_auto_reboot", true),
                ("edge_no_background", true),
                ("disable_bg_store_apps", true),
                ("start_suggestions", true),
                ("bing_start_search", true),
            ]),
        },
        PresetDef {
            id: "privacy_hardened".into(),
            name: "Privacy & Telemetry".into(),
            icon: "🔒".into(),
            description: "Minimize diagnostic telemetry, ads, suggestions, activity sync, and P2P updates.".into(),
            tweaks: mk(&[
                ("telemetry_min", true),
                ("advertising_id", true),
                ("start_suggestions", true),
                ("activity_history", true),
                ("feedback_never", true),
                ("bing_start_search", true),
                ("tailored_experiences", true),
                ("lockscreen_tips", true),
                ("wu_disable_p2p", true),
                ("edge_no_background", true),
            ]),
        },
    ]
}

fn find_tweak(id: &str) -> Option<&'static TweakDef> {
    TWEAKS.iter().find(|t| t.id == id)
}

fn read_os_info() -> (String, u32, String, bool) {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let Ok(key) = hklm.open_subkey_with_flags(
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
        KEY_READ,
    ) else {
        return ("Windows".into(), 0, String::new(), false);
    };
    let mut caption: String = key.get_value("ProductName").unwrap_or_else(|_| "Windows".into());
    let build_str: String = key.get_value("CurrentBuildNumber").unwrap_or_default();
    let build: u32 = build_str.trim().parse().unwrap_or(0);
    let display_ver: String = key.get_value("DisplayVersion").unwrap_or_default();
    let is_win11 = build >= 22000;
    if is_win11 && caption.contains("Windows 10") {
        caption = caption.replace("Windows 10", "Windows 11");
    }
    (caption, build, display_ver, is_win11)
}

fn read_rdp_enabled() -> bool {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let Ok(key) = hklm.open_subkey_with_flags(
        r"SYSTEM\CurrentControlSet\Control\Terminal Server",
        KEY_READ,
    ) else {
        return false;
    };
    let deny: u32 = key.get_value("fDenyTSConnections").unwrap_or(1);
    deny == 0
}

fn check_hello_pin_configured() -> Option<bool> {
    let windir = std::env::var_os("WINDIR")?;
    let ngc = PathBuf::from(windir)
        .join("ServiceProfiles")
        .join("LocalService")
        .join("AppData")
        .join("Local")
        .join("Microsoft")
        .join("Ngc");
    match fs::read_dir(ngc) {
        Ok(mut rd) => Some(rd.next().is_some()),
        Err(_) => None,
    }
}

fn run_hidden(program: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(program)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Failed to run {program}: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    if !out.status.success() {
        let msg = if !stderr.trim().is_empty() {
            stderr.trim().to_owned()
        } else {
            stdout.trim().to_owned()
        };
        return Err(if msg.is_empty() {
            format!("{program} exited with status {}", out.status)
        } else {
            msg
        });
    }
    Ok(stdout)
}

pub fn parse_net_accounts(output: &str) -> LockoutPolicy {
    let mut threshold = 0u32;
    let mut duration_min = 0u32;
    let mut window_min = 0u32;
    let mut max_pw_age_unlimited = false;
    let mut max_pw_age_days = None;
    let mut matched = false;

    for raw in output.lines() {
        let line = raw.trim();
        let Some((lhs, rhs)) = line.split_once(':') else {
            continue;
        };
        let key = lhs.trim().to_ascii_lowercase();
        let val = rhs.trim();
        let val_low = val.to_ascii_lowercase();

        if key.contains("lockout threshold") {
            matched = true;
            threshold = if val_low == "never" {
                0
            } else {
                val.split_whitespace()
                    .next()
                    .and_then(|s| s.parse::<u32>().ok())
                    .unwrap_or(0)
            };
        } else if key.contains("lockout duration") {
            matched = true;
            duration_min = val
                .split_whitespace()
                .next()
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(0);
        } else if key.contains("lockout observation window") {
            matched = true;
            window_min = val
                .split_whitespace()
                .next()
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(0);
        } else if key.contains("maximum password age") {
            matched = true;
            if val_low.contains("unlimited") || val_low == "never" {
                max_pw_age_unlimited = true;
                max_pw_age_days = None;
            } else {
                max_pw_age_unlimited = false;
                max_pw_age_days = val
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.parse::<u32>().ok());
            }
        }
    }

    LockoutPolicy {
        threshold,
        duration_min,
        window_min,
        max_pw_age_unlimited,
        max_pw_age_days,
        raw_ok: matched,
    }
}

fn read_lockout_policy() -> LockoutPolicy {
    match run_hidden("net.exe", &["accounts"]) {
        Ok(text) => parse_net_accounts(&text),
        Err(_) => LockoutPolicy {
            threshold: 0,
            duration_min: 0,
            window_min: 0,
            max_pw_age_unlimited: false,
            max_pw_age_days: None,
            raw_ok: false,
        },
    }
}

fn read_reg_dword(hive: Hive, subkey: &str, name: &str) -> Option<u32> {
    hive.root()
        .open_subkey_with_flags(subkey, KEY_READ)
        .ok()
        .and_then(|k| k.get_value::<u32, _>(name).ok())
}

fn read_reg_sz(hive: Hive, subkey: &str, name: &str) -> Option<String> {
    hive.root()
        .open_subkey_with_flags(subkey, KEY_READ)
        .ok()
        .and_then(|k| k.get_value::<String, _>(name).ok())
}

fn backup_reg_entries(entries: &[RegEntry]) -> Vec<RegValueBackup> {
    entries
        .iter()
        .map(|e| match e.on {
            RegSpecVal::Dword(_) => {
                let existing = read_reg_dword(e.hive, e.subkey, e.name);
                RegValueBackup {
                    hive: e.hive.as_str().to_owned(),
                    subkey: e.subkey.to_owned(),
                    name: e.name.to_owned(),
                    existed: existing.is_some(),
                    value_kind: "dword".to_owned(),
                    dword: existing,
                    string: None,
                }
            }
            RegSpecVal::Sz(_) => {
                let existing = read_reg_sz(e.hive, e.subkey, e.name);
                RegValueBackup {
                    hive: e.hive.as_str().to_owned(),
                    subkey: e.subkey.to_owned(),
                    name: e.name.to_owned(),
                    existed: existing.is_some(),
                    value_kind: "sz".to_owned(),
                    dword: None,
                    string: existing,
                }
            }
        })
        .collect()
}

fn write_reg_entry(entry: &RegEntry, target_on: bool) -> Result<(), String> {
    let val = if target_on { entry.on } else { entry.off };
    let (key, _) = entry
        .hive
        .root()
        .create_subkey(entry.subkey)
        .map_err(|e| format!("Registry key '{}' ({}): {e}", entry.subkey, entry.hive.as_str()))?;
    match val {
        RegSpecVal::Dword(d) => key
            .set_value(entry.name, &d)
            .map_err(|e| format!("Could not write {}: {e}", entry.name)),
        RegSpecVal::Sz(s) => key
            .set_value(entry.name, &s)
            .map_err(|e| format!("Could not write {}: {e}", entry.name)),
    }
}

fn restore_reg_backups(values: &[RegValueBackup]) -> Result<(), String> {
    for vb in values {
        let root = if vb.hive.eq_ignore_ascii_case("HKLM") {
            RegKey::predef(HKEY_LOCAL_MACHINE)
        } else {
            RegKey::predef(HKEY_CURRENT_USER)
        };
        if !vb.existed {
            if let Ok(key) = root.open_subkey_with_flags(&vb.subkey, KEY_WRITE) {
                let _ = key.delete_value(&vb.name);
            }
            continue;
        }
        let (key, _) = root
            .create_subkey(&vb.subkey)
            .map_err(|e| format!("Could not open '{}' for restore: {e}", vb.subkey))?;
        if vb.value_kind == "sz" {
            let s = vb.string.as_deref().unwrap_or("");
            key.set_value(&vb.name, &s)
                .map_err(|e| format!("Could not restore {}: {e}", vb.name))?;
        } else {
            let d = vb.dword.unwrap_or(0);
            key.set_value(&vb.name, &d)
                .map_err(|e| format!("Could not restore {}: {e}", vb.name))?;
        }
    }
    Ok(())
}

fn read_diagtrack_disabled() -> (bool, String) {
    match read_reg_dword(
        Hive::Hklm,
        r"SYSTEM\CurrentControlSet\Services\DiagTrack",
        "Start",
    ) {
        Some(4) => (true, "Disabled (Start=4)".into()),
        Some(2) => (false, "Automatic (Start=2)".into()),
        Some(3) => (false, "Manual (Start=3)".into()),
        Some(other) => (false, format!("Start={other}")),
        None => (false, "Service not present".into()),
    }
}

fn read_hibernation_enabled() -> Option<bool> {
    read_reg_dword(
        Hive::Hklm,
        r"SYSTEM\CurrentControlSet\Control\Power",
        "HibernateEnabled",
    )
    .map(|v| v != 0)
}

fn read_usb_suspend_ac() -> Option<u32> {
    let out = run_hidden(
        "powercfg.exe",
        &["/q", "SCHEME_CURRENT", USB_SUBGROUP_GUID, USB_SUSPEND_GUID],
    )
    .ok()?;
    for line in out.lines() {
        let low = line.trim().to_ascii_lowercase();
        if low.starts_with("current ac power setting index:") {
            let hex = low.rsplit(':').next()?.trim();
            let clean = hex.strip_prefix("0x").unwrap_or(hex);
            return u32::from_str_radix(clean, 16).ok();
        }
    }
    None
}

fn set_usb_suspend_ac(val: u32) -> Result<(), String> {
    let v = val.to_string();
    run_hidden(
        "powercfg.exe",
        &[
            "/setacvalueindex",
            "SCHEME_CURRENT",
            USB_SUBGROUP_GUID,
            USB_SUSPEND_GUID,
            &v,
        ],
    )?;
    run_hidden("powercfg.exe", &["/setactive", "SCHEME_CURRENT"])?;
    Ok(())
}

fn evaluate_tweak_live(def: &TweakDef, lockout: &LockoutPolicy) -> (bool, String) {
    match def.kind {
        TweakKind::Reg(entries) => {
            let mut matched = 0usize;
            let mut parts = Vec::new();
            for e in entries {
                match e.on {
                    RegSpecVal::Dword(target) => {
                        let cur = read_reg_dword(e.hive, e.subkey, e.name);
                        if cur == Some(target) {
                            matched += 1;
                        }
                        parts.push(match cur {
                            Some(v) => format!("{}={v}", e.name),
                            None => format!("{}=unset", e.name),
                        });
                    }
                    RegSpecVal::Sz(target) => {
                        let cur = read_reg_sz(e.hive, e.subkey, e.name);
                        if cur.as_deref() == Some(target) {
                            matched += 1;
                        }
                        parts.push(match cur {
                            Some(v) => format!("{}={v}", e.name),
                            None => format!("{}=unset", e.name),
                        });
                    }
                }
            }
            let enabled = matched == entries.len();
            let detail = if parts.len() <= 2 {
                parts.join(", ")
            } else {
                format!("{matched}/{} policy values set", entries.len())
            };
            (enabled, detail)
        }
        TweakKind::ClassicContextMenu => {
            let hkcu = RegKey::predef(HKEY_CURRENT_USER);
            let exists = hkcu
                .open_subkey_with_flags(CLASSIC_MENU_INPROC, KEY_READ)
                .is_ok();
            (
                exists,
                if exists {
                    "Classic menu override active".into()
                } else {
                    "Windows 11 default menu".into()
                },
            )
        }
        TweakKind::DiagTrackService => read_diagtrack_disabled(),
        TweakKind::LockoutThreshold => {
            let disabled = lockout.raw_ok && lockout.threshold == 0;
            let detail = if !lockout.raw_ok {
                "Policy unavailable".into()
            } else if lockout.threshold == 0 {
                "Never locks out (0)".into()
            } else {
                format!("Locks after {} failures", lockout.threshold)
            };
            (disabled, detail)
        }
        TweakKind::MaxPwAge => {
            let unlimited = lockout.raw_ok && lockout.max_pw_age_unlimited;
            let detail = if !lockout.raw_ok {
                "Policy unavailable".into()
            } else if unlimited {
                "Unlimited (never expires)".into()
            } else {
                format!("Expires every {} days", lockout.max_pw_age_days.unwrap_or(42))
            };
            (unlimited, detail)
        }
        TweakKind::Hibernation => match read_hibernation_enabled() {
            Some(false) => (true, "Hibernation OFF".into()),
            Some(true) => (false, "Hibernation ON".into()),
            None => (false, "Unknown".into()),
        },
        TweakKind::UsbSuspend => match read_usb_suspend_ac() {
            Some(0) => (true, "AC: Disabled (0)".into()),
            Some(v) => (false, format!("AC: Enabled ({v})")),
            None => (false, "Unavailable".into()),
        },
    }
}

fn capture_backup(def: &TweakDef, lockout: &LockoutPolicy) -> TweakBackup {
    match def.kind {
        TweakKind::Reg(entries) => TweakBackup::RegValues {
            values: backup_reg_entries(entries),
        },
        TweakKind::ClassicContextMenu => {
            let hkcu = RegKey::predef(HKEY_CURRENT_USER);
            if let Ok(key) = hkcu.open_subkey_with_flags(CLASSIC_MENU_INPROC, KEY_READ) {
                let default_val = key.get_value::<String, _>("").ok();
                TweakBackup::ClsidKey {
                    existed: true,
                    default_val,
                }
            } else {
                TweakBackup::ClsidKey {
                    existed: false,
                    default_val: None,
                }
            }
        }
        TweakKind::DiagTrackService => {
            let start_type = read_reg_dword(
                Hive::Hklm,
                r"SYSTEM\CurrentControlSet\Services\DiagTrack",
                "Start",
            )
            .unwrap_or(SERVICE_AUTO_START);
            let was_running = system_controls::Service::manager()
                .and_then(|mgr| mgr.open("DiagTrack", SERVICE_QUERY_STATUS))
                .and_then(|svc| svc.status())
                .map(|s| s == 4) // SERVICE_RUNNING
                .unwrap_or(start_type == SERVICE_AUTO_START);
            TweakBackup::ServiceStart {
                name: "DiagTrack".into(),
                start_type,
                was_running,
            }
        }
        TweakKind::LockoutThreshold => TweakBackup::LockoutThreshold {
            threshold: lockout.threshold,
        },
        TweakKind::MaxPwAge => TweakBackup::MaxPwAge {
            unlimited: lockout.max_pw_age_unlimited,
            days: lockout.max_pw_age_days,
        },
        TweakKind::Hibernation => TweakBackup::Hibernation {
            enabled: read_hibernation_enabled().unwrap_or(true),
        },
        TweakKind::UsbSuspend => TweakBackup::UsbSuspend {
            ac_value: read_usb_suspend_ac().unwrap_or(1),
        },
    }
}

fn apply_tweak(def: &TweakDef, enable: bool) -> Result<(), String> {
    if def.requires_admin {
        system_controls::require_admin()?;
    }
    match def.kind {
        TweakKind::Reg(entries) => {
            for e in entries {
                write_reg_entry(e, enable)?;
            }
            Ok(())
        }
        TweakKind::ClassicContextMenu => {
            let hkcu = RegKey::predef(HKEY_CURRENT_USER);
            if enable {
                let (key, _) = hkcu
                    .create_subkey(CLASSIC_MENU_INPROC)
                    .map_err(|e| format!("Could not create classic menu override: {e}"))?;
                key.set_value("", &"")
                    .map_err(|e| format!("Could not set classic menu value: {e}"))?;
            } else {
                let _ = hkcu.delete_subkey_all(CLASSIC_MENU_CLSID);
            }
            Ok(())
        }
        TweakKind::DiagTrackService => {
            let mgr = system_controls::Service::manager()?;
            let svc = mgr.open("DiagTrack", SERVICE_CHANGE_CONFIG | SERVICE_START | SERVICE_STOP)?;
            if enable {
                svc.set_startup(SERVICE_DISABLED)?;
                let _ = svc.stop();
            } else {
                svc.set_startup(SERVICE_AUTO_START)?;
                let _ = svc.start();
            }
            Ok(())
        }
        TweakKind::LockoutThreshold => {
            let arg = if enable {
                "/lockoutthreshold:0"
            } else {
                "/lockoutthreshold:10"
            };
            run_hidden("net.exe", &["accounts", arg]).map(|_| ())
        }
        TweakKind::MaxPwAge => {
            let arg = if enable {
                "/maxpwage:unlimited"
            } else {
                "/maxpwage:42"
            };
            run_hidden("net.exe", &["accounts", arg]).map(|_| ())
        }
        TweakKind::Hibernation => {
            let flag = if enable { "off" } else { "on" };
            run_hidden("powercfg.exe", &["/h", flag]).map(|_| ())
        }
        TweakKind::UsbSuspend => set_usb_suspend_ac(if enable { 0 } else { 1 }),
    }
}

fn restore_backup(def: &TweakDef, backup: &TweakBackup) -> Result<(), String> {
    if def.requires_admin {
        system_controls::require_admin()?;
    }
    match backup {
        TweakBackup::RegValues { values } => restore_reg_backups(values),
        TweakBackup::ClsidKey {
            existed,
            default_val,
        } => {
            let hkcu = RegKey::predef(HKEY_CURRENT_USER);
            if *existed {
                let (key, _) = hkcu
                    .create_subkey(CLASSIC_MENU_INPROC)
                    .map_err(|e| format!("Could not restore classic menu key: {e}"))?;
                let val = default_val.as_deref().unwrap_or("");
                key.set_value("", &val)
                    .map_err(|e| format!("Could not restore classic menu value: {e}"))?;
            } else {
                let _ = hkcu.delete_subkey_all(CLASSIC_MENU_CLSID);
            }
            Ok(())
        }
        TweakBackup::ServiceStart {
            name,
            start_type,
            was_running,
        } => {
            let mgr = system_controls::Service::manager()?;
            let svc = mgr.open(name, SERVICE_CHANGE_CONFIG | SERVICE_START | SERVICE_STOP)?;
            svc.set_startup(*start_type)?;
            if *was_running {
                let _ = svc.start();
            } else {
                let _ = svc.stop();
            }
            Ok(())
        }
        TweakBackup::LockoutThreshold { threshold } => {
            let arg = format!("/lockoutthreshold:{threshold}");
            run_hidden("net.exe", &["accounts", &arg]).map(|_| ())
        }
        TweakBackup::MaxPwAge { unlimited, days } => {
            let arg = if *unlimited {
                "/maxpwage:unlimited".to_owned()
            } else {
                format!("/maxpwage:{}", days.unwrap_or(42))
            };
            run_hidden("net.exe", &["accounts", &arg]).map(|_| ())
        }
        TweakBackup::Hibernation { enabled } => {
            run_hidden("powercfg.exe", &["/h", if *enabled { "on" } else { "off" }]).map(|_| ())
        }
        TweakBackup::UsbSuspend { ac_value } => set_usb_suspend_ac(*ac_value),
    }
}

pub struct WindowsSystemManager {
    backup_path: Option<PathBuf>,
    store: Mutex<BackupStore>,
}

impl WindowsSystemManager {
    pub fn open(data_dir: Option<&std::path::Path>) -> Self {
        let backup_path = data_dir.map(|d| d.join("windows_system_backups.json"));
        let store = backup_path
            .as_ref()
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str::<BackupStore>(&s).ok())
            .unwrap_or_default();
        Self {
            backup_path,
            store: Mutex::new(store),
        }
    }

    fn save_store(&self, store: &BackupStore) -> Result<(), String> {
        let Some(path) = &self.backup_path else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let json = serde_json::to_string_pretty(store)
            .map_err(|e| format!("Failed to serialize backup store: {e}"))?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, &json).map_err(|e| format!("Failed to write backup store: {e}"))?;
        if fs::rename(&tmp, path).is_err() {
            fs::write(path, json).map_err(|e| format!("Failed to persist backup store: {e}"))?;
            let _ = fs::remove_file(&tmp);
        }
        Ok(())
    }

    pub fn snapshot(&self) -> WindowsSystemSnapshot {
        let (os_caption, os_build, os_display_version, is_win11) = read_os_info();
        let is_admin = native::elevated();
        let rdp_enabled = read_rdp_enabled();
        let hello_pin_configured = check_hello_pin_configured();
        let lockout_policy = read_lockout_policy();

        let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        let backup_count = store.backups.len();
        let last_batch_count = store.last_batch.len();

        let tweaks = TWEAKS
            .iter()
            .map(|def| {
                let (enabled, live_detail) = evaluate_tweak_live(def, &lockout_policy);
                let applicable = !def.win11_only || is_win11;
                TweakItem {
                    id: def.id.to_owned(),
                    title: def.title.to_owned(),
                    category: def.category.to_owned(),
                    tier: def.tier.to_owned(),
                    description: def.description.to_owned(),
                    warning: def.warning.map(str::to_owned),
                    requires_admin: def.requires_admin,
                    win11_only: def.win11_only,
                    needs_explorer_restart: def.needs_explorer_restart,
                    needs_reboot: def.needs_reboot,
                    applicable,
                    enabled,
                    has_backup: store.backups.contains_key(def.id),
                    live_detail,
                }
            })
            .collect();

        WindowsSystemSnapshot {
            os_caption,
            os_build,
            os_display_version,
            is_win11,
            is_admin,
            rdp_enabled,
            hello_pin_configured,
            lockout_policy,
            tweaks,
            presets: builtin_presets(),
            backup_count,
            last_batch_count,
            needs_explorer_restart: false,
            needs_reboot: false,
        }
    }

    pub fn execute(&self, action: WindowsSystemAction) -> Result<WindowsSystemResponse, String> {
        let mut warnings = Vec::new();
        let mut need_explorer = false;
        let mut need_reboot = false;

        let message = match action {
            WindowsSystemAction::ApplyBatch { changes } => {
                if changes.is_empty() {
                    return Ok(WindowsSystemResponse {
                        snapshot: self.snapshot(),
                        message: "No changes to apply.".into(),
                        warnings,
                    });
                }
                let lockout = read_lockout_policy();
                let mut applied_ids = Vec::new();
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                for (id, enable) in changes {
                    let Some(def) = find_tweak(&id) else {
                        warnings.push(format!("Skipped unknown tweak '{id}'."));
                        continue;
                    };
                    if def.requires_admin && !native::elevated() {
                        warnings.push(format!("Skipped '{}' (requires Administrator).", def.title));
                        continue;
                    }
                    let backup = capture_backup(def, &lockout);
                    match apply_tweak(def, enable) {
                        Ok(()) => {
                            store.capture_once(def.id, backup);
                            applied_ids.push(def.id.to_owned());
                            if def.needs_explorer_restart {
                                need_explorer = true;
                            }
                            if def.needs_reboot {
                                need_reboot = true;
                            }
                        }
                        Err(err) => warnings.push(format!("{}: {err}", def.title)),
                    }
                }
                if !applied_ids.is_empty() {
                    store.last_batch = applied_ids.clone();
                    self.save_store(&store)?;
                }
                format!(
                    "Applied {} setting(s){}.",
                    applied_ids.len(),
                    if warnings.is_empty() {
                        ""
                    } else {
                        " (some skipped/failed)"
                    }
                )
            }
            WindowsSystemAction::SetLockoutPolicy {
                threshold,
                duration_min,
                window_min,
            } => {
                system_controls::require_admin()?;
                if threshold > 999 {
                    return Err("Lockout threshold must be between 0 and 999.".into());
                }
                let lockout = read_lockout_policy();
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                store.capture_once(
                    "disable_account_lockout",
                    TweakBackup::LockoutThreshold {
                        threshold: lockout.threshold,
                    },
                );
                let thresh_arg = format!("/lockoutthreshold:{threshold}");
                run_hidden("net.exe", &["accounts", &thresh_arg])?;
                if threshold > 0 {
                    if let Some(d) = duration_min
                        && d > 0
                    {
                        let arg = format!("/lockoutduration:{}", d.min(99_999));
                        let _ = run_hidden("net.exe", &["accounts", &arg]);
                    }
                    if let Some(w) = window_min
                        && w > 0
                    {
                        let arg = format!("/lockoutwindow:{}", w.min(99_999));
                        let _ = run_hidden("net.exe", &["accounts", &arg]);
                    }
                }
                store.last_batch = vec!["disable_account_lockout".into()];
                self.save_store(&store)?;
                if threshold == 0 {
                    "Account lockout disabled (threshold = Never).".into()
                } else {
                    format!("Account lockout threshold set to {threshold} failed attempts.")
                }
            }
            WindowsSystemAction::RevertOne { id } => {
                let Some(def) = find_tweak(&id) else {
                    return Err(format!("Unknown tweak '{id}'."));
                };
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let Some(backup) = store.backups.get(&id).cloned() else {
                    return Err(format!("No backup stored for '{}'.", def.title));
                };
                restore_backup(def, &backup)?;
                store.backups.remove(&id);
                store.last_batch.retain(|x| x != &id);
                self.save_store(&store)?;
                need_explorer = def.needs_explorer_restart;
                need_reboot = def.needs_reboot;
                format!("Restored '{}' to its pre-CoreWatch state.", def.title)
            }
            WindowsSystemAction::UndoLastBatch => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                if store.last_batch.is_empty() {
                    return Err("No recent batch available to undo.".into());
                }
                let batch = std::mem::take(&mut store.last_batch);
                let mut reverted = 0usize;
                for id in batch {
                    let (Some(def), Some(backup)) = (find_tweak(&id), store.backups.get(&id).cloned())
                    else {
                        continue;
                    };
                    match restore_backup(def, &backup) {
                        Ok(()) => {
                            store.backups.remove(&id);
                            reverted += 1;
                            if def.needs_explorer_restart {
                                need_explorer = true;
                            }
                            if def.needs_reboot {
                                need_reboot = true;
                            }
                        }
                        Err(err) => {
                            warnings.push(format!("{}: {err}", def.title));
                            store.last_batch.push(id);
                        }
                    }
                }
                self.save_store(&store)?;
                format!("Reverted {reverted} setting(s) from the last batch.")
            }
            WindowsSystemAction::RestoreAllBackups => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                if store.backups.is_empty() {
                    return Err("No saved backups to restore.".into());
                }
                let ids: Vec<String> = store.backups.keys().cloned().collect();
                let mut reverted = 0usize;
                for id in ids {
                    let (Some(def), Some(backup)) = (find_tweak(&id), store.backups.get(&id).cloned())
                    else {
                        continue;
                    };
                    match restore_backup(def, &backup) {
                        Ok(()) => {
                            store.backups.remove(&id);
                            store.last_batch.retain(|x| x != &id);
                            reverted += 1;
                            if def.needs_explorer_restart {
                                need_explorer = true;
                            }
                            if def.needs_reboot {
                                need_reboot = true;
                            }
                        }
                        Err(err) => warnings.push(format!("{}: {err}", def.title)),
                    }
                }
                self.save_store(&store)?;
                format!("Restored {reverted} backed-up setting(s).")
            }
            WindowsSystemAction::RestartExplorer => {
                let _ = run_hidden("taskkill.exe", &["/f", "/im", "explorer.exe"]);
                thread::sleep(Duration::from_millis(450));
                Command::new("explorer.exe")
                    .spawn()
                    .map_err(|e| format!("Could not restart explorer.exe: {e}"))?;
                "Windows Explorer restarted.".into()
            }
        };

        let mut snapshot = self.snapshot();
        snapshot.needs_explorer_restart = need_explorer;
        snapshot.needs_reboot = need_reboot;
        Ok(WindowsSystemResponse {
            snapshot,
            message,
            warnings,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn parses_net_accounts_lockout_and_pw_age() {
        let sample = "\
Force user logoff how long after time expires?:       Never
Minimum password age (days):                          0
Maximum password age (days):                          Unlimited
Minimum password length:                              0
Length of password history maintained:                None
Lockout threshold:                                    10
Lockout duration (minutes):                           15
Lockout observation window (minutes):                 15
Computer role:                                        WORKSTATION
";
        let policy = parse_net_accounts(sample);
        assert!(policy.raw_ok);
        assert_eq!(policy.threshold, 10);
        assert_eq!(policy.duration_min, 15);
        assert_eq!(policy.window_min, 15);
        assert!(policy.max_pw_age_unlimited);
        assert_eq!(policy.max_pw_age_days, None);

        let never_sample = "\
Maximum password age (days):                          42
Lockout threshold:                                    Never
Lockout duration (minutes):                           10
Lockout observation window (minutes):                 10
";
        let never_policy = parse_net_accounts(never_sample);
        assert!(never_policy.raw_ok);
        assert_eq!(never_policy.threshold, 0);
        assert!(!never_policy.max_pw_age_unlimited);
        assert_eq!(never_policy.max_pw_age_days, Some(42));
    }

    #[test]
    fn catalog_ids_are_unique_and_presets_reference_valid_tweaks() {
        let mut seen = HashSet::new();
        for t in TWEAKS {
            assert!(seen.insert(t.id), "duplicate tweak id: {}", t.id);
        }
        for preset in builtin_presets() {
            for id in preset.tweaks.keys() {
                assert!(
                    seen.contains(id.as_str()),
                    "preset '{}' references unknown tweak '{id}'",
                    preset.id
                );
            }
        }
    }

    #[test]
    fn backup_store_preserves_original_snapshot_on_repeat_apply() {
        let mut store = BackupStore::default();
        store.capture_once(
            "disable_account_lockout",
            TweakBackup::LockoutThreshold { threshold: 10 },
        );
        store.capture_once(
            "disable_account_lockout",
            TweakBackup::LockoutThreshold { threshold: 0 },
        );
        match store.backups.get("disable_account_lockout") {
            Some(TweakBackup::LockoutThreshold { threshold }) => assert_eq!(*threshold, 10),
            other => panic!("unexpected backup: {other:?}"),
        }
    }
}
