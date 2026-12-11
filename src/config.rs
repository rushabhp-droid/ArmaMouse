//! Declarative `config.toml` schema, layered loading (system `/etc` + XDG user),
//! validation, and application to workspace, window, theme, and macro state.
use crate::devices::Connection;
use crate::macros::{Command as MacroCommandVariant, Sequence, Step};
use crate::profile::{ButtonAction, LiftOff, Profile, Workspace};
use crate::sensor::{DEBOUNCE_MAX_INDEX, report_rate_for_hz, valid_dpi};
use iced::Color;
use serde::de::Deserializer;
use serde::{Deserialize, Serialize};
use std::env;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

const MAX_CONFIG_BYTES: u64 = 256 * 1024;
pub const SYSTEM_CONFIG_PATH: &str = "/etc/armamouse/config.toml";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartPage {
    #[default]
    Sensor,
    Buttons,
    Macros,
    Device,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PreferredConnection {
    #[default]
    Any,
    Wired,
    Wireless,
}

impl PreferredConnection {
    pub const fn matches(self, connection: Connection) -> bool {
        match self {
            Self::Any => true,
            Self::Wired => matches!(connection, Connection::Wired),
            Self::Wireless => matches!(connection, Connection::Wireless),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileTarget {
    Slot(usize),
    Gaming,
}

impl<'de> Deserialize<'de> for ProfileTarget {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = ProfileTarget;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a profile slot ('1'..'4' or integer 1..=4) or 'gaming'")
            }

            fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<Self::Value, E> {
                match v {
                    1..=4 => Ok(ProfileTarget::Slot((v - 1) as usize)),
                    _ => Err(E::custom(format!(
                        "active_profile must be 1..=4 or 'gaming', got {v}"
                    ))),
                }
            }

            fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Self::Value, E> {
                match v {
                    1..=4 => Ok(ProfileTarget::Slot((v - 1) as usize)),
                    _ => Err(E::custom(format!(
                        "active_profile must be 1..=4 or 'gaming', got {v}"
                    ))),
                }
            }

            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
                match v.trim().to_ascii_lowercase().as_str() {
                    "1" => Ok(ProfileTarget::Slot(0)),
                    "2" => Ok(ProfileTarget::Slot(1)),
                    "3" => Ok(ProfileTarget::Slot(2)),
                    "4" => Ok(ProfileTarget::Slot(3)),
                    "gaming" => Ok(ProfileTarget::Gaming),
                    _ => Err(E::custom(format!(
                        "active_profile must be '1'..'4' or 'gaming', got '{v}'"
                    ))),
                }
            }
        }
        deserializer.deserialize_any(Visitor)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AppSection {
    pub start_page: StartPage,
    pub active_profile: Option<ProfileTarget>,
    pub preferred_connection: PreferredConnection,
    pub auto_read_on_connect: bool,
    pub auto_apply_on_connect: bool,
    pub save_local_changes: bool,
    pub hardware_slot: Option<u8>,
}

impl Default for AppSection {
    fn default() -> Self {
        Self {
            start_page: StartPage::Sensor,
            active_profile: None,
            preferred_connection: PreferredConnection::Any,
            auto_read_on_connect: false,
            auto_apply_on_connect: false,
            save_local_changes: true,
            hardware_slot: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WindowSection {
    pub width: f32,
    pub height: f32,
    pub min_width: f32,
    pub min_height: f32,
    pub resizable: bool,
    pub decorations: bool,
}

impl Default for WindowSection {
    fn default() -> Self {
        Self {
            width: 1120.0,
            height: 760.0,
            min_width: 820.0,
            min_height: 580.0,
            resizable: true,
            decorations: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RgbaColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl RgbaColor {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub fn to_iced(self) -> Color {
        Color::from_rgba8(self.r, self.g, self.b, f32::from(self.a) / 255.0)
    }

    pub fn scaled(self, factor: f32) -> Color {
        let base = self.to_iced();
        Color {
            r: (base.r * factor).clamp(0.0, 1.0),
            g: (base.g * factor).clamp(0.0, 1.0),
            b: (base.b * factor).clamp(0.0, 1.0),
            a: base.a,
        }
    }

    pub fn mix(self, other: Self, weight_other: f32) -> Color {
        let a = self.to_iced();
        let b = other.to_iced();
        let t = weight_other.clamp(0.0, 1.0);
        Color {
            r: a.r + (b.r - a.r) * t,
            g: a.g + (b.g - a.g) * t,
            b: a.b + (b.b - a.b) * t,
            a: a.a + (b.a - a.a) * t,
        }
    }

    pub fn parse_hex(raw: &str) -> Result<Self, String> {
        let hex = raw.trim().strip_prefix('#').unwrap_or(raw.trim());
        let byte = |range: std::ops::Range<usize>| {
            u8::from_str_radix(&hex[range], 16)
                .map_err(|_| format!("Invalid hex color '{raw}': expected #RRGGBB or #RRGGBBAA."))
        };
        if !hex.is_ascii() {
            return Err(format!(
                "Invalid hex color '{raw}': expected #RRGGBB or #RRGGBBAA."
            ));
        }
        match hex.len() {
            6 => Ok(Self {
                r: byte(0..2)?,
                g: byte(2..4)?,
                b: byte(4..6)?,
                a: 255,
            }),
            8 => Ok(Self {
                r: byte(0..2)?,
                g: byte(2..4)?,
                b: byte(4..6)?,
                a: byte(6..8)?,
            }),
            _ => Err(format!(
                "Invalid hex color '{raw}': expected #RRGGBB or #RRGGBBAA."
            )),
        }
    }
}

impl<'de> Deserialize<'de> for RgbaColor {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Self::parse_hex(&raw).map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ThemePalette {
    pub background: RgbaColor,
    pub header: RgbaColor,
    pub card: RgbaColor,
    pub surface: RgbaColor,
    pub surface_hover: RgbaColor,
    pub primary_wash: RgbaColor,
    pub danger_wash: RgbaColor,
    pub border_subtle: RgbaColor,
    pub border_strong: RgbaColor,
    pub border_danger: RgbaColor,
    pub primary: RgbaColor,
    pub on_primary: RgbaColor,
    pub text: RgbaColor,
    pub text_muted: RgbaColor,
    pub success: RgbaColor,
    pub warning: RgbaColor,
    pub danger: RgbaColor,
}

impl Default for ThemePalette {
    fn default() -> Self {
        Self {
            background: RgbaColor::rgb(0x0f, 0x14, 0x1a),
            header: RgbaColor::rgb(0x0a, 0x0e, 0x15),
            card: RgbaColor::rgb(0x18, 0x1c, 0x23),
            surface: RgbaColor::rgb(0x1c, 0x20, 0x27),
            surface_hover: RgbaColor::rgb(0x26, 0x2a, 0x32),
            primary_wash: RgbaColor::rgb(0x16, 0x2b, 0x28),
            danger_wash: RgbaColor::rgb(0x3a, 0x18, 0x1d),
            border_subtle: RgbaColor::rgb(0x26, 0x2f, 0x3c),
            border_strong: RgbaColor::rgb(0x35, 0x41, 0x52),
            border_danger: RgbaColor::rgb(0x7c, 0x2d, 0x36),
            primary: RgbaColor::rgb(0x5c, 0xe0, 0xb8),
            on_primary: RgbaColor::rgb(0x00, 0x38, 0x2a),
            text: RgbaColor::rgb(0xdf, 0xe2, 0xec),
            text_muted: RgbaColor::rgb(0x8e, 0x9b, 0xae),
            success: RgbaColor::rgb(0x7b, 0xfd, 0xd3),
            warning: RgbaColor::rgb(0xff, 0xbd, 0x73),
            danger: RgbaColor::rgb(0xff, 0xb4, 0xab),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ButtonsMap {
    #[serde(alias = "button_1")]
    pub m1: Option<ButtonAction>,
    #[serde(alias = "button_2")]
    pub m2: Option<ButtonAction>,
    #[serde(alias = "button_3")]
    pub m3: Option<ButtonAction>,
    #[serde(alias = "button_4")]
    pub m4: Option<ButtonAction>,
    #[serde(alias = "button_5")]
    pub m5: Option<ButtonAction>,
    #[serde(alias = "button_6")]
    pub m6: Option<ButtonAction>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum ButtonsPatch {
    All([ButtonAction; 6]),
    Map(ButtonsMap),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProfilePatch {
    pub rate_hz: Option<u16>,
    pub dpi: Option<[u16; 6]>,
    pub active_stage: Option<u8>,
    pub lift_off: Option<LiftOff>,
    pub debounce: Option<u8>,
    pub motion_sync: Option<bool>,
    pub angle_snapping: Option<bool>,
    pub ripple_control: Option<bool>,
    pub buttons: Option<ButtonsPatch>,
}

impl ProfilePatch {
    pub fn validate(&self) -> Result<(), String> {
        if let Some(hz) = self.rate_hz
            && report_rate_for_hz(hz).is_none()
        {
            return Err(format!(
                "Unsupported polling rate {hz} Hz. Use 125, 250, 500, 1000, 2000, 4000, or 8000."
            ));
        }
        if let Some(dpi) = self.dpi
            && let Some(bad) = dpi.into_iter().find(|&d| !valid_dpi(d))
        {
            return Err(format!(
                "Invalid DPI {bad}. Use 50–26000 in steps of 50 or 26100–32000 in steps of 100."
            ));
        }
        if let Some(stage) = self.active_stage
            && !(1..=6).contains(&stage)
        {
            return Err(format!(
                "Invalid active_stage {stage}. Expected stage 1..=6."
            ));
        }
        if let Some(debounce) = self.debounce
            && debounce > DEBOUNCE_MAX_INDEX
        {
            return Err(format!(
                "Invalid debounce {debounce}. Must be between 0 and {DEBOUNCE_MAX_INDEX}."
            ));
        }
        Ok(())
    }

    pub fn apply_to(&self, target: &mut Profile) -> Result<(), String> {
        self.validate()?;
        let mut next = target.clone();
        if let Some(hz) = self.rate_hz {
            next.rate_hz = Some(hz);
        }
        if let Some(dpi) = self.dpi {
            for (index, value) in dpi.into_iter().enumerate() {
                next.set_dpi(index, value)?;
            }
        }
        if let Some(stage) = self.active_stage {
            next.set_active_stage(Some(usize::from(stage - 1)))?;
        }
        if let Some(lift_off) = self.lift_off {
            next.lift_off = Some(lift_off);
        }
        if let Some(debounce) = self.debounce {
            next.set_debounce(Some(debounce))?;
        }
        if let Some(motion_sync) = self.motion_sync {
            next.motion_sync = Some(motion_sync);
        }
        if let Some(angle_snapping) = self.angle_snapping {
            next.angle_snapping = Some(angle_snapping);
        }
        if let Some(ripple_control) = self.ripple_control {
            next.ripple_control = Some(ripple_control);
        }
        if let Some(buttons) = &self.buttons {
            match buttons {
                ButtonsPatch::All(all) => {
                    next.buttons = *all;
                    // Validate left-click invariant via Profile::bind check on slot 0.
                    next.bind(0, all[0])?;
                }
                ButtonsPatch::Map(map) => {
                    let updates = [
                        (0, map.m1),
                        (1, map.m2),
                        (2, map.m3),
                        (3, map.m4),
                        (4, map.m5),
                        (5, map.m6),
                    ];
                    let mut candidate = next.buttons;
                    for (idx, action) in updates {
                        if let Some(a) = action {
                            candidate[idx] = a;
                        }
                    }
                    next.buttons = candidate;
                    next.bind(0, candidate[0])?;
                }
            }
        }
        *target = next;
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProfilesSection {
    #[serde(rename = "1")]
    pub slot_1: Option<ProfilePatch>,
    #[serde(rename = "2")]
    pub slot_2: Option<ProfilePatch>,
    #[serde(rename = "3")]
    pub slot_3: Option<ProfilePatch>,
    #[serde(rename = "4")]
    pub slot_4: Option<ProfilePatch>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigMacroCommand {
    Press,
    Release,
    LeftClick,
    RightClick,
    MiddleClick,
    Forward,
    Backward,
    Delay,
}

impl From<ConfigMacroCommand> for MacroCommandVariant {
    fn from(value: ConfigMacroCommand) -> Self {
        match value {
            ConfigMacroCommand::Press => Self::Press,
            ConfigMacroCommand::Release => Self::Release,
            ConfigMacroCommand::LeftClick => Self::LeftClick,
            ConfigMacroCommand::RightClick => Self::RightClick,
            ConfigMacroCommand::MiddleClick => Self::MiddleClick,
            ConfigMacroCommand::Forward => Self::Forward,
            ConfigMacroCommand::Backward => Self::Backward,
            ConfigMacroCommand::Delay => Self::Delay,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MacroStepConfig {
    pub command: ConfigMacroCommand,
    #[serde(default)]
    pub argument: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MacroSequenceConfig {
    pub name: String,
    #[serde(default)]
    pub steps: Vec<MacroStepConfig>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MacrosSection {
    pub overwrite_existing: bool,
    pub sequences: Vec<MacroSequenceConfig>,
}

impl Default for MacrosSection {
    fn default() -> Self {
        Self {
            overwrite_existing: true,
            sequences: vec![],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncMode {
    #[default]
    Apply,
    Read,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ServiceSection {
    pub poll_interval_secs: u64,
    pub sync_mode: SyncMode,
    pub sync_on_config_change: bool,
}

impl Default for ServiceSection {
    fn default() -> Self {
        Self {
            poll_interval_secs: 5,
            sync_mode: SyncMode::Apply,
            sync_on_config_change: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NotificationsSection {
    pub low_battery: bool,
    pub low_battery_threshold: u8,
    pub critical_battery_threshold: u8,
    pub low_battery_cooldown_secs: u64,
    pub profile_change: bool,
    pub connection_change: bool,
}

impl Default for NotificationsSection {
    fn default() -> Self {
        Self {
            low_battery: true,
            low_battery_threshold: 20,
            critical_battery_threshold: 10,
            low_battery_cooldown_secs: 900,
            profile_change: true,
            connection_change: false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AppConfig {
    pub app: AppSection,
    pub window: WindowSection,
    pub theme: ThemePalette,
    pub profiles: ProfilesSection,
    pub gaming_preset: ProfilePatch,
    pub macros: MacrosSection,
    pub service: ServiceSection,
    pub notifications: NotificationsSection,
}

impl AppConfig {
    pub fn validate(&self) -> Result<(), String> {
        if self
            .app
            .hardware_slot
            .is_some_and(|slot| !(1..=4).contains(&slot))
        {
            return Err("app.hardware_slot must be between 1 and 4.".into());
        }
        if !self.window.width.is_finite()
            || !self.window.height.is_finite()
            || !self.window.min_width.is_finite()
            || !self.window.min_height.is_finite()
            || self.window.min_width < 400.0
            || self.window.min_height < 300.0
            || self.window.width < self.window.min_width
            || self.window.height < self.window.min_height
        {
            return Err(
                "Invalid window dimensions: require finite sizes >= min_width (400) / min_height (300)."
                    .into(),
            );
        }

        if self.service.poll_interval_secs == 0 {
            return Err("service.poll_interval_secs must be at least 1.".into());
        }
        if !(1..=99).contains(&self.notifications.low_battery_threshold) {
            return Err("notifications.low_battery_threshold must be between 1 and 99.".into());
        }
        if !(1..=self.notifications.low_battery_threshold)
            .contains(&self.notifications.critical_battery_threshold)
        {
            return Err(
                "notifications.critical_battery_threshold must be between 1 and low_battery_threshold."
                    .into(),
            );
        }

        let mut test_ws = Workspace::default();
        self.apply_to_workspace(&mut test_ws)?;
        self.validated_macro_sequences()?;
        Ok(())
    }

    pub fn apply_to_workspace(&self, workspace: &mut Workspace) -> Result<(), String> {
        let slots = [
            &self.profiles.slot_1,
            &self.profiles.slot_2,
            &self.profiles.slot_3,
            &self.profiles.slot_4,
        ];
        for (index, maybe_patch) in slots.into_iter().enumerate() {
            if let Some(patch) = maybe_patch {
                patch
                    .apply_to(&mut workspace.profiles[index])
                    .map_err(|e| format!("profiles.{}: {e}", index + 1))?;
            }
        }
        self.gaming_preset
            .apply_to(&mut workspace.gaming_preset)
            .map_err(|e| format!("gaming_preset: {e}"))?;

        match self.app.active_profile {
            Some(ProfileTarget::Slot(index)) if index < workspace.profiles.len() => {
                workspace.active = index;
                workspace.gaming_active = false;
            }
            Some(ProfileTarget::Gaming) => {
                workspace.gaming_active = true;
            }
            Some(ProfileTarget::Slot(_)) => {
                return Err("app.active_profile slot index out of range.".into());
            }
            None => {}
        }
        Ok(())
    }

    pub fn validated_macro_sequences(&self) -> Result<Vec<Sequence>, String> {
        let mut names = std::collections::HashSet::new();
        let mut sequences = Vec::with_capacity(self.macros.sequences.len());
        for seq in &self.macros.sequences {
            let trimmed = seq.name.trim();
            if trimmed.is_empty() || !names.insert(trimmed.to_owned()) {
                return Err(format!(
                    "Macro sequence names must be unique and non-empty (got '{}').",
                    seq.name
                ));
            }
            let mut steps = Vec::with_capacity(seq.steps.len());
            for step in &seq.steps {
                steps.push(
                    Step::new(step.command.into(), &step.argument)
                        .map_err(|e| format!("Macro '{trimmed}': {e}"))?,
                );
            }
            sequences.push(Sequence {
                name: trimmed.to_owned(),
                steps,
            });
        }
        Ok(sequences)
    }

    pub fn from_toml_str(source: &str) -> Result<Self, String> {
        let cfg: Self = toml::from_str(source).map_err(|e| format!("Invalid config.toml: {e}"))?;
        cfg.validate()?;
        Ok(cfg)
    }

    /// Loads declarative settings from `--config` / `ARMAMOUSE_CONFIG`, or layers user
    /// `config.toml` over `/etc/armamouse/config.toml` when present.
    pub fn load(explicit_path: Option<&Path>) -> (Self, Option<String>) {
        let env_path = env::var_os("ARMAMOUSE_CONFIG")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        if let Some(path) = explicit_path.map(Path::to_path_buf).or(env_path) {
            return match read_toml_table(&path) {
                Ok(table) => match parse_merged_table(table) {
                    Ok(cfg) => (cfg, None),
                    Err(err) => (Self::default(), Some(format!("{} — {err}", path.display()))),
                },
                Err(err) => (
                    Self::default(),
                    Some(format!("Could not read {}: {err}", path.display())),
                ),
            };
        }

        let mut base = toml::map::Map::new();
        let mut loaded_any = false;
        let system_path = Path::new(SYSTEM_CONFIG_PATH);
        if system_path.exists() {
            match read_toml_table(system_path) {
                Ok(table) => {
                    merge_toml_tables(&mut base, table);
                    loaded_any = true;
                }
                Err(err) => {
                    return (
                        Self::default(),
                        Some(format!("Could not read {}: {err}", system_path.display())),
                    );
                }
            }
        }

        if let Ok(user_path) = user_config_path()
            && user_path.exists()
        {
            match read_toml_table(&user_path) {
                Ok(table) => {
                    merge_toml_tables(&mut base, table);
                    loaded_any = true;
                }
                Err(err) => {
                    return (
                        Self::default(),
                        Some(format!("Could not read {}: {err}", user_path.display())),
                    );
                }
            }
        }

        if !loaded_any {
            return (Self::default(), None);
        }

        match parse_merged_table(base) {
            Ok(cfg) => (cfg, None),
            Err(err) => (Self::default(), Some(err)),
        }
    }
}

pub fn user_config_path() -> io::Result<PathBuf> {
    Ok(crate::profile::storage_path()?
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Config directory unavailable."))?
        .join("config.toml"))
}

pub fn default_config_toml() -> &'static str {
    include_str!("../packaging/linux/config.example.toml")
}

fn read_toml_table(path: &Path) -> Result<toml::map::Map<String, toml::Value>, String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    file.take(MAX_CONFIG_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_CONFIG_BYTES {
        return Err("Config exceeds the 256 KiB size limit.".into());
    }
    let text = String::from_utf8(bytes).map_err(|e| format!("Config is not valid UTF-8: {e}"))?;
    let value: toml::Value =
        toml::from_str(&text).map_err(|e| format!("TOML syntax error: {e}"))?;
    value
        .as_table()
        .cloned()
        .ok_or_else(|| "Top-level config must be a TOML table.".into())
}

fn merge_toml_tables(
    base: &mut toml::map::Map<String, toml::Value>,
    overlay: toml::map::Map<String, toml::Value>,
) {
    for (key, value) in overlay {
        match (base.get_mut(&key), value) {
            (Some(toml::Value::Table(base_map)), toml::Value::Table(overlay_map)) => {
                merge_toml_tables(base_map, overlay_map);
            }
            (_, val) => {
                base.insert(key, val);
            }
        }
    }
}

fn parse_merged_table(table: toml::map::Map<String, toml::Value>) -> Result<AppConfig, String> {
    let cfg: AppConfig = toml::Value::Table(table)
        .try_into()
        .map_err(|e| format!("Invalid config setting: {e}"))?;
    cfg.validate()?;
    Ok(cfg)
}

pub fn ensure_parent_dir(path: &Path) -> io::Result<()> {
    if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(dir)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn example_config_parses_and_validates() {
        let cfg = AppConfig::from_toml_str(default_config_toml())
            .expect("bundled config.example.toml should parse cleanly");
        assert!(cfg.validate().is_ok());
    }

    #[test]
    fn full_example_config_parses_and_validates() {
        let cfg = AppConfig::from_toml_str(include_str!("../examples/config.toml"))
            .expect("examples/config.toml should parse cleanly");
        assert!(cfg.validate().is_ok());
        assert_eq!(cfg.app.active_profile, Some(ProfileTarget::Gaming));
        assert_eq!(cfg.app.hardware_slot, Some(1));
        assert!(cfg.profiles.slot_1.is_some());
        assert!(cfg.profiles.slot_2.is_some());
        assert!(cfg.profiles.slot_3.is_some());
        assert!(cfg.profiles.slot_4.is_some());
        assert_eq!(cfg.macros.sequences.len(), 2);
    }

    #[test]
    fn config_customizes_all_sections_and_applies_to_workspace() {
        let toml_src = r##"
            [app]
            start_page = "device"
            active_profile = "gaming"
            preferred_connection = "wireless"
            auto_read_on_connect = true
            auto_apply_on_connect = true
            save_local_changes = false
            hardware_slot = 3

            [window]
            width = 1280
            height = 800
            min_width = 900
            min_height = 600
            resizable = true
            decorations = false

            [theme]
            background = "#101218"
            primary = "#89b4fa"
            text = "#cdd6f4"

            [profiles.1]
            rate_hz = 1000
            dpi = [400, 800, 1600, 3200, 6400, 12800]
            active_stage = 2
            lift_off = "1mm"
            debounce = 4
            motion_sync = false
            angle_snapping = false
            ripple_control = false
            buttons = { m4 = "disabled", m6 = "mute" }

            [gaming_preset]
            rate_hz = 1000
            dpi = [800, 1600, 3200, 6400, 16000, 26000]
            active_stage = 2
            lift_off = "0.7mm"
            debounce = 0
            motion_sync = false
            angle_snapping = false
            ripple_control = false
            buttons = ["left_click", "right_click", "wheel_click", "back", "forward", "dpi_cycle"]

            [macros]
            overwrite_existing = true

            [[macros.sequences]]
            name = "QuickCopy"
            steps = [
              { command = "press", argument = "Control" },
              { command = "delay", argument = "15" },
              { command = "release", argument = "Control" }
            ]
        "##;

        let cfg = AppConfig::from_toml_str(toml_src).unwrap();
        assert_eq!(cfg.app.start_page, StartPage::Device);
        assert_eq!(cfg.app.active_profile, Some(ProfileTarget::Gaming));
        assert_eq!(cfg.app.preferred_connection, PreferredConnection::Wireless);
        assert_eq!(cfg.app.hardware_slot, Some(3));
        assert!(!cfg.app.save_local_changes);
        assert_eq!(cfg.window.width, 1280.0);
        assert!(!cfg.window.decorations);
        assert_eq!(cfg.theme.primary, RgbaColor::rgb(0x89, 0xb4, 0xfa));

        let mut ws = Workspace::default();
        cfg.apply_to_workspace(&mut ws).unwrap();
        assert!(ws.gaming_active);
        assert_eq!(ws.profiles[0].rate_hz, Some(1000));
        assert_eq!(ws.profiles[0].active_stage, Some(1));
        assert_eq!(ws.profiles[0].buttons[3], ButtonAction::Disabled);
        assert_eq!(ws.profiles[0].buttons[5], ButtonAction::Mute);
        assert_eq!(ws.gaming_preset.rate_hz, Some(1000));

        let seqs = cfg.validated_macro_sequences().unwrap();
        assert_eq!(seqs.len(), 1);
        assert_eq!(seqs[0].name, "QuickCopy");
        assert_eq!(seqs[0].steps.len(), 3);
    }

    #[test]
    fn config_rejects_invalid_values_and_supports_layering() {
        assert!(AppConfig::from_toml_str("[theme]\nprimary = 'red'").is_err());
        assert!(AppConfig::from_toml_str("[gaming_preset]\nactive_stage = 7").is_err());
        assert!(AppConfig::from_toml_str("[app]\nhardware_slot = 5").is_err());
        assert!(AppConfig::from_toml_str("[window]\nwidth = 100").is_err());
        assert!(AppConfig::from_toml_str("[service]\npoll_interval_secs = 0").is_err());
        assert!(AppConfig::from_toml_str("[notifications]\nlow_battery_threshold = 0").is_err());
        assert!(
            AppConfig::from_toml_str(
                "[notifications]\nlow_battery_threshold = 15\ncritical_battery_threshold = 20"
            )
            .is_err()
        );
        assert!(AppConfig::from_toml_str("[profiles.5]\nrate_hz = 1000").is_err());
        assert!(
            AppConfig::from_toml_str("[gaming_preset]\nbuttons = { m1 = 'disabled', m6 = 'mute' }")
                .is_err()
        );

        let mut base: toml::map::Map<String, toml::Value> = toml::from_str(
            "[theme]\nprimary = '#89b4fa'\nbackground = '#11111b'\n[gaming_preset]\nrate_hz = 1000",
        )
        .unwrap();
        let overlay: toml::map::Map<String, toml::Value> =
            toml::from_str("[theme]\nprimary = '#a6e3a1'\n[app]\nactive_profile = '1'").unwrap();
        merge_toml_tables(&mut base, overlay);
        let merged = parse_merged_table(base).unwrap();
        assert_eq!(merged.theme.primary, RgbaColor::rgb(0xa6, 0xe3, 0xa1));
        assert_eq!(merged.theme.background, RgbaColor::rgb(0x11, 0x11, 0x1b));
        assert_eq!(merged.gaming_preset.rate_hz, Some(1000));
        assert_eq!(merged.app.active_profile, Some(ProfileTarget::Slot(0)));
    }
}
