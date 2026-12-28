//! App settings: a small versioned file next to the app config (desktop) or
//! `localStorage` (browser).
//!
//! The Settings screen edits these values live. Each numeric choice is an
//! optional override: when it is absent the token default for the active
//! density applies. `Reset to defaults` clears every override and returns the
//! theme to dark and the density to dense.
//!
//! Desktop: `STREAM_SETTINGS_DIR/settings.json`, else `~/.stream/settings.json`
//! (the same folder as the add-on store). Browser: `localStorage` key
//! `stream.settings`. A file that is older, newer, damaged or out of range
//! falls back to the defaults and carries a clear message; nothing is lost for
//! a valid file.

use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, MutexGuard};

use serde::{Deserialize, Serialize};

use crate::tokens::{self, ButtonStyle, Overrides, PanelHeaderStyle, TagStyle, ToggleStyle};

/// Version written to every settings file and accepted on load.
pub const VERSION: u32 = 1;
/// File name inside the settings folder on desktop.
pub const FILE_NAME: &str = "settings.json";
/// Storage key in the browser build.
pub const STORAGE_KEY: &str = "stream.settings";

/// Allowed ranges. The Settings screen clamps to the same ranges, so a value
/// outside them can only come from an edited or damaged file.
pub const GAP_RANGE: (f32, f32) = (1.0, 12.0);
pub const PAD_RANGE: (f32, f32) = (2.0, 16.0);
pub const ROW_RANGE: (f32, f32) = (18.0, 40.0);
pub const CONTROL_RANGE: (f32, f32) = (18.0, 40.0);
pub const RADIUS_RANGE: (u8, u8) = (0, 16);
pub const FONT_RANGE: (f32, f32) = (0.75, 1.5);
pub const BORDER_RANGE: (f32, f32) = (1.0, 3.0);

/// Theme preference. `System` follows the OS/browser colour scheme; `Dark`
/// and `Light` force one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    System,
    Light,
    #[default]
    Dark,
}

impl ThemeChoice {
    pub const ALL: [ThemeChoice; 3] = [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark];

    pub fn label(self) -> &'static str {
        match self {
            ThemeChoice::System => "System",
            ThemeChoice::Light => "Light",
            ThemeChoice::Dark => "Dark",
        }
    }

    pub fn index(self) -> usize {
        match self {
            ThemeChoice::System => 0,
            ThemeChoice::Light => 1,
            ThemeChoice::Dark => 2,
        }
    }

    pub fn from_index(index: usize) -> Self {
        match index {
            0 => ThemeChoice::System,
            1 => ThemeChoice::Light,
            _ => ThemeChoice::Dark,
        }
    }
}

/// One of the four status colour slots in Settings and Overrides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusSlot {
    Success,
    Warning,
    Danger,
    Info,
}

impl StatusSlot {
    pub const ALL: [StatusSlot; 4] = [
        StatusSlot::Success,
        StatusSlot::Warning,
        StatusSlot::Danger,
        StatusSlot::Info,
    ];

    pub fn label(self) -> &'static str {
        match self {
            StatusSlot::Success => "Success",
            StatusSlot::Warning => "Warning",
            StatusSlot::Danger => "Danger",
            StatusSlot::Info => "Info",
        }
    }
}

/// The saved settings. `None` on an override means "use the token default for
/// the active density".
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub version: u32,
    pub theme: ThemeChoice,
    pub density: tokens::Density,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub toolbar_gap: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub toolbar_pad: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub row_height: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub control_height: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corner_radius: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_scale: Option<f32>,
    /// Status colours as `#RRGGBB`; absent keeps the built-in status ramp.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub success: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub danger: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub info: Option<String>,
    /// Hairline and outline width in pixels (1 to 3).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border_weight: Option<f32>,
    /// Component styles; the default style is left out of the file.
    #[serde(default, skip_serializing_if = "ButtonStyle::is_default")]
    pub button_style: ButtonStyle,
    #[serde(default, skip_serializing_if = "ToggleStyle::is_default")]
    pub toggle_style: ToggleStyle,
    #[serde(default, skip_serializing_if = "TagStyle::is_default")]
    pub tag_style: TagStyle,
    #[serde(default, skip_serializing_if = "PanelHeaderStyle::is_default")]
    pub panel_header_style: PanelHeaderStyle,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: VERSION,
            theme: ThemeChoice::Dark,
            density: tokens::Density::Dense,
            toolbar_gap: None,
            toolbar_pad: None,
            row_height: None,
            control_height: None,
            corner_radius: None,
            accent: None,
            font_scale: None,
            success: None,
            warning: None,
            danger: None,
            info: None,
            border_weight: None,
            button_style: ButtonStyle::Solid,
            toggle_style: ToggleStyle::Switch,
            tag_style: TagStyle::Soft,
            panel_header_style: PanelHeaderStyle::Bar,
        }
    }
}

/// The default accent fill as sRGB bytes (`#5C5CE0`).
pub fn default_accent_rgb() -> [u8; 3] {
    let c = tokens::ACCENT_FILL;
    [c.r(), c.g(), c.b()]
}

/// `#RRGGBB` for three sRGB bytes.
pub fn hex_rgb(rgb: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2])
}

/// Parse a strict `#RRGGBB` accent string.
pub fn parse_hex_rgb(text: &str) -> Option<[u8; 3]> {
    let s = text.trim().trim_start_matches('#');
    if s.len() != 6 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

/// sRGB bytes from a colour-field triple.
pub fn rgb_from_f32(rgb: [f32; 3]) -> [u8; 3] {
    [
        (rgb[0].clamp(0.0, 1.0) * 255.0).round() as u8,
        (rgb[1].clamp(0.0, 1.0) * 255.0).round() as u8,
        (rgb[2].clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

/// Colour-field triple from sRGB bytes.
pub fn rgb_to_f32(rgb: [u8; 3]) -> [f32; 3] {
    [
        f32::from(rgb[0]) / 255.0,
        f32::from(rgb[1]) / 255.0,
        f32::from(rgb[2]) / 255.0,
    ]
}

impl Settings {
    /// The accent as sRGB bytes, when set and valid.
    pub fn accent_rgb(&self) -> Option<[u8; 3]> {
        self.accent.as_deref().and_then(parse_hex_rgb)
    }

    /// One status colour override as sRGB bytes, when set and valid.
    pub fn status_rgb(&self, slot: StatusSlot) -> Option<[u8; 3]> {
        self.status_text(slot).and_then(parse_hex_rgb)
    }

    /// The stored `#RRGGBB` text of one status colour override.
    pub fn status_text(&self, slot: StatusSlot) -> Option<&str> {
        match slot {
            StatusSlot::Success => self.success.as_deref(),
            StatusSlot::Warning => self.warning.as_deref(),
            StatusSlot::Danger => self.danger.as_deref(),
            StatusSlot::Info => self.info.as_deref(),
        }
    }

    fn status_slot_mut(&mut self, slot: StatusSlot) -> &mut Option<String> {
        match slot {
            StatusSlot::Success => &mut self.success,
            StatusSlot::Warning => &mut self.warning,
            StatusSlot::Danger => &mut self.danger,
            StatusSlot::Info => &mut self.info,
        }
    }

    /// Set or clear one status colour from sRGB bytes.
    pub fn set_status_rgb(&mut self, slot: StatusSlot, rgb: [u8; 3]) {
        *self.status_slot_mut(slot) = Some(hex_rgb(rgb));
    }

    /// Drop overrides that equal the active density's default (and a 100 %
    /// font scale or the default accent), so they follow the default again.
    pub fn normalize(&mut self) {
        let scale = self.density.scale();
        let same =
            |value: Option<f32>, default: f32| value.is_some_and(|v| (v - default).abs() < 0.001);
        if same(self.toolbar_gap, scale.gap) {
            self.toolbar_gap = None;
        }
        if same(self.toolbar_pad, scale.panel_pad) {
            self.toolbar_pad = None;
        }
        if same(self.row_height, scale.row) {
            self.row_height = None;
        }
        if same(self.control_height, scale.control) {
            self.control_height = None;
        }
        if same(self.font_scale, 1.0) {
            self.font_scale = None;
        }
        if self.accent_rgb() == Some(default_accent_rgb()) {
            self.accent = None;
        }
        self.version = VERSION;
    }

    /// The token overrides these settings stand for.
    pub fn overrides(&self) -> Overrides {
        Overrides {
            toolbar_gap: self.toolbar_gap,
            toolbar_pad: self.toolbar_pad,
            row_height: self.row_height,
            control_height: self.control_height,
            corner_radius: self.corner_radius,
            accent: self.accent_rgb().filter(|rgb| *rgb != default_accent_rgb()),
            font_scale: self.font_scale.filter(|s| (*s - 1.0).abs() > 0.001),
            success: self.status_rgb(StatusSlot::Success),
            warning: self.status_rgb(StatusSlot::Warning),
            danger: self.status_rgb(StatusSlot::Danger),
            info: self.status_rgb(StatusSlot::Info),
            border_weight: self.border_weight,
            button_style: self.button_style,
            toggle_style: self.toggle_style,
            tag_style: self.tag_style,
            panel_header_style: self.panel_header_style,
        }
    }

    /// Pretty JSON for the settings file.
    pub fn to_json(&self) -> String {
        let mut text = serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".to_string());
        text.push('\n');
        text
    }

    /// Check every field against its allowed range.
    pub fn validate(&self) -> Result<(), String> {
        check_range("toolbar_gap", self.toolbar_gap, GAP_RANGE)?;
        check_range("toolbar_pad", self.toolbar_pad, PAD_RANGE)?;
        check_range("row_height", self.row_height, ROW_RANGE)?;
        check_range("control_height", self.control_height, CONTROL_RANGE)?;
        check_range("font_scale", self.font_scale, FONT_RANGE)?;
        if let Some(radius) = self.corner_radius
            && radius > RADIUS_RANGE.1
        {
            return Err(format!(
                "corner_radius {radius} is outside {} to {}",
                RADIUS_RANGE.0, RADIUS_RANGE.1
            ));
        }
        if let Some(accent) = &self.accent
            && parse_hex_rgb(accent).is_none()
        {
            return Err(format!("accent {accent:?} is not #RRGGBB"));
        }
        check_range("border_weight", self.border_weight, BORDER_RANGE)?;
        for (name, value) in [
            ("success", &self.success),
            ("warning", &self.warning),
            ("danger", &self.danger),
            ("info", &self.info),
        ] {
            if let Some(text) = value
                && parse_hex_rgb(text).is_none()
            {
                return Err(format!("{name} {text:?} is not #RRGGBB"));
            }
        }
        Ok(())
    }
}

fn check_range(name: &str, value: Option<f32>, (low, high): (f32, f32)) -> Result<(), String> {
    if let Some(v) = value
        && (!v.is_finite() || v < low || v > high)
    {
        return Err(format!("{name} {v} is outside {low} to {high}"));
    }
    Ok(())
}

/// Read a settings document. A missing, older or newer version, damaged JSON
/// or an out-of-range value is an error that names the problem; the caller
/// falls back to the defaults with that message.
pub fn from_json(text: &str) -> Result<Settings, String> {
    let raw: serde_json::Value = serde_json::from_str(text)
        .map_err(|error| format!("the file is not valid JSON ({error})"))?;
    if !raw.is_object() {
        return Err("the file is not a settings object".to_string());
    }
    match raw.get("version").and_then(|value| value.as_u64()) {
        Some(version) if version == u64::from(VERSION) => {}
        Some(version) => {
            return Err(format!(
                "the file is version {version}; this build reads version {VERSION}"
            ));
        }
        None => {
            return Err(format!(
                "the file has no version; this build reads version {VERSION}"
            ));
        }
    }
    let mut settings: Settings =
        serde_json::from_value(raw).map_err(|error| format!("the file is damaged ({error})"))?;
    settings.version = VERSION;
    settings.validate()?;
    Ok(settings)
}

/// The result of reading a settings source: the settings to use and a clear
/// message when the source was rejected and the defaults took over.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Loaded {
    pub settings: Settings,
    pub notice: Option<String>,
}

impl Loaded {
    pub fn from_text(text: Option<&str>, source: &str) -> Self {
        let Some(text) = text else {
            return Self::default();
        };
        match from_json(text) {
            Ok(settings) => Self {
                settings,
                notice: None,
            },
            Err(error) => Self {
                settings: Settings::default(),
                notice: Some(format!("Settings file {source}: {error}; defaults loaded")),
            },
        }
    }
}

// ---- desktop file store ------------------------------------------------------

/// The settings folder on desktop: `STREAM_SETTINGS_DIR`, else `~/.stream`.
#[cfg(not(target_arch = "wasm32"))]
pub fn settings_dir() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("STREAM_SETTINGS_DIR") {
        let dir = dir.trim().to_string();
        if !dir.is_empty() {
            return Some(PathBuf::from(dir));
        }
    }
    platform_dir()
}

#[cfg(not(target_arch = "wasm32"))]
fn platform_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))?;
    Some(home.join(".stream"))
}

/// The settings file path on desktop.
#[cfg(not(target_arch = "wasm32"))]
pub fn file_path() -> Option<PathBuf> {
    settings_dir().map(|dir| dir.join(FILE_NAME))
}

/// Read a settings file. A missing file is the defaults with no message.
#[cfg(not(target_arch = "wasm32"))]
pub fn load_file(path: &Path) -> Loaded {
    match std::fs::read_to_string(path) {
        Ok(text) => Loaded::from_text(Some(&text), &path.display().to_string()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Loaded::default(),
        Err(error) => Loaded {
            settings: Settings::default(),
            notice: Some(format!(
                "Settings file {} could not be read ({error}); defaults loaded",
                path.display()
            )),
        },
    }
}

/// Write a settings file, making the folder and replacing the file in one
/// rename so a crash never leaves a partial file behind.
#[cfg(not(target_arch = "wasm32"))]
pub fn save_file(path: &Path, settings: &Settings) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("could not create {}: {error}", parent.display()))?;
    }
    let text = settings.to_json();
    let tmp = path.with_extension("json.tmp");
    if let Err(error) = std::fs::write(&tmp, text) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("could not write {}: {error}", tmp.display()));
    }
    std::fs::rename(&tmp, path).map_err(|error| {
        let _ = std::fs::remove_file(&tmp);
        format!("could not write {}: {error}", path.display())
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn load_storage() -> Loaded {
    match file_path() {
        Some(path) => load_file(&path),
        None => Loaded {
            settings: Settings::default(),
            notice: Some(
                "No settings folder (set HOME or STREAM_SETTINGS_DIR); defaults loaded".to_string(),
            ),
        },
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn save_storage(settings: &Settings) -> Result<(), String> {
    let path = file_path()
        .ok_or_else(|| "no settings folder (set HOME or STREAM_SETTINGS_DIR)".to_string())?;
    save_file(&path, settings)
}

// ---- browser localStorage store ---------------------------------------------

#[cfg(target_arch = "wasm32")]
fn local_storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

#[cfg(target_arch = "wasm32")]
fn load_storage() -> Loaded {
    let Some(storage) = local_storage() else {
        return Loaded {
            settings: Settings::default(),
            notice: Some(
                "Browser storage is not available; defaults loaded for this session".to_string(),
            ),
        };
    };
    let stored = storage.get_item(STORAGE_KEY).ok().flatten();
    Loaded::from_text(stored.as_deref(), "in browser storage")
}

#[cfg(target_arch = "wasm32")]
fn save_storage(settings: &Settings) -> Result<(), String> {
    let storage = local_storage().ok_or_else(|| "browser storage is not available".to_string())?;
    storage
        .set_item(STORAGE_KEY, &settings.to_json())
        .map_err(|_| "browser storage refused the write".to_string())
}

// ---- active settings and live theme application ------------------------------

/// Where settings are saved, for the Settings screen and messages.
pub fn storage_label() -> String {
    #[cfg(target_arch = "wasm32")]
    {
        "browser storage".to_string()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        file_path()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| "no settings folder".to_string())
    }
}

struct Active {
    settings: Settings,
    /// Message shown in the Settings screen until the next successful save.
    load_message: Option<String>,
    /// Last save failure shown in the Settings screen.
    save_error: Option<String>,
    /// One-time startup notice for the status bar warning.
    startup_notice: Option<String>,
}

impl Default for Active {
    fn default() -> Self {
        Self {
            settings: Settings::default(),
            load_message: None,
            save_error: None,
            startup_notice: None,
        }
    }
}

static ACTIVE: LazyLock<Mutex<Active>> = LazyLock::new(|| Mutex::new(Active::default()));

fn active() -> MutexGuard<'static, Active> {
    ACTIVE.lock().unwrap_or_else(|poison| poison.into_inner())
}

/// The active settings.
pub fn current() -> Settings {
    active().settings.clone()
}

/// Token overrides for the active settings.
pub fn overrides() -> Overrides {
    active().settings.overrides()
}

/// Fallback message from the last load, until a save clears it.
pub fn load_message() -> Option<String> {
    active().load_message.clone()
}

/// Last save failure, until a save succeeds.
pub fn save_error() -> Option<String> {
    active().save_error.clone()
}

/// One-time startup notice for the status bar.
pub fn take_startup_notice() -> Option<String> {
    active().startup_notice.take()
}

/// Install loaded settings as the active values.
pub fn activate(loaded: Loaded) {
    let mut state = active();
    state.settings = loaded.settings;
    state.load_message = loaded.notice.clone();
    state.startup_notice = loaded.notice;
    state.save_error = None;
}

/// Load the settings for this start (file on desktop, localStorage in the
/// browser). Never fails: a bad source falls back to defaults with a notice.
pub fn load_startup() {
    let loaded = load_storage();
    activate(loaded);
}

/// Save and apply new settings. The live values change even when the save
/// fails, so the app stays usable; the error is kept for the Settings screen.
pub fn update(ctx: &egui::Context, mut settings: Settings) -> Result<(), String> {
    settings.normalize();
    let saved = save_storage(&settings);
    {
        let mut state = active();
        state.settings = settings;
        state.startup_notice = None;
        state.load_message = None;
        match &saved {
            Ok(()) => state.save_error = None,
            Err(error) => state.save_error = Some(error.clone()),
        }
    }
    apply_theme(ctx);
    saved
}

/// Reset every setting to its default, save, and apply.
pub fn reset(ctx: &egui::Context) -> Result<(), String> {
    update(ctx, Settings::default())
}

/// True when the active settings are the defaults.
pub fn is_default() -> bool {
    active().settings == Settings::default()
}

fn resolved_dark(choice: ThemeChoice, ctx: &egui::Context) -> bool {
    match choice {
        ThemeChoice::Dark => true,
        ThemeChoice::Light => false,
        // Follow the OS/browser scheme; dark until one is reported.
        ThemeChoice::System => !matches!(ctx.system_theme(), Some(egui::Theme::Light)),
    }
}

/// Push the active settings into the theme atoms and reinstall the theme on
/// the context, so the whole app and every pane follow at once.
pub fn apply_theme(ctx: &egui::Context) {
    let settings = current();
    crate::theme::set_dark(resolved_dark(settings.theme, ctx));
    crate::theme::set_density(settings.density);
    crate::theme::apply(ctx);
}

/// Follow a live OS/browser theme change while the choice is `System`.
/// Returns true when the theme changed.
pub fn sync_system_theme(ctx: &egui::Context) -> bool {
    let choice = active().settings.theme;
    if choice != ThemeChoice::System {
        return false;
    }
    let dark = resolved_dark(choice, ctx);
    if dark == crate::theme::dark() {
        return false;
    }
    crate::theme::set_dark(dark);
    crate::theme::apply(ctx);
    true
}

/// Flip to the opposite explicit theme (the workbench Theme button, the
/// Display menu and Ctrl+Shift+T). Persists the choice.
pub fn toggle_theme(ctx: &egui::Context) -> Result<(), String> {
    let mut settings = current();
    settings.theme = if crate::theme::dark() {
        ThemeChoice::Light
    } else {
        ThemeChoice::Dark
    };
    update(ctx, settings)
}

/// Change density (the workbench header switch). Persists the choice.
pub fn set_density(ctx: &egui::Context, density: tokens::Density) -> Result<(), String> {
    let mut settings = current();
    settings.density = density;
    update(ctx, settings)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("stream-settings-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn defaults_are_versioned_dark_dense_and_follow_the_tokens() {
        let settings = Settings::default();
        assert_eq!(settings.version, VERSION);
        assert_eq!(settings.theme, ThemeChoice::Dark);
        assert_eq!(settings.density, tokens::Density::Dense);
        assert_eq!(settings.overrides(), Overrides::default());
        assert_eq!(
            settings.to_json(),
            "{\n  \"version\": 1,\n  \"theme\": \"dark\",\n  \"density\": \"dense\"\n}\n"
        );
    }

    #[test]
    fn every_choice_round_trips_through_json() {
        let mut settings = Settings {
            version: 1,
            theme: ThemeChoice::Light,
            density: tokens::Density::Comfortable,
            toolbar_gap: Some(5.0),
            toolbar_pad: Some(11.0),
            row_height: Some(28.0),
            control_height: Some(26.0),
            corner_radius: Some(7),
            accent: Some("#2E8B57".to_string()),
            font_scale: Some(1.15),
            success: Some("#22AA66".to_string()),
            warning: Some("#DDAA22".to_string()),
            danger: Some("#DD3344".to_string()),
            info: Some("#3388DD".to_string()),
            border_weight: Some(2.0),
            button_style: ButtonStyle::Outline,
            toggle_style: ToggleStyle::Checkbox,
            tag_style: TagStyle::Outline,
            panel_header_style: PanelHeaderStyle::Rule,
        };
        settings.normalize();
        assert_eq!(settings.toolbar_gap, Some(5.0));
        assert_eq!(settings.accent.as_deref(), Some("#2E8B57"));
        let text = settings.to_json();
        let read = from_json(&text).expect("round trip");
        assert_eq!(read, settings);
        assert_eq!(
            read.overrides(),
            Overrides {
                toolbar_gap: Some(5.0),
                toolbar_pad: Some(11.0),
                row_height: Some(28.0),
                control_height: Some(26.0),
                corner_radius: Some(7),
                accent: Some([0x2E, 0x8B, 0x57]),
                font_scale: Some(1.15),
                success: Some([0x22, 0xAA, 0x66]),
                warning: Some([0xDD, 0xAA, 0x22]),
                danger: Some([0xDD, 0x33, 0x44]),
                info: Some([0x33, 0x88, 0xDD]),
                border_weight: Some(2.0),
                button_style: ButtonStyle::Outline,
                toggle_style: ToggleStyle::Checkbox,
                tag_style: TagStyle::Outline,
                panel_header_style: PanelHeaderStyle::Rule,
            }
        );
        // Every theme and density label round-trips too.
        for theme in ThemeChoice::ALL {
            for density in tokens::Density::ALL {
                let mut s = Settings::default();
                s.theme = theme;
                s.density = density;
                let back = from_json(&s.to_json()).expect("simple round trip");
                assert_eq!((back.theme, back.density), (theme, density));
            }
        }
    }

    #[test]
    fn values_equal_to_the_density_default_follow_the_density_again() {
        let mut settings = Settings::default();
        settings.toolbar_gap = Some(4.0);
        settings.toolbar_pad = Some(7.0);
        settings.row_height = Some(24.0);
        settings.control_height = Some(22.0);
        settings.font_scale = Some(1.0);
        settings.accent = Some("#5C5CE0".to_string());
        settings.normalize();
        assert_eq!(settings, Settings::default());

        // A custom gap equal to the other density's default is kept.
        settings.density = tokens::Density::Comfortable;
        settings.toolbar_gap = Some(4.0);
        settings.normalize();
        assert_eq!(settings.toolbar_gap, Some(4.0));
        settings.toolbar_gap = Some(6.0);
        settings.normalize();
        assert_eq!(settings.toolbar_gap, None);
    }

    #[test]
    fn an_older_file_falls_back_to_defaults_with_a_clear_message() {
        let old = "{\"version\": 0, \"theme\": \"light\", \"density\": \"comfortable\"}";
        let loaded = Loaded::from_text(Some(old), "test.json");
        assert_eq!(loaded.settings, Settings::default());
        let notice = loaded.notice.expect("a notice");
        assert!(notice.contains("test.json"), "{notice}");
        assert!(notice.contains("version 0"), "{notice}");
        assert!(notice.contains("version 1"), "{notice}");
        assert!(notice.contains("defaults loaded"), "{notice}");

        // A file without a version is an older file too.
        let unversioned = "{\"theme\": \"light\"}";
        let loaded = Loaded::from_text(Some(unversioned), "old.json");
        assert_eq!(loaded.settings, Settings::default());
        let notice = loaded.notice.expect("a notice");
        assert!(notice.contains("no version"), "{notice}");
        assert!(notice.contains("defaults loaded"), "{notice}");

        // A newer file falls back the same way.
        let newer = "{\"version\": 99, \"theme\": \"light\"}";
        let loaded = Loaded::from_text(Some(newer), "new.json");
        assert_eq!(loaded.settings, Settings::default());
        assert!(loaded.notice.expect("a notice").contains("version 99"));
    }

    #[test]
    fn a_broken_or_out_of_range_file_falls_back_to_defaults_with_a_clear_message() {
        let broken = Loaded::from_text(Some("{not json"), "broken.json");
        assert_eq!(broken.settings, Settings::default());
        let notice = broken.notice.expect("a notice");
        assert!(notice.contains("not valid JSON"), "{notice}");
        assert!(notice.contains("defaults loaded"), "{notice}");

        let wrong_shape = Loaded::from_text(Some("[1, 2, 3]"), "list.json");
        assert_eq!(wrong_shape.settings, Settings::default());
        assert!(
            wrong_shape
                .notice
                .expect("a notice")
                .contains("not a settings object")
        );

        let bad_gap = "{\"version\": 1, \"toolbar_gap\": 99}";
        let loaded = Loaded::from_text(Some(bad_gap), "bad.json");
        assert_eq!(loaded.settings, Settings::default());
        let notice = loaded.notice.expect("a notice");
        assert!(notice.contains("toolbar_gap 99"), "{notice}");
        assert!(notice.contains("defaults loaded"), "{notice}");

        let bad_accent = "{\"version\": 1, \"accent\": \"blue\"}";
        let loaded = Loaded::from_text(Some(bad_accent), "accent.json");
        assert_eq!(loaded.settings, Settings::default());
        assert!(loaded.notice.expect("a notice").contains("accent"));

        let bad_radius = "{\"version\": 1, \"corner_radius\": 200}";
        let loaded = Loaded::from_text(Some(bad_radius), "radius.json");
        assert_eq!(loaded.settings, Settings::default());
        assert!(
            loaded
                .notice
                .expect("a notice")
                .contains("corner_radius 200")
        );

        let bad_type = "{\"version\": 1, \"theme\": \"blue\"}";
        let loaded = Loaded::from_text(Some(bad_type), "type.json");
        assert_eq!(loaded.settings, Settings::default());
        assert!(loaded.notice.expect("a notice").contains("damaged"));

        // No file at all is the defaults with no message.
        let missing = Loaded::from_text(None, "none.json");
        assert_eq!(missing, Loaded::default());
        assert!(missing.notice.is_none());
    }

    #[test]
    fn the_settings_file_saves_loads_and_replaces_atomically() {
        let dir = temp_dir("roundtrip");
        let path = dir.join(FILE_NAME);
        let mut settings = Settings::default();
        settings.theme = ThemeChoice::System;
        settings.density = tokens::Density::Comfortable;
        settings.toolbar_gap = Some(8.0);
        settings.corner_radius = Some(9);
        settings.accent = Some("#C9353F".to_string());
        settings.font_scale = Some(1.2);
        save_file(&path, &settings).expect("save");
        assert_eq!(
            load_file(&path),
            Loaded {
                settings: settings.clone(),
                notice: None
            }
        );
        // Saving again replaces the file and leaves no temp file behind.
        settings.row_height = Some(31.0);
        save_file(&path, &settings).expect("second save");
        assert_eq!(load_file(&path).settings.row_height, Some(31.0));
        assert!(!path.with_extension("json.tmp").exists());

        // A damaged file on disk falls back to defaults with a clear notice.
        std::fs::write(&path, "{oops").expect("damage");
        let loaded = load_file(&path);
        assert_eq!(loaded.settings, Settings::default());
        let notice = loaded.notice.expect("notice");
        assert!(notice.contains(&path.display().to_string()), "{notice}");
        assert!(notice.contains("defaults loaded"), "{notice}");

        // A missing file is the defaults without a notice.
        std::fs::remove_file(&path).expect("remove");
        assert_eq!(load_file(&path), Loaded::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn colour_helpers_round_trip() {
        assert_eq!(default_accent_rgb(), [0x5C, 0x5C, 0xE0]);
        assert_eq!(hex_rgb(default_accent_rgb()), "#5C5CE0");
        assert_eq!(parse_hex_rgb("#5c5ce0"), Some([0x5C, 0x5C, 0xE0]));
        assert_eq!(parse_hex_rgb("5C5CE0"), Some([0x5C, 0x5C, 0xE0]));
        assert_eq!(parse_hex_rgb("#FFF"), None);
        assert_eq!(parse_hex_rgb("#GGGGGG"), None);
        let rgb = [0x2E, 0x8B, 0x57];
        assert_eq!(rgb_from_f32(rgb_to_f32(rgb)), rgb);
    }
}
