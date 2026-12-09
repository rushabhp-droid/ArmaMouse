//! Local ArmaMouse workspaces. The installer defines the [Drive1] DPI ranges,
//! hardware button count and profile choices. The on-disk format is ours.
pub use crate::sensor::valid_dpi;
use crate::sensor::{DEBOUNCE_MAX_INDEX, report_rate_for_hz};
use crate::transport;
use serde::{Deserialize, Serialize};
use std::env;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LiftOff {
    #[serde(rename = "0.7mm")]
    Low,
    #[serde(rename = "1mm")]
    Medium,
    #[serde(rename = "2mm")]
    High,
}

impl LiftOff {
    pub const ALL: [Self; 3] = [Self::Low, Self::Medium, Self::High];

    /// Flash byte written at address `0x0a` (`3 = 0.7 mm`, `1 = 1 mm`, `2 = 2 mm`).
    pub const fn flash_value(self) -> u8 {
        match self {
            Self::Low => 3,
            Self::Medium => 1,
            Self::High => 2,
        }
    }

    /// Parses the raw flash `silenceHeight` byte from address `0x0a`.
    pub const fn from_flash_value(value: u8) -> Option<Self> {
        match value {
            3 => Some(Self::Low),
            1 => Some(Self::Medium),
            2 => Some(Self::High),
            _ => None,
        }
    }
}

impl fmt::Display for LiftOff {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Low => "0.7 mm",
            Self::Medium => "1 mm",
            Self::High => "2 mm",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ButtonAction {
    Original,
    LeftClick,
    RightClick,
    WheelClick,
    Back,
    Forward,
    ScrollUp,
    ScrollDown,
    DpiCycle,
    DpiUp,
    DpiDown,
    PlayPause,
    Mute,
    VolumeUp,
    VolumeDown,
    Disabled,
}

/// Hardware button mapping entry stored at flash `0x60 + button * 4`
/// plus an optional HID consumer usage stored at `0x100 + button * 0x20`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyBinding {
    pub key_type: u8,
    pub param1: u8,
    pub param2: u8,
    pub media_usage: Option<u16>,
}

/// Encodes a 2-event press+release Consumer Control shortcut slot (`0x100 + button * 0x20`).
pub fn encode_shortcut_consumer_usage(usage: u16) -> [u8; 8] {
    let [lo, hi] = usage.to_le_bytes();
    let payload = [0x02, 0x82, lo, hi, 0x42, lo, hi];
    let csum = transport::checksum(&payload);
    [
        payload[0], payload[1], payload[2], payload[3], payload[4], payload[5], payload[6], csum,
    ]
}

/// Decodes a verified Consumer Control usage from a `ShortCutKey` flash slot (`0x100 + button * 0x20`).
pub fn decode_shortcut_consumer_usage(slot: &[u8]) -> Option<u16> {
    let count = *slot.first()?;
    if !(2..=6).contains(&count) {
        return None;
    }
    let body_len = 1 + usize::from(count) * 3;
    let expected_csum = *slot.get(body_len)?;
    if transport::checksum(slot.get(..body_len)?) != expected_csum {
        return None;
    }
    let first = slot.get(1..4)?;
    if first[0] & 0x0f != 0x02 {
        return None;
    }
    Some(u16::from_le_bytes([first[1], first[2]]))
}

impl ButtonAction {
    pub const ALL: [Self; 16] = [
        Self::Original,
        Self::LeftClick,
        Self::RightClick,
        Self::WheelClick,
        Self::Back,
        Self::Forward,
        Self::ScrollUp,
        Self::ScrollDown,
        Self::DpiCycle,
        Self::DpiUp,
        Self::DpiDown,
        Self::PlayPause,
        Self::Mute,
        Self::VolumeUp,
        Self::VolumeDown,
        Self::Disabled,
    ];

    /// Converts a UI [`ButtonAction`] into the flash `KeyFunMap` + optional media usage.
    /// Returns `None` for [`ButtonAction::Original`] so existing firmware bindings stay untouched.
    pub const fn to_hardware_binding(self) -> Option<KeyBinding> {
        let kb = match self {
            Self::Original => return None,
            Self::LeftClick => KeyBinding {
                key_type: 0x01,
                param1: 0x01,
                param2: 0x00,
                media_usage: None,
            },
            Self::RightClick => KeyBinding {
                key_type: 0x01,
                param1: 0x02,
                param2: 0x00,
                media_usage: None,
            },
            Self::WheelClick => KeyBinding {
                key_type: 0x01,
                param1: 0x04,
                param2: 0x00,
                media_usage: None,
            },
            Self::Back => KeyBinding {
                key_type: 0x01,
                param1: 0x08,
                param2: 0x00,
                media_usage: None,
            },
            Self::Forward => KeyBinding {
                key_type: 0x01,
                param1: 0x10,
                param2: 0x00,
                media_usage: None,
            },
            Self::ScrollUp => KeyBinding {
                key_type: 0x0b,
                param1: 0x01,
                param2: 0x00,
                media_usage: None,
            },
            Self::ScrollDown => KeyBinding {
                key_type: 0x0b,
                param1: 0x02,
                param2: 0x00,
                media_usage: None,
            },
            Self::DpiCycle => KeyBinding {
                key_type: 0x02,
                param1: 0x01,
                param2: 0x00,
                media_usage: None,
            },
            Self::DpiUp => KeyBinding {
                key_type: 0x02,
                param1: 0x02,
                param2: 0x00,
                media_usage: None,
            },
            Self::DpiDown => KeyBinding {
                key_type: 0x02,
                param1: 0x03,
                param2: 0x00,
                media_usage: None,
            },
            Self::PlayPause => KeyBinding {
                key_type: 0x05,
                param1: 0x00,
                param2: 0x00,
                media_usage: Some(0x00cd),
            },
            Self::Mute => KeyBinding {
                key_type: 0x05,
                param1: 0x00,
                param2: 0x00,
                media_usage: Some(0x00e2),
            },
            Self::VolumeUp => KeyBinding {
                key_type: 0x05,
                param1: 0x00,
                param2: 0x00,
                media_usage: Some(0x00e9),
            },
            Self::VolumeDown => KeyBinding {
                key_type: 0x05,
                param1: 0x00,
                param2: 0x00,
                media_usage: Some(0x00ea),
            },
            Self::Disabled => KeyBinding {
                key_type: 0x00,
                param1: 0x00,
                param2: 0x00,
                media_usage: None,
            },
        };
        Some(kb)
    }

    /// Maps verified hardware `KeyFunMap` + optional shortcut usage back to [`ButtonAction`].
    pub const fn from_hardware_binding(
        key_type: u8,
        param1: u8,
        _param2: u8,
        media_usage: Option<u16>,
    ) -> Self {
        match (key_type, param1, media_usage) {
            (0x00, 0x00, _) => Self::Disabled,
            (0x01, 0x01, _) => Self::LeftClick,
            (0x01, 0x02, _) => Self::RightClick,
            (0x01, 0x04, _) => Self::WheelClick,
            (0x01, 0x08, _) => Self::Back,
            (0x01, 0x10, _) => Self::Forward,
            (0x02, 0x01, _) => Self::DpiCycle,
            (0x02, 0x02, _) => Self::DpiUp,
            (0x02, 0x03, _) => Self::DpiDown,
            (0x0b, 0x01, _) => Self::ScrollUp,
            (0x0b, 0x02, _) => Self::ScrollDown,
            (0x05, _, Some(0x00cd)) => Self::PlayPause,
            (0x05, _, Some(0x00e2)) => Self::Mute,
            (0x05, _, Some(0x00e9)) => Self::VolumeUp,
            (0x05, _, Some(0x00ea)) => Self::VolumeDown,
            _ => Self::Original,
        }
    }
}

impl fmt::Display for ButtonAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Original => "Original assignment",
            Self::LeftClick => "Left click",
            Self::RightClick => "Right click",
            Self::WheelClick => "Wheel click",
            Self::Back => "Back",
            Self::Forward => "Forward",
            Self::ScrollUp => "Scroll up",
            Self::ScrollDown => "Scroll down",
            Self::DpiCycle => "Cycle DPI",
            Self::DpiUp => "Increase DPI",
            Self::DpiDown => "Decrease DPI",
            Self::PlayPause => "Play / pause",
            Self::Mute => "Mute",
            Self::VolumeUp => "Volume up",
            Self::VolumeDown => "Volume down",
            Self::Disabled => "Disabled",
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub rate_hz: Option<u16>,
    pub dpi: [u16; 6],
    #[serde(default)]
    pub active_stage: Option<usize>,
    pub lift_off: Option<LiftOff>,
    #[serde(default)]
    pub debounce: Option<u8>,
    pub motion_sync: Option<bool>,
    pub angle_snapping: Option<bool>,
    pub ripple_control: Option<bool>,
    pub buttons: [ButtonAction; 6],
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            rate_hz: None,
            dpi: [800, 1200, 2400, 10000, 16000, 26000],
            active_stage: None,
            lift_off: None,
            debounce: None,
            motion_sync: None,
            angle_snapping: None,
            ripple_control: None,
            buttons: [ButtonAction::Original; 6],
        }
    }
}

fn retains_left_click(buttons: &[ButtonAction; 6]) -> bool {
    // KeyParam1 and KeyParam6 each contain the stock left-click action 01 01 00.
    buttons.iter().enumerate().any(|(index, action)| {
        *action == ButtonAction::LeftClick
            || (*action == ButtonAction::Original && matches!(index, 0 | 5))
    })
}

impl Profile {
    /// Returns a competitive low-latency, maximum-performance profile for the PAW3395 sensor
    /// using the maximum `8000 Hz` polling rate.
    pub fn gaming_low_latency() -> Self {
        Self::gaming_low_latency_with_rate(8000).expect("8000 Hz is a supported polling rate")
    }

    /// Returns a competitive low-latency, maximum-performance profile for the PAW3395 sensor
    /// with a customizable supported polling rate (`rate_hz`): level-0 debounce, `0.7 mm` LOD,
    /// `1600 DPI` active stage, and motion sync / angle snapping / ripple control disabled.
    pub fn gaming_low_latency_with_rate(rate_hz: u16) -> Result<Self, String> {
        if report_rate_for_hz(rate_hz).is_none() {
            return Err(format!("Unsupported polling rate: {rate_hz} Hz."));
        }
        Ok(Self {
            rate_hz: Some(rate_hz),
            dpi: [800, 1600, 3200, 6400, 16000, 26000],
            active_stage: Some(1),
            lift_off: Some(LiftOff::Low),
            debounce: Some(0),
            motion_sync: Some(false),
            angle_snapping: Some(false),
            ripple_control: Some(false),
            buttons: [
                ButtonAction::LeftClick,
                ButtonAction::RightClick,
                ButtonAction::WheelClick,
                ButtonAction::Back,
                ButtonAction::Forward,
                ButtonAction::DpiCycle,
            ],
        })
    }

    /// Returns `true` when this profile matches the low-latency gaming preset for any valid rate.
    pub fn is_gaming_low_latency(&self) -> bool {
        self.rate_hz
            .and_then(report_rate_for_hz)
            .and_then(|rate| Self::gaming_low_latency_with_rate(rate.hz).ok())
            .is_some_and(|preset| *self == preset)
    }

    pub fn set_dpi(&mut self, index: usize, value: u16) -> Result<(), String> {
        if !valid_dpi(value) {
            return Err(
                "Use 50–26000 DPI in steps of 50 or 26100–32000 DPI in steps of 100.".into(),
            );
        }
        *self.dpi.get_mut(index).ok_or("Unknown DPI stage.")? = value;
        Ok(())
    }

    pub fn set_debounce(&mut self, value: Option<u8>) -> Result<(), String> {
        if value.is_some_and(|v| v > DEBOUNCE_MAX_INDEX) {
            return Err(format!(
                "Debounce setting must be between 0 and {DEBOUNCE_MAX_INDEX}."
            ));
        }
        self.debounce = value;
        Ok(())
    }

    pub fn set_active_stage(&mut self, stage: Option<usize>) -> Result<(), String> {
        if stage.is_some_and(|s| s >= self.dpi.len()) {
            return Err("Active DPI stage is out of range.".into());
        }
        self.active_stage = stage;
        Ok(())
    }

    pub fn bind(&mut self, index: usize, action: ButtonAction) -> Result<(), String> {
        let mut buttons = self.buttons;
        *buttons.get_mut(index).ok_or("Unknown mouse button.")? = action;
        if !retains_left_click(&buttons) {
            return Err("Keep at least one button assigned to left click.".into());
        }
        self.buttons = buttons;
        Ok(())
    }

    fn validate(&self) -> io::Result<()> {
        if self
            .rate_hz
            .is_some_and(|hz| report_rate_for_hz(hz).is_none())
        {
            return Err(invalid("Unsupported polling rate."));
        }
        if !self.dpi.iter().copied().all(valid_dpi) {
            return Err(invalid("Profile contains an invalid DPI stage."));
        }
        if self.active_stage.is_some_and(|s| s >= self.dpi.len()) {
            return Err(invalid("Profile active DPI stage is out of range."));
        }
        if self.debounce.is_some_and(|v| v > DEBOUNCE_MAX_INDEX) {
            return Err(invalid("Profile contains an invalid debounce setting."));
        }
        if !retains_left_click(&self.buttons) {
            return Err(invalid("Profile must retain a left-click assignment."));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Workspace {
    pub active: usize,
    pub profiles: [Profile; 4],
    #[serde(default = "Profile::gaming_low_latency")]
    pub gaming_preset: Profile,
    #[serde(default)]
    pub gaming_active: bool,
}

impl Default for Workspace {
    fn default() -> Self {
        Self {
            active: 0,
            profiles: Default::default(),
            gaming_preset: Profile::gaming_low_latency(),
            gaming_active: false,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkspaceFile {
    version: u32,
    workspace: Workspace,
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

impl Workspace {
    fn validate(&self) -> io::Result<()> {
        if self.active >= self.profiles.len() {
            return Err(invalid("Active profile index is out of range."));
        }
        self.profiles.iter().try_for_each(Profile::validate)?;
        self.gaming_preset.validate()
    }

    pub fn load(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        // Bound the entire document, including trailing whitespace.
        let mut bytes = Vec::new();
        file.take(65537).read_to_end(&mut bytes)?;
        if bytes.len() > 65536 {
            return Err(invalid("Workspace exceeds the 64 KiB size limit."));
        }
        let saved: WorkspaceFile =
            serde_json::from_slice(&bytes).map_err(|e| invalid(&e.to_string()))?;
        if saved.version != 1 {
            return Err(invalid("Unrecognized ArmaMouse workspace version."));
        }
        saved.workspace.validate()?;
        Ok(saved.workspace)
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        self.validate()?;
        let dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        fs::create_dir_all(dir)?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer_pretty(
            tmp.as_file_mut(),
            &WorkspaceFile {
                version: 1,
                workspace: self.clone(),
            },
        )?;
        tmp.write_all(b"\n")?;
        tmp.as_file().sync_all()?;
        tmp.persist(path)?;
        Ok(())
    }
}

pub fn storage_path() -> io::Result<PathBuf> {
    let absolute = |name| {
        env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    #[cfg(target_os = "windows")]
    let base = absolute("APPDATA");
    #[cfg(target_os = "macos")]
    let base = absolute("HOME").map(|p| p.join("Library/Application Support"));
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let base = absolute("XDG_CONFIG_HOME").or_else(|| absolute("HOME").map(|p| p.join(".config")));
    Ok(base
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "User configuration directory is unavailable.",
            )
        })?
        .join("ArmaMouse")
        .join("profiles.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpi_at_step_boundaries() {
        for value in [50, 25950, 26000, 26100, 32000] {
            assert!(valid_dpi(value));
        }
        for value in [0, 49, 51, 26001, 26050, 26150, 32001] {
            assert!(!valid_dpi(value));
        }
    }

    #[test]
    fn preserve_remaining_left_click() {
        let mut p = Profile::default();
        p.bind(0, ButtonAction::Back).unwrap();
        assert!(p.bind(5, ButtonAction::Mute).is_err());
        assert_eq!(p.buttons[5], ButtonAction::Original);
        p.bind(2, ButtonAction::LeftClick).unwrap();
        p.bind(5, ButtonAction::Mute).unwrap();
    }

    #[test]
    fn atomic_roundtrip_preserves_last_valid_save() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config/profiles.json");
        let mut ws = Workspace::default();
        ws.save(&path).unwrap();
        ws.active = 2;
        ws.profiles[2].set_dpi(1, 26100).unwrap();
        ws.profiles[2].rate_hz = Some(500);
        ws.save(&path).unwrap();
        assert_eq!(Workspace::load(&path).unwrap(), ws);
        ws.profiles[0].rate_hz = Some(333);
        assert!(ws.save(&path).is_err());
        assert_eq!(Workspace::load(&path).unwrap().profiles[0].rate_hz, None);
    }

    #[test]
    fn rejects_invalid_and_future_workspace_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.json");
        let mut data = WorkspaceFile {
            version: 2,
            workspace: Workspace::default(),
        };
        fs::write(&path, serde_json::to_vec(&data).unwrap()).unwrap();
        assert!(Workspace::load(&path).is_err());
        data.version = 1;
        data.workspace.active = 4;
        fs::write(&path, serde_json::to_vec(&data).unwrap()).unwrap();
        assert!(Workspace::load(&path).is_err());
    }

    #[test]
    fn lift_off_and_button_bindings_roundtrip_hardware_values() {
        for lod in LiftOff::ALL {
            assert_eq!(LiftOff::from_flash_value(lod.flash_value()), Some(lod));
        }
        assert_eq!(LiftOff::from_flash_value(0), None);

        for action in ButtonAction::ALL {
            if let Some(kb) = action.to_hardware_binding() {
                if let Some(usage) = kb.media_usage {
                    let encoded = encode_shortcut_consumer_usage(usage);
                    let decoded = decode_shortcut_consumer_usage(&encoded);
                    assert_eq!(decoded, Some(usage));
                    assert_eq!(
                        ButtonAction::from_hardware_binding(
                            kb.key_type,
                            kb.param1,
                            kb.param2,
                            decoded
                        ),
                        action
                    );
                } else {
                    assert_eq!(
                        ButtonAction::from_hardware_binding(
                            kb.key_type,
                            kb.param1,
                            kb.param2,
                            None
                        ),
                        action
                    );
                }
            }
        }
    }

    #[test]
    fn profile_accepts_legacy_json_without_new_optional_fields() {
        let legacy = r#"{
            "version": 1,
            "workspace": {
                "active": 0,
                "profiles": [
                    {
                        "rate_hz": 1000,
                        "dpi": [800, 1200, 2400, 10000, 16000, 26000],
                        "lift_off": "0.7mm",
                        "motion_sync": true,
                        "angle_snapping": false,
                        "ripple_control": true,
                        "buttons": ["original", "original", "original", "original", "original", "original"]
                    },
                    {
                        "rate_hz": null,
                        "dpi": [800, 1200, 2400, 10000, 16000, 26000],
                        "lift_off": null,
                        "motion_sync": null,
                        "angle_snapping": null,
                        "ripple_control": null,
                        "buttons": ["original", "original", "original", "original", "original", "original"]
                    },
                    {
                        "rate_hz": null,
                        "dpi": [800, 1200, 2400, 10000, 16000, 26000],
                        "lift_off": null,
                        "motion_sync": null,
                        "angle_snapping": null,
                        "ripple_control": null,
                        "buttons": ["original", "original", "original", "original", "original", "original"]
                    },
                    {
                        "rate_hz": null,
                        "dpi": [800, 1200, 2400, 10000, 16000, 26000],
                        "lift_off": null,
                        "motion_sync": null,
                        "angle_snapping": null,
                        "ripple_control": null,
                        "buttons": ["original", "original", "original", "original", "original", "original"]
                    }
                ]
            }
        }"#;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("legacy.json");
        fs::write(&path, legacy).unwrap();
        let loaded = Workspace::load(&path).unwrap();
        assert_eq!(loaded.profiles[0].active_stage, None);
        assert_eq!(loaded.profiles[0].debounce, None);
    }

    #[test]
    fn gaming_low_latency_preset_is_valid() {
        let preset = Profile::gaming_low_latency();
        assert!(preset.validate().is_ok());
        assert!(preset.is_gaming_low_latency());
        assert_eq!(preset.rate_hz, Some(8000));
        assert_eq!(preset.debounce, Some(0));
        assert_eq!(preset.lift_off, Some(LiftOff::Low));
        assert_eq!(preset.motion_sync, Some(false));
        assert_eq!(preset.angle_snapping, Some(false));
        assert_eq!(preset.ripple_control, Some(false));
        assert_eq!(preset.active_stage, Some(1));
        assert_eq!(preset.dpi[1], 1600);

        let custom = Profile::gaming_low_latency_with_rate(4000).unwrap();
        assert!(custom.validate().is_ok());
        assert!(custom.is_gaming_low_latency());
        assert_eq!(custom.rate_hz, Some(4000));
        assert!(Profile::gaming_low_latency_with_rate(333).is_err());

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gaming.json");
        let mut ws = Workspace {
            gaming_active: true,
            ..Workspace::default()
        };
        ws.gaming_preset.rate_hz = Some(1000);
        ws.gaming_preset.set_dpi(1, 1200).unwrap();
        ws.gaming_preset.lift_off = Some(LiftOff::Medium);
        ws.gaming_preset.set_debounce(Some(4)).unwrap();
        ws.gaming_preset.motion_sync = Some(true);
        ws.gaming_preset.angle_snapping = Some(true);
        ws.gaming_preset.ripple_control = Some(true);
        ws.gaming_preset.bind(3, ButtonAction::Mute).unwrap();
        ws.save(&path).unwrap();

        let reloaded = Workspace::load(&path).unwrap();
        assert_eq!(reloaded, ws);

        ws.gaming_preset.rate_hz = Some(333);
        assert!(ws.save(&path).is_err());
    }
}
