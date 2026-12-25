use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tauri::http::{Method, Request, Response, StatusCode, header};

const SETTINGS_FILE: &str = "dashboard-preferences.json";
const WALLPAPER_FILE: &str = "dashboard-wallpaper";
pub const WALLPAPER_SCHEME: &str = "corewatch-wallpaper";
pub const MAX_IMAGE_BYTES: usize = 12 * 1024 * 1024;
const MAX_SETTINGS_BYTES: usize = 1024 * 1024;
pub const DIAGX_SOLVED_RETENTION_MS: u64 = 72 * 60 * 60 * 1000;

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn prune_diagx_dismissed(keys: &mut Vec<crate::event_log::Key>, now_ms: u64) -> bool {
    let before = keys.len();
    let cutoff = now_ms.saturating_sub(DIAGX_SOLVED_RETENTION_MS);
    let mut seen = HashSet::new();
    keys.retain(|key| {
        if !crate::diagnostics::valid_key(key) {
            return false;
        }
        let stamp = key.solved_at_ms.unwrap_or(key.time_ms);
        if now_ms >= DIAGX_SOLVED_RETENTION_MS && stamp < cutoff {
            return false;
        }
        seen.insert(key.clone())
    });
    if keys.len() > 1024 {
        keys.drain(..keys.len() - 1024);
    }
    keys.len() != before
}
pub const CARDS: &[&str] = &[
    "hardware", "identity", "storage", "infra", "network", "security", "console",
];
const METRICS: &[&str] = &[
    "hw-cpu",
    "hw-gpu",
    "hw-vram",
    "hw-ram",
    "hw-pagefile",
    "hw-topproc",
    "id-host",
    "id-os",
    "id-runtime",
    "id-java",
    "id-telemetry",
    "id-stability",
    "infra-board",
    "infra-power",
    "infra-audio",
    "infra-display",
    "net-dnsarp",
    "net-drivers",
    "net-speedtest",
    "net-bandwidth",
    "sec-defender",
    "sec-platform",
];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PollingProfile {
    Fast,
    #[default]
    Balanced,
    Eco,
}

impl PollingProfile {
    pub fn fast_interval(self) -> Duration {
        Duration::from_millis(match self {
            Self::Fast => 250,
            Self::Balanced => 500,
            Self::Eco => 1000,
        })
    }

    pub fn details_interval(self) -> Duration {
        Duration::from_millis(match self {
            Self::Fast => 1500,
            Self::Balanced => 2000,
            Self::Eco => 4000,
        })
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TemperatureUnit {
    #[default]
    C,
    F,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Telemetry {
    pub polling_profile: PollingProfile,
    pub temperature_unit: TemperatureUnit,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Layout {
    order: Vec<String>,
    #[serde(alias = "wideCards")]
    wide: Vec<String>,
    #[serde(default, alias = "quarterCards")]
    quarter: Vec<String>,
    #[serde(alias = "hiddenCards")]
    hidden: Vec<String>,
    #[serde(alias = "collapsedCards")]
    collapsed: Vec<String>,
    hidden_metrics: Vec<String>,
    #[serde(alias = "dockedCards")]
    docked: Vec<String>,
    #[serde(default)]
    heights: BTreeMap<String, u32>,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            order: CARDS.iter().map(|&id| id.to_owned()).collect(),
            wide: vec!["network".into(), "security".into(), "console".into()],
            quarter: Vec::new(),
            hidden: Vec::new(),
            collapsed: Vec::new(),
            hidden_metrics: Vec::new(),
            docked: Vec::new(),
            heights: BTreeMap::new(),
        }
    }
}

impl Layout {
    fn normalize(&mut self) {
        retain_unique(&mut self.order, CARDS);
        for &id in CARDS {
            if !self.order.iter().any(|existing| existing == id) {
                if id == "security" {
                    if let Some(pos) = self.order.iter().position(|existing| existing == "network")
                    {
                        self.order.insert(pos + 1, id.into());
                    } else if let Some(pos) =
                        self.order.iter().position(|existing| existing == "console")
                    {
                        self.order.insert(pos, id.into());
                    } else {
                        self.order.push(id.into());
                    }
                    if !self.wide.iter().any(|existing| existing == id) {
                        self.wide.push(id.into());
                    }
                } else {
                    self.order.push(id.into());
                }
            }
        }
        retain_unique(&mut self.wide, CARDS);
        retain_unique(&mut self.quarter, CARDS);
        self.quarter.retain(|id| !self.wide.contains(id));
        retain_unique(&mut self.hidden, CARDS);
        retain_unique(&mut self.collapsed, CARDS);
        retain_unique(&mut self.hidden_metrics, METRICS);
        retain_unique(&mut self.docked, CARDS);
        self.docked.retain(|id| !self.hidden.contains(id));
        self.heights.retain(|id, _| CARDS.contains(&id.as_str()));
        for h in self.heights.values_mut() {
            *h = (*h).clamp(110, 1400);
        }
    }
}

fn retain_unique(values: &mut Vec<String>, valid: &[&str]) {
    let mut seen = HashSet::new();
    values.retain(|value| valid.contains(&value.as_str()) && seen.insert(value.clone()));
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum ImageFit {
    #[default]
    Cover,
    Contain,
    Stretch,
    Center,
    Tile,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Fade {
    None,
    Uniform,
    #[default]
    Vignette,
    Top,
    Bottom,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Theme {
    preset_id: String,
    bg_app: String,
    bg_surface: String,
    bg_inset: String,
    bg_control: String,
    border: String,
    border_strong: String,
    accent: String,
    pub accent_light: String,
    accent_soft: String,
    text_primary: String,
    text_secondary: String,
    text_muted: String,
    surface_opacity: u8,
    card_blur: u8,
    bg_fit: ImageFit,
    bg_opacity: u8,
    bg_blur: u8,
    bg_fade_mode: Fade,
    bg_fade_strength: u8,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            preset_id: "classic".into(),
            bg_app: "#1a202c".into(),
            bg_surface: "#212936".into(),
            bg_inset: "#141923".into(),
            bg_control: "#2d3748".into(),
            border: "#323c4b".into(),
            border_strong: "#4a5568".into(),
            accent: "#3182ce".into(),
            accent_light: "#4299e1".into(),
            accent_soft: "#63b3ed".into(),
            text_primary: "#f7fafc".into(),
            text_secondary: "#cbd5e0".into(),
            text_muted: "#a0aec0".into(),
            surface_opacity: 100,
            card_blur: 0,
            bg_fit: ImageFit::Cover,
            bg_opacity: 45,
            bg_blur: 0,
            bg_fade_mode: Fade::Vignette,
            bg_fade_strength: 35,
        }
    }
}

impl Theme {
    pub(crate) fn normalize(&mut self) {
        let defaults = Self::default();
        for (value, fallback) in [
            (&mut self.bg_app, defaults.bg_app),
            (&mut self.bg_surface, defaults.bg_surface),
            (&mut self.bg_inset, defaults.bg_inset),
            (&mut self.bg_control, defaults.bg_control),
            (&mut self.border, defaults.border),
            (&mut self.border_strong, defaults.border_strong),
            (&mut self.accent, defaults.accent),
            (&mut self.accent_light, defaults.accent_light),
            (&mut self.accent_soft, defaults.accent_soft),
            (&mut self.text_primary, defaults.text_primary),
            (&mut self.text_secondary, defaults.text_secondary),
            (&mut self.text_muted, defaults.text_muted),
        ] {
            *value = normalize_hex(value).unwrap_or(fallback);
        }
        if ![
            "classic",
            "midnight",
            "cyberpunk",
            "emerald",
            "amber",
            "nord",
            "crimson",
            "synthwave",
            "aurora",
            "daylight",
            "blossom",
            "gildedplum",
            "custom",
        ]
        .contains(&self.preset_id.as_str())
        {
            self.preset_id = "custom".into();
        }
        self.surface_opacity = self.surface_opacity.clamp(35, 100);
        self.card_blur = self.card_blur.min(16);
        self.bg_opacity = self.bg_opacity.min(100);
        self.bg_blur = self.bg_blur.min(24);
        self.bg_fade_strength = self.bg_fade_strength.min(95);
    }
}

fn normalize_hex(value: &str) -> Option<String> {
    let value = value.trim().strip_prefix('#')?;
    if !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    match value.len() {
        3 => Some(format!(
            "#{}",
            value
                .chars()
                .flat_map(|ch| [ch.to_ascii_lowercase(); 2])
                .collect::<String>()
        )),
        6 => Some(format!("#{}", value.to_ascii_lowercase())),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FontSize {
    Small,
    #[default]
    Normal,
    Large,
    Xlarge,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WindowLockMode {
    #[default]
    None,
    Position,
    All,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WindowBounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
}

pub const INSTALLED_MODULES: &[&str] = &[
    "netmanager",
    "tasksports",
    "diskmap",
    "diagx",
    "github",
    "jira",
    "wsl",
    "docker",
    "sshcerts",
    "homelab",
    "alerts",
    "updates",
    "snapshots",
    "backupsync",
    "battery",
    "phonelink",
    "security",
    "profiles",
    "startup",
    "sharing",
    "apps",
    "appstore",
    "devices",
    "organizer",
    "writewatch",
    "creatorstudio",
    "gamepad",
    "gamingdevices",
    "rgbstudio",
    "gameblackbox",
    "gameprofiles",
    "steamprofile",
    "thermal",
    "boardmap",
    "plugins",
];

pub const HUD_METRICS: &[&str] = &[
    "fps", "cpu", "gpu", "vram", "ram", "net", "uptime", "clock", "top_proc",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct HudConfig {
    pub metrics: Vec<String>,
    pub layout: String,
    pub opacity: u8,
    pub scale: String,
    pub position: String,
    pub custom_x: Option<i32>,
    pub custom_y: Option<i32>,
    pub show_header: bool,
    pub sync_theme_accent: bool,
    pub accent_hex: String,
    pub refresh_ms: u32,
}

impl Default for HudConfig {
    fn default() -> Self {
        Self {
            metrics: vec![
                "fps".into(),
                "cpu".into(),
                "gpu".into(),
                "ram".into(),
                "net".into(),
            ],
            layout: "horizontal".into(),
            opacity: 92,
            scale: "normal".into(),
            position: "top-left".into(),
            custom_x: None,
            custom_y: None,
            show_header: true,
            sync_theme_accent: true,
            accent_hex: "#388bc6".into(),
            refresh_ms: 500,
        }
    }
}

impl HudConfig {
    pub fn normalize(&mut self) {
        retain_unique(&mut self.metrics, HUD_METRICS);
        if self.metrics.is_empty() {
            self.metrics.push("cpu".into());
        }
        if !matches!(self.layout.as_str(), "horizontal" | "vertical" | "compact") {
            self.layout = "horizontal".into();
        }
        self.opacity = self.opacity.clamp(45, 100);
        if !matches!(self.scale.as_str(), "small" | "normal" | "large") {
            self.scale = "normal".into();
        }
        if !matches!(
            self.position.as_str(),
            "top-left" | "top-right" | "bottom-left" | "bottom-right" | "custom"
        ) {
            self.position = "top-left".into();
        }
        if !matches!(self.refresh_ms, 500 | 1000) {
            self.refresh_ms = 500;
        }
        let clean_hex = self.accent_hex.trim();
        let valid_hex = clean_hex.len() == 7
            && clean_hex.starts_with('#')
            && clean_hex[1..].bytes().all(|b| b.is_ascii_hexdigit());
        if !valid_hex {
            self.accent_hex = "#388bc6".into();
        } else {
            self.accent_hex = clean_hex.to_ascii_lowercase();
        }
    }

    pub fn has_metric(&self, id: &str) -> bool {
        self.metrics.iter().any(|m| m == id)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CardStyle {
    pub font_scale: String,
    pub family: String,
    pub font: String,
    pub density: String,
    pub surface: String,
    pub header: String,
}

impl CardStyle {
    fn normalize(&mut self) {
        self.font_scale = match self.font_scale.trim() {
            "1.28" | "1.3" => "1.3",
            "1.14" | "1.15" => "1.15",
            "1" => "1",
            "0.9" | "0.85" => "0.85",
            "0.82" | "0.7" => "0.7",
            _ => "",
        }
        .into();
        let clean_family: String = self
            .family
            .trim()
            .chars()
            .filter(|&c| c != '"' && c != '\\' && !c.is_control())
            .take(80)
            .collect();
        self.family = clean_family;
        if !matches!(
            self.font.as_str(),
            "" | "mono" | "condensed" | "bold" | "italic"
        ) {
            self.font.clear();
        }
        if !matches!(self.density.as_str(), "" | "compact" | "roomy") {
            self.density.clear();
        }
        if !matches!(self.surface.as_str(), "" | "accent" | "minimal" | "solid") {
            self.surface.clear();
        }
        if !matches!(self.header.as_str(), "" | "compact") {
            self.header.clear();
        }
    }

    fn is_empty(&self) -> bool {
        self.font_scale.is_empty()
            && self.family.is_empty()
            && self.font.is_empty()
            && self.density.is_empty()
            && self.surface.is_empty()
            && self.header.is_empty()
    }
}

fn normalize_card_styles(map: &mut BTreeMap<String, CardStyle>) {
    map.retain(|id, _| CARDS.contains(&id.as_str()));
    for style in map.values_mut() {
        style.normalize();
    }
    map.retain(|_, style| !style.is_empty());
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LayoutProfile {
    pub id: String,
    pub name: String,
    pub layout: Layout,
    pub font_size: FontSize,
    pub card_styles: BTreeMap<String, CardStyle>,
    pub opacity: u8,
    pub always_on_top: bool,
    pub saved_at: String,
}

impl Default for LayoutProfile {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            layout: Layout::default(),
            font_size: FontSize::default(),
            card_styles: BTreeMap::new(),
            opacity: 100,
            always_on_top: false,
            saved_at: String::new(),
        }
    }
}

impl LayoutProfile {
    fn normalize(&mut self) -> bool {
        self.name = self
            .name
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(48)
            .collect();
        if self.name.is_empty() {
            return false;
        }
        let sanitize_id = |raw: &str| -> String {
            raw.chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                        c.to_ascii_lowercase()
                    } else {
                        '-'
                    }
                })
                .collect::<String>()
                .trim_matches('-')
                .chars()
                .take(48)
                .collect()
        };
        let mut clean_id = sanitize_id(self.id.trim());
        if clean_id.is_empty() {
            clean_id = sanitize_id(&self.name);
        }
        if clean_id.is_empty() {
            clean_id = "profile".into();
        }
        self.id = clean_id;
        self.layout.normalize();
        normalize_card_styles(&mut self.card_styles);
        self.opacity = self.opacity.clamp(50, 100);
        self.saved_at = self.saved_at.trim().chars().take(40).collect();
        true
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub layout: Layout,
    pub telemetry: Telemetry,
    pub theme: Theme,
    pub always_on_top: bool,
    pub window_lock_mode: WindowLockMode,
    pub window_bounds: Option<WindowBounds>,
    pub opacity: u8,
    pub general: General,
    pub directories: Directories,
    pub modules: Modules,
    pub privacy: Privacy,
    pub hud: HudConfig,
    pub card_styles: BTreeMap<String, CardStyle>,
    pub layout_profiles: Vec<LayoutProfile>,
    pub diagx_dismissed: Vec<crate::event_log::Key>,
    #[serde(default)]
    pub report_names: BTreeMap<String, String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            layout: Layout::default(),
            telemetry: Telemetry::default(),
            theme: Theme::default(),
            always_on_top: false,
            window_lock_mode: WindowLockMode::None,
            window_bounds: None,
            opacity: 100,
            general: General::default(),
            directories: Directories::default(),
            modules: Modules::default(),
            privacy: Privacy::default(),
            hud: HudConfig::default(),
            card_styles: BTreeMap::new(),
            layout_profiles: Vec::new(),
            diagx_dismissed: Vec::new(),
            report_names: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct General {
    pub start_with_windows: bool,
    pub start_minimized: bool,
    pub minimize_to_tray_on_close: bool,
    pub confirm_destructive_actions: bool,
    pub auto_check_core_watch_updates: bool,
    pub low_memory_mode: bool,
    pub run_as_admin: bool,
    pub onboarding_completed: bool,
    pub live_system_console: bool,
    pub font_size: FontSize,
}

impl Default for General {
    fn default() -> Self {
        Self {
            start_with_windows: false,
            start_minimized: false,
            minimize_to_tray_on_close: false,
            confirm_destructive_actions: true,
            auto_check_core_watch_updates: true,
            low_memory_mode: false,
            run_as_admin: false,
            onboarding_completed: false,
            live_system_console: false,
            font_size: FontSize::Normal,
        }
    }
}

/// Fast startup read used before WebView2 / single-instance initialization to check
/// `(low_memory_mode, run_as_admin)` without opening the full Store.
pub const INSTALL_DEFAULTS_FILE: &str = "install-defaults.json";

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct InstallDefaults {
    pub low_memory_mode: Option<bool>,
    pub run_as_admin: Option<bool>,
    pub start_with_windows: Option<bool>,
    pub apply_manifest: bool,
}

pub fn read_install_defaults(directory: &Path) -> Option<InstallDefaults> {
    read_json::<InstallDefaults>(&directory.join(INSTALL_DEFAULTS_FILE))
        .ok()
        .flatten()
}

pub fn read_startup_flags(directory: &Path) -> (bool, bool) {
    let base = read_json::<Settings>(&directory.join(SETTINGS_FILE))
        .ok()
        .flatten()
        .map(|settings| {
            (
                settings.general.low_memory_mode,
                settings.general.run_as_admin,
            )
        })
        .unwrap_or((false, false));
    if let Some(defaults) = read_install_defaults(directory) {
        return (
            defaults.low_memory_mode.unwrap_or(base.0),
            defaults.run_as_admin.unwrap_or(base.1),
        );
    }
    base
}

/// Fast startup read used before WebView2 initialization to check whether Low-Memory Mode is enabled.
#[cfg(test)]
pub fn read_low_memory_mode(directory: &Path) -> bool {
    read_startup_flags(directory).0
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Directories {
    pub projects_root: String,
    pub exports_root: String,
    pub wsl_install_root: String,
    pub organizer_dest_root: String,
    pub editor_path: String,
}

impl Default for Directories {
    fn default() -> Self {
        let profile = std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .unwrap_or_default();
        Self {
            projects_root: profile.join("Documents").to_string_lossy().into_owned(),
            exports_root: profile
                .join("Documents")
                .join("CoreWatch Exports")
                .to_string_lossy()
                .into_owned(),
            wsl_install_root: r"C:\WSL".into(),
            organizer_dest_root: profile.join("Organized").to_string_lossy().into_owned(),
            editor_path: String::new(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Modules {
    pub disabled: Vec<String>,
    pub uninstalled: Option<Vec<String>>,
}

impl Modules {
    pub fn available(&self, id: &str) -> bool {
        !self
            .uninstalled
            .as_ref()
            .is_some_and(|modules| modules.iter().any(|module| module == id))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Privacy {
    pub auto_public_ip: bool,
    pub record_history: bool,
    pub history_days: u8,
}

impl Default for Privacy {
    fn default() -> Self {
        Self {
            auto_public_ip: false,
            record_history: true,
            history_days: 30,
        }
    }
}

impl Settings {
    fn normalize(&mut self) {
        self.layout.normalize();
        self.theme.normalize();
        self.hud.normalize();
        self.opacity = self.opacity.clamp(50, 100);
        if let Some(bounds) = self.window_bounds.as_mut() {
            bounds.width = bounds.width.max(480);
            bounds.height = bounds.height.max(480);
        }
        retain_unique(&mut self.modules.disabled, INSTALLED_MODULES);
        if let Some(uninstalled) = self.modules.uninstalled.as_mut() {
            retain_unique(uninstalled, INSTALLED_MODULES);
        }
        normalize_card_styles(&mut self.card_styles);
        let mut seen_profiles = HashSet::new();
        self.layout_profiles
            .retain_mut(|profile| profile.normalize() && seen_profiles.insert(profile.id.clone()));
        if self.layout_profiles.len() > 20 {
            self.layout_profiles.truncate(20);
        }
        if !matches!(self.privacy.history_days, 1 | 7 | 30) {
            self.privacy.history_days = Privacy::default().history_days;
        }
        prune_diagx_dismissed(&mut self.diagx_dismissed, now_epoch_ms());
    }
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Changes {
    layout: Option<Layout>,
    telemetry: Option<Telemetry>,
    theme: Option<Theme>,
    pub always_on_top: Option<bool>,
    pub window_lock_mode: Option<WindowLockMode>,
    pub window_bounds: Option<WindowBounds>,
    pub opacity: Option<u8>,
    pub general: Option<General>,
    pub start_with_windows: Option<bool>,
    pub low_memory_mode: Option<bool>,
    pub run_as_admin: Option<bool>,
    pub onboarding_completed: Option<bool>,
    pub live_system_console: Option<bool>,
    directories: Option<Directories>,
    pub modules: Option<Modules>,
    pub privacy: Option<Privacy>,
    pub hud: Option<HudConfig>,
    pub card_styles: Option<BTreeMap<String, CardStyle>>,
    pub layout_profiles: Option<Vec<LayoutProfile>>,
    pub report_names: Option<BTreeMap<String, String>>,
    #[serde(skip)]
    pub diagnostic_mark: Option<(crate::event_log::Key, bool)>,
    #[serde(skip)]
    pub diagnostic_marks_batch: Option<(Vec<crate::event_log::Key>, bool)>,
    #[serde(skip)]
    pub diagnostic_restore_all: bool,
}

impl Changes {
    fn apply(self, settings: &mut Settings) {
        if let Some(layout) = self.layout {
            settings.layout = layout;
        }
        if let Some(telemetry) = self.telemetry {
            settings.telemetry = telemetry;
        }
        if let Some(theme) = self.theme {
            settings.theme = theme;
        }
        if let Some(always_on_top) = self.always_on_top {
            settings.always_on_top = always_on_top;
        }
        if let Some(lock_mode) = self.window_lock_mode {
            settings.window_lock_mode = lock_mode;
        }
        if let Some(bounds) = self.window_bounds {
            settings.window_bounds = Some(bounds);
        }
        if let Some(opacity) = self.opacity {
            settings.opacity = opacity;
        }
        if let Some(general) = self.general {
            settings.general = general;
        }
        if let Some(enabled) = self.start_with_windows {
            settings.general.start_with_windows = enabled;
        }
        if let Some(low_mem) = self.low_memory_mode {
            settings.general.low_memory_mode = low_mem;
        }
        if let Some(run_as_admin) = self.run_as_admin {
            settings.general.run_as_admin = run_as_admin;
        }
        if let Some(completed) = self.onboarding_completed {
            settings.general.onboarding_completed = completed;
        }
        if let Some(live_console) = self.live_system_console {
            settings.general.live_system_console = live_console;
        }
        if let Some(directories) = self.directories {
            settings.directories = directories;
        }
        if let Some(mut modules) = self.modules {
            if modules.uninstalled.is_none() {
                modules.uninstalled = settings.modules.uninstalled.take();
            }
            settings.modules = modules;
        }
        if let Some(privacy) = self.privacy {
            settings.privacy = privacy;
        }
        if let Some(hud) = self.hud {
            settings.hud = hud;
        }
        if let Some(card_styles) = self.card_styles {
            settings.card_styles = card_styles;
        }
        if let Some(layout_profiles) = self.layout_profiles {
            settings.layout_profiles = layout_profiles;
        }
        if let Some(report_names) = self.report_names {
            settings.report_names = report_names;
        }
        if let Some((mut key, solved)) = self.diagnostic_mark {
            settings.diagx_dismissed.retain(|current| *current != key);
            if solved {
                key.solved_at_ms = Some(now_epoch_ms());
                settings.diagx_dismissed.push(key);
            }
        }
        if let Some((mut keys, solved)) = self.diagnostic_marks_batch {
            let key_set: HashSet<crate::event_log::Key> = keys.iter().cloned().collect();
            settings
                .diagx_dismissed
                .retain(|current| !key_set.contains(current));
            if solved {
                let now = now_epoch_ms();
                for k in &mut keys {
                    k.solved_at_ms = Some(now);
                }
                settings.diagx_dismissed.extend(keys);
            }
        }
        if self.diagnostic_restore_all {
            settings.diagx_dismissed.clear();
        }
        settings.normalize();
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub settings: Settings,
    initialized: bool,
    wallpaper_version: Option<u64>,
}

struct Wallpaper {
    mime: &'static str,
    bytes: Vec<u8>,
}

fn detect_image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else {
        None
    }
}

fn probe_wallpaper_mime(path: &Path) -> io::Result<Option<&'static str>> {
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    if file.metadata()?.len() > MAX_IMAGE_BYTES as u64 {
        return Err(io::Error::other(
            "The dashboard file exceeds the supported size.",
        ));
    }
    let mut header = [0u8; 16];
    let n = file.read(&mut header)?;
    detect_image_mime(&header[..n])
        .map(Some)
        .ok_or_else(|| io::Error::other("Choose a PNG, JPEG, or WebP image."))
}

impl Wallpaper {
    fn parse(bytes: Vec<u8>) -> io::Result<Self> {
        if bytes.len() > MAX_IMAGE_BYTES {
            return Err(io::Error::other("Choose an image no larger than 12 MiB."));
        }
        let mime = detect_image_mime(&bytes)
            .ok_or_else(|| io::Error::other("Choose a PNG, JPEG, or WebP image."))?;
        Ok(Self { mime, bytes })
    }
}

#[derive(Default)]
struct Saved {
    settings: Settings,
    initialized: bool,
    /// MIME type of the active wallpaper. For disk-backed stores, raw bytes are
    /// streamed from disk on demand rather than pinned in RAM (saves up to 12 MiB).
    wallpaper_mime: Option<&'static str>,
    /// Used only for in-memory stores (e.g. smoke tests with `directory: None`).
    memory_wallpaper: Option<Vec<u8>>,
    wallpaper_generation: u64,
}

pub struct Store {
    directory: Option<PathBuf>,
    legacy_directory: Option<PathBuf>,
    saved: Mutex<Saved>,
}

impl Store {
    pub fn open(directory: Option<PathBuf>, legacy_directory: Option<PathBuf>) -> Self {
        let mut saved = Saved::default();
        if let Some(path) = &directory {
            match read_json::<Settings>(&path.join(SETTINGS_FILE)) {
                Ok(Some(mut settings)) => {
                    settings.normalize();
                    saved.settings = settings;
                    saved.initialized = true;
                }
                Ok(None) => {}
                Err(error) => eprintln!("Dashboard preferences: {error}"),
            }
            match probe_wallpaper_mime(&path.join(WALLPAPER_FILE)) {
                Ok(mime) => saved.wallpaper_mime = mime,
                Err(error) => eprintln!("Dashboard wallpaper: {error}"),
            }
        }
        Self {
            directory,
            legacy_directory,
            saved: Mutex::new(saved),
        }
    }

    pub fn state(&self) -> State {
        let saved = self.saved.lock().unwrap_or_else(|e| e.into_inner());
        State {
            settings: saved.settings.clone(),
            initialized: saved.initialized,
            wallpaper_version: saved.wallpaper_mime.map(|_| saved.wallpaper_generation),
        }
    }

    pub fn prune_expired_diagx(&self) -> Vec<crate::event_log::Key> {
        let mut saved = self.saved.lock().unwrap_or_else(|e| e.into_inner());
        let changed = prune_diagx_dismissed(&mut saved.settings.diagx_dismissed, now_epoch_ms());
        if changed
            && let Some(path) = &self.directory
            && let Ok(bytes) = serde_json::to_vec_pretty(&saved.settings)
        {
            let _ = write_atomic(path, SETTINGS_FILE, &bytes);
        }
        saved.settings.diagx_dismissed.clone()
    }

    pub fn polling_profile(&self) -> PollingProfile {
        self.saved
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .settings
            .telemetry
            .polling_profile
    }

    pub fn module_available(&self, id: &str) -> bool {
        self.saved
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .settings
            .modules
            .available(id)
    }

    pub fn privacy(&self) -> Privacy {
        self.saved
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .settings
            .privacy
    }

    pub fn directory(&self) -> Option<&Path> {
        self.directory.as_deref()
    }

    pub fn update(
        &self,
        changes: Changes,
        apply: impl FnOnce(PollingProfile),
    ) -> io::Result<Settings> {
        let mut saved = self.saved.lock().unwrap_or_else(|e| e.into_inner());
        let mut settings = saved.settings.clone();
        changes.apply(&mut settings);
        if let Some(path) = &self.directory
            && (!saved.initialized || settings != saved.settings)
        {
            write_atomic(path, SETTINGS_FILE, &serde_json::to_vec_pretty(&settings)?)?;
        }
        saved.settings = settings.clone();
        saved.initialized = true;
        apply(settings.telemetry.polling_profile);
        Ok(settings)
    }

    pub fn legacy_changes(&self) -> io::Result<Changes> {
        #[derive(Default, Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct LegacyUi {
            layout: Option<Layout>,
            theme: Option<Theme>,
            window_lock_mode: Option<WindowLockMode>,
        }
        #[derive(Default, Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct LegacyApp {
            telemetry: Option<Telemetry>,
            directories: Option<Directories>,
            general: Option<General>,
        }
        let path = self.legacy_directory.as_ref().ok_or_else(|| {
            io::Error::other("CoreWatch's PowerShell preferences are unavailable.")
        })?;
        let ui: LegacyUi = read_json(&path.join("ui-settings.json"))?.unwrap_or_default();
        let app: LegacyApp = read_json(&path.join("settings.json"))?.unwrap_or_default();
        if ui.layout.is_none()
            && ui.theme.is_none()
            && ui.window_lock_mode.is_none()
            && app.telemetry.is_none()
            && app.directories.is_none()
            && app.general.is_none()
        {
            return Err(io::Error::other(
                "No dashboard preferences were found in the PowerShell version.",
            ));
        }
        // Preserve RustCoreWatch-only fields that did not exist in the legacy PowerShell edition.
        let general = app.general.map(|mut imported| {
            let current = self.saved.lock().unwrap_or_else(|e| e.into_inner());
            imported.low_memory_mode = current.settings.general.low_memory_mode;
            imported.run_as_admin = current.settings.general.run_as_admin;
            imported.onboarding_completed = current.settings.general.onboarding_completed;
            imported.live_system_console = current.settings.general.live_system_console;
            imported
        });
        Ok(Changes {
            layout: ui.layout,
            theme: ui.theme,
            window_lock_mode: ui.window_lock_mode,
            telemetry: app.telemetry,
            directories: app.directories,
            general,
            always_on_top: None,
            ..Changes::default()
        })
    }

    pub fn set_wallpaper(&self, bytes: Vec<u8>) -> io::Result<u64> {
        let wallpaper = Wallpaper::parse(bytes)?;
        let mut saved = self.saved.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(path) = &self.directory {
            write_atomic(path, WALLPAPER_FILE, &wallpaper.bytes)?;
            saved.memory_wallpaper = None;
        } else {
            saved.memory_wallpaper = Some(wallpaper.bytes);
        }
        saved.wallpaper_mime = Some(wallpaper.mime);
        saved.wallpaper_generation += 1;
        Ok(saved.wallpaper_generation)
    }

    pub fn remove_wallpaper(&self) -> io::Result<()> {
        let mut saved = self.saved.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(path) = &self.directory {
            match fs::remove_file(path.join(WALLPAPER_FILE)) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        saved.wallpaper_mime = None;
        saved.memory_wallpaper = None;
        Ok(())
    }

    pub fn serve_wallpaper(&self, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
        if request.method() == Method::GET && request.uri().path() == "/wallpaper" {
            let (mime, memory_bytes) = {
                let saved = self.saved.lock().unwrap_or_else(|e| e.into_inner());
                (saved.wallpaper_mime, saved.memory_wallpaper.clone())
            };
            if let Some(mime) = mime {
                let bytes = match memory_bytes {
                    Some(bytes) => Some(bytes),
                    None => self
                        .directory
                        .as_ref()
                        .and_then(|dir| {
                            read_limited(&dir.join(WALLPAPER_FILE), MAX_IMAGE_BYTES).ok()
                        })
                        .flatten(),
                };
                if let Some(bytes) = bytes {
                    return Response::builder()
                        .header(header::CONTENT_TYPE, mime)
                        .header(header::CACHE_CONTROL, "no-store")
                        .header("X-Content-Type-Options", "nosniff")
                        .body(bytes)
                        .expect("build wallpaper response");
                }
            }
        }
        Response::builder()
            .status(StatusCode::NOT_FOUND)
            .body(Vec::new())
            .unwrap()
    }
}

fn read_json<T: DeserializeOwned>(path: &Path) -> io::Result<Option<T>> {
    read_limited(path, MAX_SETTINGS_BYTES)?
        .map(|bytes| serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes)))
        .transpose()
        .map_err(io::Error::from)
}

fn read_limited(path: &Path, limit: usize) -> io::Result<Option<Vec<u8>>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(io::Error::other(
            "The dashboard file exceeds the supported size.",
        ));
    }
    Ok(Some(bytes))
}

fn write_atomic(directory: &Path, filename: &str, bytes: &[u8]) -> io::Result<()> {
    fs::create_dir_all(directory)?;
    let mut temp = tempfile::NamedTempFile::new_in(directory)?;
    temp.write_all(bytes)?;
    temp.persist(directory.join(filename))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_window_and_uninstalled_modules_survive_legacy_preferences() {
        let store = Store::open(None, None);
        let first = Changes {
            window_bounds: Some(WindowBounds {
                x: 0,
                y: 0,
                width: 7680,
                height: 4320,
                maximized: false,
            }),
            modules: Some(Modules {
                disabled: Vec::new(),
                uninstalled: Some(vec!["tasksports".into()]),
            }),
            ..Changes::default()
        };
        store.update(first, |_| {}).unwrap();
        let old_client = serde_json::from_str(r#"{"modules":{"disabled":["alerts"]}}"#).unwrap();
        let saved = store.update(old_client, |_| {}).unwrap();
        assert_eq!(saved.window_bounds.unwrap().width, 7680);
        assert!(!saved.modules.available("tasksports"));
        assert!(saved.modules.available("alerts"));
        assert_eq!(saved.modules.disabled, ["alerts"]);
    }

    #[test]
    fn imports_powershell_aliases_without_overwriting_the_source() {
        let legacy = tempfile::tempdir().unwrap();
        let rust = tempfile::tempdir().unwrap();
        let ui = br##"{"layout":{"order":["network","identity","identity","old"],"wideCards":["network"],"hiddenCards":["infra"],"collapsedCards":["storage"],"hiddenMetrics":["hw-ram"]},"theme":{"bgApp":"#ABC","accent":"url(unsafe)"}}"##;
        let app = br#"{"telemetry":{"pollingProfile":"eco","temperatureUnit":"F"}}"#;
        fs::write(legacy.path().join("ui-settings.json"), ui).unwrap();
        fs::write(legacy.path().join("settings.json"), app).unwrap();
        let store = Store::open(Some(rust.path().into()), Some(legacy.path().into()));
        let next = store
            .update(store.legacy_changes().unwrap(), |_| {})
            .unwrap();
        assert_eq!(
            next.layout.order,
            [
                "network", "security", "identity", "hardware", "storage", "infra", "console"
            ]
        );
        assert_eq!(next.layout.wide, ["network", "security"]);
        assert_eq!(next.layout.hidden, ["infra"]);
        assert_eq!(next.layout.collapsed, ["storage"]);
        assert_eq!(next.layout.hidden_metrics, ["hw-ram"]);
        assert_eq!(
            next.telemetry,
            Telemetry {
                polling_profile: PollingProfile::Eco,
                temperature_unit: TemperatureUnit::F
            }
        );
        assert_eq!(next.theme.bg_app, "#aabbcc");
        assert_eq!(next.theme.accent, Theme::default().accent);
        assert_eq!(
            fs::read(legacy.path().join("ui-settings.json")).unwrap(),
            ui
        );
        assert_eq!(fs::read(legacy.path().join("settings.json")).unwrap(), app);
        assert_eq!(
            Store::open(Some(rust.path().into()), None).state().settings,
            next
        );
    }

    #[test]
    fn patches_preserve_other_preferences_and_report_the_chosen_cadence() {
        let path = tempfile::tempdir().unwrap();
        let store = Store::open(Some(path.path().into()), None);
        store
            .update(
                Changes {
                    always_on_top: Some(true),
                    ..Changes::default()
                },
                |_| {},
            )
            .unwrap();
        let settings = store
            .update(
                Changes {
                    telemetry: Some(Telemetry {
                        polling_profile: PollingProfile::Fast,
                        temperature_unit: TemperatureUnit::C,
                    }),
                    ..Changes::default()
                },
                |profile| {
                    assert_eq!(profile.fast_interval(), Duration::from_millis(250));
                    assert_eq!(profile.details_interval(), Duration::from_millis(1500));
                },
            )
            .unwrap();
        assert!(settings.always_on_top);
        assert!(
            Store::open(Some(path.path().into()), None)
                .state()
                .settings
                .always_on_top
        );
    }

    #[test]
    fn wallpaper_route_serves_the_selected_image_at_one_path() {
        let path = tempfile::tempdir().unwrap();
        let store = Store::open(Some(path.path().into()), None);
        assert!(store.set_wallpaper(b"<svg></svg>".to_vec()).is_err());
        let bytes = b"\x89PNG\r\n\x1a\nbinary image data".to_vec();
        store.set_wallpaper(bytes.clone()).unwrap();
        let store = Store::open(Some(path.path().into()), None);
        let request = |path| Request::builder().uri(path).body(Vec::new()).unwrap();
        let response = store.serve_wallpaper(&request("/wallpaper?v=1"));
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CONTENT_TYPE], "image/png");
        assert_eq!(response.body(), &bytes);
        assert_eq!(
            store
                .serve_wallpaper(&request("/dashboard-preferences.json"))
                .status(),
            StatusCode::NOT_FOUND
        );
        store.remove_wallpaper().unwrap();
        assert_eq!(
            store.serve_wallpaper(&request("/wallpaper")).status(),
            StatusCode::NOT_FOUND
        );
        assert!(
            Store::open(Some(path.path().into()), None)
                .state()
                .wallpaper_version
                .is_none()
        );
    }

    #[test]
    fn persists_font_size_window_lock_and_bounds() {
        let path = tempfile::tempdir().unwrap();
        let store = Store::open(Some(path.path().into()), None);
        let general = General {
            font_size: FontSize::Large,
            ..General::default()
        };
        let next = store
            .update(
                Changes {
                    general: Some(general),
                    window_lock_mode: Some(WindowLockMode::Position),
                    window_bounds: Some(WindowBounds {
                        x: 100,
                        y: 50,
                        width: 1200,
                        height: 900,
                        maximized: true,
                    }),
                    ..Changes::default()
                },
                |_| {},
            )
            .unwrap();
        assert_eq!(next.general.font_size, FontSize::Large);
        assert_eq!(next.window_lock_mode, WindowLockMode::Position);
        assert_eq!(next.window_bounds.unwrap().width, 1200);
        assert!(next.window_bounds.unwrap().maximized);
        let reloaded = Store::open(Some(path.path().into()), None).state().settings;
        assert_eq!(reloaded.general.font_size, FontSize::Large);
        assert_eq!(reloaded.window_lock_mode, WindowLockMode::Position);
        assert_eq!(reloaded.window_bounds, next.window_bounds);
        let legacy: WindowBounds =
            serde_json::from_str(r#"{"x":10,"y":20,"width":1100,"height":850}"#).unwrap();
        assert!(!legacy.maximized);
        assert_eq!(legacy.width, 1100);
    }

    #[test]
    fn installer_and_catalog_include_every_installed_module() {
        let catalog = include_str!("../docs/modules-catalog.json");
        let iss = include_str!("../build/RustCoreWatch.iss");
        for id in INSTALLED_MODULES {
            if !matches!(*id, "updates" | "appstore") {
                assert!(
                    catalog.contains(&format!("\"id\": \"{id}\"")),
                    "Module '{id}' missing from docs/modules-catalog.json"
                );
            }
            assert!(
                iss.contains(&format!("'{id}'")),
                "Module '{id}' missing from build/RustCoreWatch.iss AppendModuleIfSelected manifest"
            );
        }
    }

    #[test]
    fn persists_and_preloads_low_memory_mode() {
        let path = tempfile::tempdir().unwrap();
        assert!(!read_low_memory_mode(path.path()));
        let store = Store::open(Some(path.path().into()), None);
        let general = General {
            low_memory_mode: true,
            ..General::default()
        };
        store
            .update(
                Changes {
                    general: Some(general),
                    ..Changes::default()
                },
                |_| {},
            )
            .unwrap();
        assert!(read_low_memory_mode(path.path()));
    }

    #[test]
    fn persists_and_preloads_admin_mode_and_onboarding() {
        let path = tempfile::tempdir().unwrap();
        assert_eq!(read_startup_flags(path.path()), (false, false));
        let store = Store::open(Some(path.path().into()), None);
        assert!(!store.state().settings.general.run_as_admin);
        assert!(!store.state().settings.general.onboarding_completed);
        let updated = store
            .update(
                Changes {
                    run_as_admin: Some(true),
                    onboarding_completed: Some(true),
                    low_memory_mode: Some(true),
                    ..Changes::default()
                },
                |_| {},
            )
            .unwrap();
        assert!(updated.general.run_as_admin);
        assert!(updated.general.onboarding_completed);
        assert_eq!(read_startup_flags(path.path()), (true, true));
        let reloaded = Store::open(Some(path.path().into()), None).state().settings;
        assert!(reloaded.general.run_as_admin);
        assert!(reloaded.general.onboarding_completed);
    }

    #[test]
    fn quarter_cards_persist_uniquely_and_stay_mutually_exclusive_with_wide() {
        let mut layout = Layout {
            wide: vec!["network".into(), "console".into()],
            quarter: vec![
                "hardware".into(),
                "identity".into(),
                "hardware".into(),
                "network".into(),
                "nonexistent".into(),
            ],
            ..Layout::default()
        };
        layout.normalize();
        assert_eq!(layout.quarter, ["hardware", "identity"]);
    }

    #[test]
    fn layout_profiles_and_card_styles_roundtrip_and_normalize() {
        let path = tempfile::tempdir().unwrap();
        let store = Store::open(Some(path.path().into()), None);
        let legacy: Settings = serde_json::from_str(r#"{"opacity": 95}"#).unwrap();
        assert_eq!(legacy.opacity, 95);
        assert!(legacy.card_styles.is_empty());
        assert!(legacy.layout_profiles.is_empty());

        let mut styles = BTreeMap::new();
        styles.insert(
            "hardware".into(),
            CardStyle {
                font_scale: "1.28".into(),
                family: "Cascadia \"Mono\\".into(),
                font: "mono".into(),
                density: "compact".into(),
                surface: "accent".into(),
                header: "compact".into(),
            },
        );
        styles.insert(
            "invalid-card".into(),
            CardStyle {
                font: "bold".into(),
                ..CardStyle::default()
            },
        );
        let profile = LayoutProfile {
            id: "".into(),
            name: "  Streaming Desk  ".into(),
            layout: Layout::default(),
            font_size: FontSize::Large,
            card_styles: styles.clone(),
            opacity: 20,
            always_on_top: true,
            saved_at: "2026-12-03T22:40:00Z".into(),
        };
        let empty_profile = LayoutProfile {
            name: "   ".into(),
            ..LayoutProfile::default()
        };
        let updated = store
            .update(
                Changes {
                    card_styles: Some(styles),
                    layout_profiles: Some(vec![empty_profile, profile.clone(), profile]),
                    ..Changes::default()
                },
                |_| {},
            )
            .unwrap();
        assert_eq!(updated.card_styles.len(), 1);
        assert_eq!(updated.card_styles["hardware"].font_scale, "1.3");
        assert_eq!(updated.card_styles["hardware"].family, "Cascadia Mono");
        assert_eq!(updated.layout_profiles.len(), 1);
        let saved = &updated.layout_profiles[0];
        assert_eq!(saved.id, "streaming-desk");
        assert_eq!(saved.name, "Streaming Desk");
        assert_eq!(saved.font_size, FontSize::Large);
        assert_eq!(saved.opacity, 50);
        assert!(saved.always_on_top);

        let reloaded = Store::open(Some(path.path().into()), None).state().settings;
        assert_eq!(reloaded.layout_profiles, updated.layout_profiles);
        assert_eq!(reloaded.card_styles, updated.card_styles);
    }

    #[test]
    fn diagx_solved_keys_purge_after_72_hours_and_match_without_timestamp() {
        let now = 1_700_000_000_000u64;
        let fresh = crate::event_log::Key {
            channel: "System".into(),
            record: 10,
            time_ms: now - DIAGX_SOLVED_RETENTION_MS - 60_000,
            solved_at_ms: Some(now - 3_600_000), // Solved 1h ago even though event is >72h old -> kept
        };
        let expired = crate::event_log::Key {
            channel: "System".into(),
            record: 11,
            time_ms: now - 10_000,
            solved_at_ms: Some(now - DIAGX_SOLVED_RETENTION_MS - 1_000), // Solved >72h ago -> purged
        };
        let legacy_expired = crate::event_log::Key {
            channel: "Application".into(),
            record: 12,
            time_ms: now - DIAGX_SOLVED_RETENTION_MS - 5_000,
            solved_at_ms: None, // Legacy entry falls back to event time_ms -> purged
        };
        let mut fresh_no_ts = fresh.clone();
        fresh_no_ts.solved_at_ms = None;
        assert_eq!(fresh, fresh_no_ts);

        let mut keys = vec![fresh.clone(), expired, legacy_expired];
        assert!(prune_diagx_dismissed(&mut keys, now));
        assert_eq!(keys.len(), 1);
        assert_eq!(keys[0].record, 10);
    }
}
