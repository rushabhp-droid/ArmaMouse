//! Background daemon loop that keeps mouse hardware synchronized with `config.toml` /
//! `profiles.json` and dispatches low-battery and profile-change desktop notifications.
use crate::config::{
    AppConfig, NotificationsSection, SYSTEM_CONFIG_PATH, SyncMode, user_config_path,
};
use crate::devices::{self, Device};
use crate::notify::{DesktopNotifier, Notification, Notifier, Urgency};
use crate::profile::{self, Profile, Workspace};
use crate::transport::{self, DeviceStatus};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BatteryAlertState {
    Armed,
    WarnedLow { last_sent: Instant },
    WarnedCritical { last_sent: Instant },
}

#[derive(Debug)]
pub struct SyncEngine {
    online: bool,
    connected_path: Option<PathBuf>,
    last_hardware_slot: Option<u8>,
    last_workspace: Option<Workspace>,
    pending_apply: bool,
    battery_alert: BatteryAlertState,
}

impl Default for SyncEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl SyncEngine {
    pub const fn new() -> Self {
        Self {
            online: false,
            connected_path: None,
            last_hardware_slot: None,
            last_workspace: None,
            pending_apply: false,
            battery_alert: BatteryAlertState::Armed,
        }
    }

    pub fn active_profile_parts(workspace: &Workspace) -> (&'static str, String, &Profile) {
        if workspace.gaming_active {
            (
                "Gaming Preset",
                "Gaming Preset".into(),
                &workspace.gaming_preset,
            )
        } else {
            let slot = workspace.active.min(workspace.profiles.len() - 1);
            (
                "Profile",
                format!("Profile {}", slot + 1),
                &workspace.profiles[slot],
            )
        }
    }

    pub fn describe_profile(name: &str, profile: &Profile) -> String {
        let rate = profile
            .rate_hz
            .map(|hz| format!("{hz} Hz"))
            .unwrap_or_else(|| "default rate".into());
        let stage = profile.active_stage.filter(|&s| s < 6).unwrap_or(0);
        let dpi = profile.dpi[stage];
        format!("{name} · {rate} · {dpi} DPI (Stage {})", stage + 1)
    }

    /// Evaluates battery telemetry and returns a desktop notification when crossing thresholds,
    /// enforcing hysteresis and cooldown so alerts do not spam repeatedly.
    pub fn evaluate_battery(
        &mut self,
        status: &DeviceStatus,
        cfg: &NotificationsSection,
        now: Instant,
    ) -> Option<Notification> {
        if !cfg.low_battery || !status.online {
            return None;
        }
        let pct = status.battery_percent?;
        if status.charging {
            self.battery_alert = BatteryAlertState::Armed;
            return None;
        }

        let cooldown = Duration::from_secs(cfg.low_battery_cooldown_secs);
        let cooldown_elapsed = |last_sent: Instant| {
            cfg.low_battery_cooldown_secs > 0 && now.duration_since(last_sent) >= cooldown
        };

        if pct <= cfg.critical_battery_threshold {
            let should_send = match self.battery_alert {
                BatteryAlertState::Armed | BatteryAlertState::WarnedLow { .. } => true,
                BatteryAlertState::WarnedCritical { last_sent } => cooldown_elapsed(last_sent),
            };
            if should_send {
                self.battery_alert = BatteryAlertState::WarnedCritical { last_sent: now };
                return Some(Notification {
                    urgency: Urgency::Critical,
                    summary: "Critical Battery — Kreo ARMA".into(),
                    body: format!("Mouse battery at {pct}%. Connect USB-C now to charge."),
                });
            }
            return None;
        }

        if pct <= cfg.low_battery_threshold {
            let should_send = match self.battery_alert {
                BatteryAlertState::Armed => true,
                BatteryAlertState::WarnedLow { last_sent } => cooldown_elapsed(last_sent),
                BatteryAlertState::WarnedCritical { .. } => false,
            };
            if should_send {
                self.battery_alert = BatteryAlertState::WarnedLow { last_sent: now };
                return Some(Notification {
                    urgency: Urgency::Normal,
                    summary: "Low Battery — Kreo ARMA".into(),
                    body: format!("Mouse battery at {pct}%. Connect USB-C to charge."),
                });
            }
            return None;
        }

        if pct >= cfg.low_battery_threshold.saturating_add(5) {
            self.battery_alert = BatteryAlertState::Armed;
        }
        None
    }

    /// Detects active profile changes between workspace states and produces an optional
    /// profile-change notification. Returns `true` when the active profile definition changed.
    pub fn observe_workspace(
        &mut self,
        workspace: &Workspace,
        notify_enabled: bool,
    ) -> (bool, Option<Notification>) {
        let Some(prev) = &self.last_workspace else {
            self.last_workspace = Some(workspace.clone());
            return (false, None);
        };

        let (_, prev_name, prev_prof) = Self::active_profile_parts(prev);
        let (_, curr_name, curr_prof) = Self::active_profile_parts(workspace);

        let selection_changed = prev.gaming_active != workspace.gaming_active
            || (!workspace.gaming_active && prev.active != workspace.active);
        let profile_changed = selection_changed || prev_prof != curr_prof;

        if !profile_changed {
            self.last_workspace = Some(workspace.clone());
            return (false, None);
        }

        let summary = if selection_changed {
            format!("Profile Switched — {curr_name}")
        } else {
            format!("Profile Updated — {curr_name}")
        };
        let body = if prev_name != curr_name {
            format!(
                "{prev_name} -> {}",
                Self::describe_profile(&curr_name, curr_prof)
            )
        } else {
            Self::describe_profile(&curr_name, curr_prof)
        };

        self.last_workspace = Some(workspace.clone());
        self.pending_apply = true;

        let notification = notify_enabled.then_some(Notification {
            urgency: Urgency::Normal,
            summary,
            body,
        });
        (true, notification)
    }

    /// Detects external onboard hardware slot changes reported by `read_status()`.
    pub fn observe_hardware_slot(&mut self, slot: Option<u8>, notify_enabled: bool) -> Option<u8> {
        let curr = slot.filter(|&s| s < 4);
        match (self.last_hardware_slot, curr) {
            (None, Some(s)) => {
                self.last_hardware_slot = Some(s);
                None
            }
            (Some(prev), Some(s)) if prev != s => {
                self.last_hardware_slot = Some(s);
                notify_enabled.then_some(s)
            }
            _ => None,
        }
    }
}

pub trait HardwareBackend {
    fn discover(&mut self) -> io::Result<Vec<Device>>;
    fn read_status(&mut self, device: &Device) -> io::Result<DeviceStatus>;
    fn read_profile(&mut self, device: &Device) -> io::Result<Profile>;
    fn apply_profile(&mut self, device: &Device, profile: &Profile) -> io::Result<()>;
    fn set_config_slot(&mut self, device: &Device, slot: u8) -> io::Result<()>;
}

struct LiveHardware;

impl HardwareBackend for LiveHardware {
    fn discover(&mut self) -> io::Result<Vec<Device>> {
        devices::discover()
    }
    fn read_status(&mut self, device: &Device) -> io::Result<DeviceStatus> {
        transport::read_status(device)
    }
    fn read_profile(&mut self, device: &Device) -> io::Result<Profile> {
        transport::read_profile(device)
    }
    fn apply_profile(&mut self, device: &Device, profile: &Profile) -> io::Result<()> {
        transport::apply_profile(device, profile)
    }
    fn set_config_slot(&mut self, device: &Device, slot: u8) -> io::Result<()> {
        transport::set_config_slot(device, slot)
    }
}

#[derive(Default, PartialEq, Eq)]
struct FileStamps {
    entries: Vec<(PathBuf, Option<SystemTime>, u64, u64)>,
}

impl FileStamps {
    fn capture(paths: &[PathBuf]) -> Self {
        let entries = paths
            .iter()
            .map(|p| {
                let mtime = fs::metadata(p).and_then(|m| m.modified()).ok();
                let (len, hash) = match fs::read(p) {
                    Ok(bytes) => {
                        let hash = bytes.iter().fold(0xcbf29ce484222325u64, |acc, &b| {
                            (acc ^ u64::from(b)).wrapping_mul(0x100000001b3)
                        });
                        (bytes.len() as u64, hash)
                    }
                    Err(_) => (0, 0),
                };
                (p.clone(), mtime, len, hash)
            })
            .collect();
        Self { entries }
    }
}

fn watched_paths(explicit_config: Option<&Path>, store_path: Option<&Path>) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(p) = explicit_config {
        paths.push(p.to_path_buf());
    } else if let Some(env_p) = std::env::var_os("ARMAMOUSE_CONFIG")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
    {
        paths.push(env_p);
    } else {
        paths.push(PathBuf::from(SYSTEM_CONFIG_PATH));
        if let Ok(user_p) = user_config_path() {
            paths.push(user_p);
        }
    }
    if let Some(store) = store_path {
        paths.push(store.to_path_buf());
    }
    paths
}

struct DaemonRuntime<'a> {
    explicit_config: Option<&'a Path>,
    engine: SyncEngine,
    config: AppConfig,
    workspace: Workspace,
    store_path: Option<PathBuf>,
    stamps: FileStamps,
}

impl<'a> DaemonRuntime<'a> {
    fn init(explicit_config: Option<&'a Path>, store_path: Option<PathBuf>) -> Self {
        let (config, workspace, _) = load_state(explicit_config, store_path.clone());
        let mut engine = SyncEngine::new();
        engine.observe_workspace(&workspace, false);
        let watched = watched_paths(explicit_config, store_path.as_deref());
        let stamps = FileStamps::capture(&watched);
        Self {
            explicit_config,
            engine,
            config,
            workspace,
            store_path,
            stamps,
        }
    }

    fn reload_if_changed(&mut self, notifier: &mut impl Notifier) {
        if !self.config.service.sync_on_config_change {
            return;
        }
        let watched = watched_paths(self.explicit_config, self.store_path.as_deref());
        let current_stamps = FileStamps::capture(&watched);
        if current_stamps != self.stamps {
            self.stamps = current_stamps;
            let (new_cfg, new_ws, _) = load_state(self.explicit_config, self.store_path.clone());
            self.config = new_cfg;
            self.workspace = new_ws;
            let (_, note) = self
                .engine
                .observe_workspace(&self.workspace, self.config.notifications.profile_change);
            if let Some(note) = note {
                send_notification(notifier, &note);
            }
        }
    }

    fn step(
        &mut self,
        hardware: &mut impl HardwareBackend,
        notifier: &mut impl Notifier,
        now: Instant,
    ) {
        self.reload_if_changed(notifier);

        let devices = match hardware.discover() {
            Ok(list) => list,
            Err(err) => {
                eprintln!("armamouse daemon: device scan failed: {err}");
                return;
            }
        };

        let preferred = self.config.app.preferred_connection;
        let selected = devices
            .iter()
            .find(|d| preferred.matches(d.connection))
            .or_else(|| devices.first())
            .cloned();

        let Some(device) = selected else {
            if self.engine.online && self.config.notifications.connection_change {
                send_notification(
                    notifier,
                    &Notification {
                        urgency: Urgency::Low,
                        summary: "Mouse Disconnected — Kreo ARMA".into(),
                        body: "No ARMA control interface detected.".into(),
                    },
                );
            }
            self.engine.online = false;
            self.engine.connected_path = None;
            return;
        };

        let status = match hardware.read_status(&device) {
            Ok(s) => s,
            Err(err) => {
                eprintln!(
                    "armamouse daemon: status read failed ({}): {err}",
                    device.path.display()
                );
                return;
            }
        };

        if !status.online {
            if self.engine.online && self.config.notifications.connection_change {
                send_notification(
                    notifier,
                    &Notification {
                        urgency: Urgency::Low,
                        summary: "Mouse Asleep — Kreo ARMA".into(),
                        body: format!("{} entered sleep mode.", device.connection),
                    },
                );
            }
            self.engine.online = false;
            return;
        }

        let was_offline =
            !self.engine.online || self.engine.connected_path.as_ref() != Some(&device.path);
        self.engine.online = true;
        self.engine.connected_path = Some(device.path.clone());

        if was_offline && self.config.notifications.connection_change {
            send_notification(
                notifier,
                &Notification {
                    urgency: Urgency::Low,
                    summary: "Mouse Connected — Kreo ARMA".into(),
                    body: format!("Connected via {}.", device.connection),
                },
            );
        }

        let switched_hw_slot = self.engine.observe_hardware_slot(
            status.hardware_slot,
            self.config.notifications.profile_change,
        );

        match self.config.service.sync_mode {
            SyncMode::Apply => {
                if was_offline || self.engine.pending_apply {
                    let hw_slot = self.config.app.hardware_slot.map(|s| s - 1);
                    if let Some(slot) = hw_slot
                        && let Err(err) = hardware.set_config_slot(&device, slot)
                    {
                        eprintln!("armamouse daemon: failed setting hardware slot: {err}");
                    } else {
                        if let Some(slot) = hw_slot {
                            self.engine.last_hardware_slot = Some(slot);
                        }
                        let (_, name, active_profile) =
                            SyncEngine::active_profile_parts(&self.workspace);
                        match hardware.apply_profile(&device, active_profile) {
                            Ok(()) => {
                                self.engine.pending_apply = false;
                                eprintln!(
                                    "armamouse daemon: synced {}",
                                    SyncEngine::describe_profile(&name, active_profile)
                                );
                            }
                            Err(err) => {
                                eprintln!("armamouse daemon: apply failed: {err}");
                            }
                        }
                    }
                } else if let Some(new_slot) = switched_hw_slot {
                    let detail = match hardware.read_profile(&device) {
                        Ok(hw_prof) => SyncEngine::describe_profile(
                            &format!("Hardware Slot {}", new_slot + 1),
                            &hw_prof,
                        ),
                        Err(_) => format!("Hardware Slot {} active", new_slot + 1),
                    };
                    send_notification(
                        notifier,
                        &Notification {
                            urgency: Urgency::Normal,
                            summary: format!("Hardware Slot {} Active", new_slot + 1),
                            body: detail,
                        },
                    );
                }
            }
            SyncMode::Read => {
                if was_offline || switched_hw_slot.is_some() {
                    match hardware.read_profile(&device) {
                        Ok(hw_prof) => {
                            let slot_label =
                                if let Some(slot) = status.hardware_slot.filter(|&s| s < 4) {
                                    let idx = usize::from(slot);
                                    self.workspace.gaming_active = false;
                                    self.workspace.active = idx;
                                    self.workspace.profiles[idx] = hw_prof.clone();
                                    format!("Hardware Slot {}", idx + 1)
                                } else if self.workspace.gaming_active {
                                    self.workspace.gaming_preset = hw_prof.clone();
                                    "Gaming Preset".into()
                                } else {
                                    let idx = self.workspace.active;
                                    self.workspace.profiles[idx] = hw_prof.clone();
                                    format!("Profile {}", idx + 1)
                                };
                            if self.config.app.save_local_changes
                                && let Some(path) = &self.store_path
                            {
                                if let Err(err) = self.workspace.save(path) {
                                    eprintln!("armamouse daemon: save failed: {err}");
                                } else {
                                    let watched = watched_paths(
                                        self.explicit_config,
                                        self.store_path.as_deref(),
                                    );
                                    self.stamps = FileStamps::capture(&watched);
                                }
                            }
                            self.engine.last_workspace = Some(self.workspace.clone());
                            if switched_hw_slot.is_some() {
                                send_notification(
                                    notifier,
                                    &Notification {
                                        urgency: Urgency::Normal,
                                        summary: format!("Profile Switched — {slot_label}"),
                                        body: SyncEngine::describe_profile(&slot_label, &hw_prof),
                                    },
                                );
                            }
                        }
                        Err(err) => eprintln!("armamouse daemon: read failed: {err}"),
                    }
                }
            }
        }

        if let Some(note) = self
            .engine
            .evaluate_battery(&status, &self.config.notifications, now)
        {
            send_notification(notifier, &note);
        }
    }
}

fn load_state(
    explicit_config: Option<&Path>,
    store_path: Option<PathBuf>,
) -> (AppConfig, Workspace, Option<PathBuf>) {
    let (config, err) = AppConfig::load(explicit_config);
    if let Some(err) = err {
        eprintln!("armamouse daemon: config warning: {err}");
    }
    let mut workspace = if config.app.save_local_changes {
        store_path
            .as_deref()
            .and_then(|p| match Workspace::load(p) {
                Ok(ws) => Some(ws),
                Err(e) if e.kind() == io::ErrorKind::NotFound => None,
                Err(e) => {
                    eprintln!("armamouse daemon: could not load {}: {e}", p.display());
                    None
                }
            })
            .unwrap_or_default()
    } else {
        Workspace::default()
    };
    if let Err(e) = config.apply_to_workspace(&mut workspace) {
        eprintln!("armamouse daemon: config apply warning: {e}");
    }
    (config, workspace, store_path)
}

fn send_notification(notifier: &mut impl Notifier, note: &Notification) {
    if let Err(err) = notifier.send(note) {
        eprintln!(
            "armamouse daemon: notification failed ({}): {err}",
            note.summary
        );
    }
}

pub fn run_daemon(explicit_config: Option<&Path>) -> Result<(), Box<dyn std::error::Error>> {
    let mut runtime = DaemonRuntime::init(explicit_config, profile::storage_path().ok());
    let mut hardware = LiveHardware;
    let mut notifier = DesktopNotifier;

    eprintln!(
        "armamouse daemon: started (poll={}s, mode={:?})",
        runtime.config.service.poll_interval_secs, runtime.config.service.sync_mode
    );

    loop {
        runtime.step(&mut hardware, &mut notifier, Instant::now());
        thread::sleep(Duration::from_secs(
            runtime.config.service.poll_interval_secs.max(1),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::Connection;

    #[derive(Default)]
    struct RecordingNotifier {
        sent: Vec<Notification>,
    }

    impl Notifier for RecordingNotifier {
        fn send(&mut self, notification: &Notification) -> io::Result<()> {
            self.sent.push(notification.clone());
            Ok(())
        }
    }

    struct MockHardware {
        devices: Vec<Device>,
        status: DeviceStatus,
        profile: Profile,
        applied: Vec<Profile>,
        slots_set: Vec<u8>,
    }

    impl HardwareBackend for MockHardware {
        fn discover(&mut self) -> io::Result<Vec<Device>> {
            Ok(self.devices.clone())
        }
        fn read_status(&mut self, _device: &Device) -> io::Result<DeviceStatus> {
            Ok(self.status.clone())
        }
        fn read_profile(&mut self, _device: &Device) -> io::Result<Profile> {
            Ok(self.profile.clone())
        }
        fn apply_profile(&mut self, _device: &Device, profile: &Profile) -> io::Result<()> {
            self.applied.push(profile.clone());
            Ok(())
        }
        fn set_config_slot(&mut self, _device: &Device, slot: u8) -> io::Result<()> {
            self.slots_set.push(slot);
            self.status.hardware_slot = Some(slot);
            Ok(())
        }
    }

    fn test_device() -> Device {
        Device {
            connection: Connection::Wireless,
            path: PathBuf::from("/dev/hidraw9"),
        }
    }

    #[test]
    fn battery_notifications_enforce_hysteresis_and_escalation() {
        let mut engine = SyncEngine::new();
        let cfg = NotificationsSection::default(); // low=20, crit=10, cooldown=900
        let t0 = Instant::now();

        let status = |pct: u8, charging: bool| DeviceStatus {
            online: true,
            battery_percent: Some(pct),
            charging,
            firmware_version: None,
            hardware_slot: Some(0),
        };

        assert!(
            engine
                .evaluate_battery(&status(50, false), &cfg, t0)
                .is_none()
        );

        let low = engine
            .evaluate_battery(&status(20, false), &cfg, t0)
            .unwrap();
        assert_eq!(low.urgency, Urgency::Normal);
        assert!(low.body.contains("20%"));

        // No duplicate spam inside cooldown or slight bounce to 21%.
        assert!(
            engine
                .evaluate_battery(&status(19, false), &cfg, t0 + Duration::from_secs(10))
                .is_none()
        );
        assert!(
            engine
                .evaluate_battery(&status(21, false), &cfg, t0 + Duration::from_secs(20))
                .is_none()
        );

        // Escalates immediately on critical threshold <= 10%.
        let crit = engine
            .evaluate_battery(&status(10, false), &cfg, t0 + Duration::from_secs(30))
            .unwrap();
        assert_eq!(crit.urgency, Urgency::Critical);
        assert!(crit.body.contains("10%"));

        // Charging re-arms notifications.
        assert!(
            engine
                .evaluate_battery(&status(10, true), &cfg, t0 + Duration::from_secs(40))
                .is_none()
        );
        let rearmed = engine
            .evaluate_battery(&status(10, false), &cfg, t0 + Duration::from_secs(50))
            .unwrap();
        assert_eq!(rearmed.urgency, Urgency::Critical);
    }

    #[test]
    fn daemon_syncs_config_on_connect_and_notifies_profile_and_battery_events() {
        let dir = tempfile::tempdir().unwrap();
        let cfg_path = dir.path().join("config.toml");
        fs::write(
            &cfg_path,
            "[app]\nactive_profile = \"gaming\"\nsave_local_changes = false\nhardware_slot = 2\n[gaming_preset]\nrate_hz = 1000\n",
        )
        .unwrap();

        let mut runtime = DaemonRuntime::init(Some(&cfg_path), None);
        let mut notifier = RecordingNotifier::default();
        let mut hw = MockHardware {
            devices: vec![test_device()],
            status: DeviceStatus {
                online: true,
                battery_percent: Some(15),
                charging: false,
                firmware_version: Some((1, 0x12)),
                hardware_slot: Some(0),
            },
            profile: Profile::default(),
            applied: vec![],
            slots_set: vec![],
        };

        let t0 = Instant::now();
        runtime.step(&mut hw, &mut notifier, t0);

        // Applied configured slot (2 -> index 1) and gaming preset, and sent low-battery alert.
        assert_eq!(hw.slots_set, vec![1]);
        assert_eq!(hw.applied.len(), 1);
        assert_eq!(hw.applied[0].rate_hz, Some(1000));
        assert_eq!(notifier.sent.len(), 1);
        assert_eq!(notifier.sent[0].urgency, Urgency::Normal);
        assert!(notifier.sent[0].summary.contains("Low Battery"));

        // Updating config.toml switches profile -> triggers profile-change notification & re-sync.
        fs::write(
            &cfg_path,
            "[app]\nactive_profile = \"1\"\nsave_local_changes = false\nhardware_slot = 2\n[profiles.1]\nrate_hz = 4000\n",
        )
        .unwrap();

        runtime.step(&mut hw, &mut notifier, t0 + Duration::from_secs(5));

        assert_eq!(hw.applied.len(), 2);
        assert_eq!(hw.applied[1].rate_hz, Some(4000));
        assert_eq!(notifier.sent.len(), 2);
        assert!(notifier.sent[1].summary.contains("Profile Switched"));
        assert!(notifier.sent[1].summary.contains("Profile 1"));
    }
}
