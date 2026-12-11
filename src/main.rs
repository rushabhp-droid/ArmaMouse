use armamouse::{config, devices, macros, profile, sensor, service, transport};
use config::{AppConfig, StartPage};
use devices::Device;
use iced::{Element, Size, Subscription, Task, Theme, theme};
use profile::{ButtonAction, LiftOff, Profile, Workspace};
use sensor::{DEBOUNCE_MAX_INDEX, REPORT_RATES, ReportRate, report_rate_for_hz};
use std::{io, path::PathBuf};
use transport::DeviceStatus;

mod views;

enum CliAction {
    RunGui,
    RunDaemon,
    ListDevices,
    PrintDefaultConfig,
    Help,
}

fn parse_cli() -> Result<(CliAction, Option<PathBuf>), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let mut action = CliAction::RunGui;
    let mut config_path = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--daemon" => action = CliAction::RunDaemon,
            "--devices" => action = CliAction::ListDevices,
            "--print-default-config" => action = CliAction::PrintDefaultConfig,
            "--help" | "-h" => action = CliAction::Help,
            "--config" => {
                let value = args.next().ok_or("Missing path after --config.")?;
                config_path = Some(PathBuf::from(value));
            }
            _ => return Err(format!("Unknown option '{arg}'. Use --help for usage.").into()),
        }
    }
    Ok((action, config_path))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (action, config_path) = parse_cli()?;
    match action {
        CliAction::RunDaemon => service::run_daemon(config_path.as_deref())?,
        CliAction::ListDevices => {
            let devices = devices::discover()?;
            if devices.is_empty() {
                println!("No ARMA control interface detected.");
            }
            for device in devices {
                println!("{device}");
            }
        }
        CliAction::PrintDefaultConfig => print!("{}", config::default_config_toml()),
        CliAction::Help => println!(
            "armamouse [--daemon] [--devices] [--config <path>] [--print-default-config]\nLaunch the desktop app, run the background sync & notification daemon, list interfaces, or print default config.toml."
        ),
        CliAction::RunGui => {
            let (config, config_error) = AppConfig::load(config_path.as_deref());
            let mut window_settings = iced::window::Settings {
                size: Size::new(config.window.width, config.window.height),
                min_size: Some(Size::new(config.window.min_width, config.window.min_height)),
                resizable: config.window.resizable,
                decorations: config.window.decorations,
                icon: iced::window::icon::from_file_data(
                    include_bytes!("../packaging/linux/armamouse.png"),
                    None,
                )
                .ok(),
                ..Default::default()
            };
            #[cfg(target_os = "linux")]
            {
                window_settings.platform_specific.application_id = "armamouse".into();
            }
            iced::application(
                move || Panel::boot(config.clone(), config_error.clone()),
                Panel::update,
                Panel::view,
            )
            .title("ArmaMouse")
            .theme(Panel::theme)
            .subscription(Panel::subscription)
            .window(window_settings)
            .run()?;
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Page {
    #[default]
    Sensor,
    Buttons,
    Macros,
    Device,
}

impl From<StartPage> for Page {
    fn from(value: StartPage) -> Self {
        match value {
            StartPage::Sensor => Self::Sensor,
            StartPage::Buttons => Self::Buttons,
            StartPage::Macros => Self::Macros,
            StartPage::Device => Self::Device,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Filter {
    MotionSync,
    AngleSnapping,
    RippleControl,
}

#[derive(Clone, Debug)]
pub(crate) enum Message {
    Page(Page),
    SwitchProfile(usize),
    SelectGamingPreset,
    ApplyGamingPreset,
    ResetGamingPreset,
    Rate(ReportRate),
    Stage(usize),
    ActiveStage(Option<usize>),
    DpiInput(String),
    CommitDpi,
    LiftOff(LiftOff),
    Debounce(Option<u8>),
    Filter(Filter, Option<bool>),
    Bind(usize, ButtonAction),
    Macro(macros::Message),
    Scan,
    Scanned(Result<Vec<Device>, String>),
    Device(Device),
    ReadMouse,
    MouseRead(Result<(Option<Profile>, DeviceStatus), String>),
    ApplyProfile,
    ProfileApplied(Result<DeviceStatus, String>),
    WriteRate,
    RateResult(Result<ReportRate, String>),
    DpiApplied(Result<(usize, u16), String>),
    HardwareSlot(u8),
    FactoryReset,
    CancelReset,
}

pub(crate) struct Panel {
    config: AppConfig,
    config_error: Option<String>,
    workspace: Workspace,
    store: Option<PathBuf>,
    save_error: Option<String>,
    edit_error: Option<String>,
    page: Page,
    stage: usize,
    dpi_input: String,
    macros: macros::MacroEditor,
    devices: Vec<Device>,
    device: Option<Device>,
    busy: bool,
    hardware_status: String,
    hardware_rate: Option<ReportRate>,
    device_status: Option<DeviceStatus>,
    confirm_reset: bool,
    initial_sync_done: bool,
}

impl Panel {
    fn boot(config: AppConfig, mut config_error: Option<String>) -> (Self, Task<Message>) {
        let (mut workspace, store, save_error) = if !config.app.save_local_changes {
            (Workspace::default(), None, None)
        } else {
            match profile::storage_path() {
                Ok(path) => match Workspace::load(&path) {
                    Ok(workspace) => (workspace, Some(path), None),
                    Err(err) if err.kind() == io::ErrorKind::NotFound => {
                        (Workspace::default(), Some(path), None)
                    }
                    Err(err) => (
                        Workspace::default(),
                        None,
                        Some(format!(
                            "Could not load {}. Changes are session only. {err}",
                            path.display()
                        )),
                    ),
                },
                Err(err) => (
                    Workspace::default(),
                    None,
                    Some(format!("Profile storage unavailable. {err}")),
                ),
            }
        };
        if config_error.is_none()
            && let Err(err) = config.apply_to_workspace(&mut workspace)
        {
            config_error = Some(err);
        }
        let active_profile = if workspace.gaming_active {
            &workspace.gaming_preset
        } else {
            &workspace.profiles[workspace.active]
        };
        let stage = active_profile.active_stage.filter(|&s| s < 6).unwrap_or(0);
        let dpi_input = active_profile.dpi[stage].to_string();
        let mut macro_editor = macros::MacroEditor::default();
        if !config.app.save_local_changes {
            macro_editor.disable_saving();
        }
        if let Ok(sequences) = config.validated_macro_sequences()
            && !sequences.is_empty()
        {
            macro_editor.merge_configured_sequences(sequences, config.macros.overwrite_existing);
        }
        let start_page = Page::from(config.app.start_page);
        let mut panel = Self {
            config,
            config_error,
            workspace,
            store,
            save_error,
            edit_error: None,
            page: start_page,
            stage,
            dpi_input,
            macros: macro_editor,
            devices: vec![],
            device: None,
            busy: false,
            hardware_status: String::new(),
            hardware_rate: None,
            device_status: None,
            confirm_reset: false,
            initial_sync_done: false,
        };
        let task = panel.update(Message::Scan);
        (panel, task)
    }

    fn subscription(&self) -> Subscription<Message> {
        if self.page == Page::Macros {
            self.macros.subscription().map(Message::Macro)
        } else {
            Subscription::none()
        }
    }

    fn profile(&self) -> &Profile {
        if self.workspace.gaming_active {
            &self.workspace.gaming_preset
        } else {
            &self.workspace.profiles[self.workspace.active]
        }
    }

    fn profile_mut(&mut self) -> &mut Profile {
        if self.workspace.gaming_active {
            &mut self.workspace.gaming_preset
        } else {
            &mut self.workspace.profiles[self.workspace.active]
        }
    }

    fn sync_input(&mut self) {
        self.dpi_input = self.profile().dpi[self.stage].to_string();
    }

    fn commit_pending_dpi(&mut self) -> bool {
        let stage = self.stage;
        let result = self
            .dpi_input
            .trim()
            .parse()
            .map_err(|_| "Enter a whole number for DPI.".to_string())
            .and_then(|value| self.profile_mut().set_dpi(stage, value));
        self.edit_error = result.err();
        if self.edit_error.is_none() {
            self.sync_input();
            self.save();
            true
        } else {
            false
        }
    }

    fn save(&mut self) {
        if let Some(path) = &self.store {
            self.save_error = self
                .workspace
                .save(path)
                .err()
                .map(|e| format!("Could not save profiles. {e}"));
        }
    }

    fn send_rate(&mut self, rate: ReportRate) -> Task<Message> {
        let Some(device) = self.device.clone() else {
            return Task::none();
        };
        if self.busy {
            return Task::none();
        }
        self.busy = true;
        self.confirm_reset = false;
        self.hardware_rate = None;
        self.hardware_status = format!("Applying {} Hz polling rate…", rate.hz);
        Task::perform(
            async move {
                transport::apply_rate(&device, rate)
                    .map_err(|e| format!("{} — {e}", device.path.display()))
            },
            Message::RateResult,
        )
    }

    fn send_dpi_stage(&mut self, stage: usize, dpi: u16) -> Task<Message> {
        let Some(device) = self.device.clone() else {
            return Task::none();
        };
        if self.busy {
            return Task::none();
        }
        self.busy = true;
        self.confirm_reset = false;
        self.hardware_status = format!("Applying Stage {} ({dpi} DPI)…", stage + 1);
        Task::perform(
            async move {
                transport::apply_dpi_stage(&device, stage, dpi)
                    .map(|()| (stage, dpi))
                    .map_err(|e| format!("{} — {e}", device.path.display()))
            },
            Message::DpiApplied,
        )
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Page(page) => {
                if self.page == Page::Macros && page != Page::Macros {
                    self.macros.stop_recording();
                }
                self.confirm_reset = false;
                self.page = page;
            }
            Message::SwitchProfile(index) if index < self.workspace.profiles.len() => {
                self.workspace.gaming_active = false;
                self.workspace.active = index;
                self.edit_error = None;
                self.stage = self.profile().active_stage.filter(|&s| s < 6).unwrap_or(0);
                self.sync_input();
                self.save();
            }
            Message::SelectGamingPreset => {
                self.workspace.gaming_active = true;
                self.edit_error = None;
                self.confirm_reset = false;
                self.stage = self.profile().active_stage.filter(|&s| s < 6).unwrap_or(0);
                self.sync_input();
                self.save();
            }
            Message::ApplyGamingPreset => {
                let preset = self.workspace.gaming_preset.clone();
                let active_stage = preset.active_stage.filter(|&s| s < 6).unwrap_or(0);
                self.workspace.gaming_active = false;
                self.workspace.profiles[self.workspace.active] = preset;
                self.stage = active_stage;
                self.edit_error = None;
                self.confirm_reset = false;
                self.sync_input();
                self.save();
                self.hardware_status = format!(
                    "Loaded Gaming Preset into Profile {}.{}",
                    self.workspace.active + 1,
                    if self.device.is_some() {
                        " Click Apply to Mouse to flash it."
                    } else {
                        ""
                    }
                );
            }
            Message::ResetGamingPreset => {
                let preset = Profile::gaming_low_latency();
                let active_stage = preset.active_stage.unwrap_or(0);
                self.workspace.gaming_preset = preset;
                if self.workspace.gaming_active {
                    self.stage = active_stage;
                    self.edit_error = None;
                    self.sync_input();
                }
                self.confirm_reset = false;
                self.save();
                self.hardware_status =
                    "Restored Gaming Preset to recommended low-latency defaults.".into();
            }
            Message::Rate(rate) => {
                self.profile_mut().rate_hz = Some(rate.hz);
                self.save();
                return self.send_rate(rate);
            }
            Message::Stage(index) if index < self.profile().dpi.len() => {
                self.stage = index;
                self.edit_error = self.profile_mut().set_active_stage(Some(index)).err();
                self.sync_input();
                self.save();
                let dpi = self.profile().dpi[index];
                return self.send_dpi_stage(index, dpi);
            }
            Message::ActiveStage(stage) => {
                self.edit_error = self.profile_mut().set_active_stage(stage).err();
                if self.edit_error.is_none() {
                    if let Some(index) = stage {
                        self.stage = index;
                        self.sync_input();
                    }
                    self.save();
                    if let Some(index) = stage {
                        let dpi = self.profile().dpi[index];
                        return self.send_dpi_stage(index, dpi);
                    }
                }
            }
            Message::DpiInput(value) => {
                self.dpi_input = value;
                self.edit_error = None;
            }
            Message::CommitDpi => {
                if self.commit_pending_dpi() {
                    let stage = self.stage;
                    let _ = self.profile_mut().set_active_stage(Some(stage));
                    self.save();
                    let dpi = self.profile().dpi[stage];
                    return self.send_dpi_stage(stage, dpi);
                }
            }
            Message::LiftOff(distance) => {
                self.profile_mut().lift_off = Some(distance);
                self.save();
            }
            Message::Debounce(value) => {
                self.edit_error = self
                    .profile_mut()
                    .set_debounce(value.map(|v| v.min(DEBOUNCE_MAX_INDEX)))
                    .err();
                if self.edit_error.is_none() {
                    self.save();
                }
            }
            Message::Filter(filter, value) => {
                let profile = self.profile_mut();
                let field = match filter {
                    Filter::MotionSync => &mut profile.motion_sync,
                    Filter::AngleSnapping => &mut profile.angle_snapping,
                    Filter::RippleControl => &mut profile.ripple_control,
                };
                *field = value;
                self.save();
            }
            Message::Bind(index, action) => {
                self.edit_error = self.profile_mut().bind(index, action).err();
                if self.edit_error.is_none() {
                    self.save();
                }
            }
            Message::Macro(message) => self.macros.update(message),
            Message::Scan if !self.busy => {
                self.busy = true;
                self.confirm_reset = false;
                self.hardware_status = "Scanning for ARMA interfaces…".into();
                return Task::perform(
                    async { devices::discover().map_err(|e| e.to_string()) },
                    Message::Scanned,
                );
            }
            Message::Scanned(result) => {
                self.busy = false;
                self.hardware_rate = None;
                self.device_status = None;
                match result {
                    Ok(devices) => {
                        let preferred = self.config.app.preferred_connection;
                        self.device = self
                            .device
                            .take()
                            .filter(|d| devices.contains(d))
                            .or_else(|| {
                                devices
                                    .iter()
                                    .find(|d| preferred.matches(d.connection))
                                    .cloned()
                            })
                            .or_else(|| devices.first().cloned());
                        self.devices = devices;
                        self.hardware_status = match self.device {
                            Some(_) => {
                                "Control interface detected. Click Read mouse or Apply to mouse.".into()
                            }
                            None => {
                                "No ARMA interface found. Connect the mouse or its receiver, then refresh.".into()
                            }
                        };
                        if !self.initial_sync_done {
                            self.initial_sync_done = true;
                            if let Some(device) = self.device.clone() {
                                let hw_slot = self.config.app.hardware_slot.map(|s| s - 1);
                                if self.config.app.auto_apply_on_connect {
                                    let profile = self.profile().clone();
                                    self.busy = true;
                                    self.hardware_status =
                                        "Auto-applying configured profile to mouse…".into();
                                    return Task::perform(
                                        async move {
                                            if let Some(slot) = hw_slot {
                                                transport::set_config_slot(&device, slot).map_err(
                                                    |e| format!("{} — {e}", device.path.display()),
                                                )?;
                                            }
                                            transport::apply_profile(&device, &profile).map_err(
                                                |e| format!("{} — {e}", device.path.display()),
                                            )?;
                                            transport::read_status(&device).map_err(|e| {
                                                format!("{} — {e}", device.path.display())
                                            })
                                        },
                                        Message::ProfileApplied,
                                    );
                                } else if self.config.app.auto_read_on_connect {
                                    if let Some(slot) = hw_slot {
                                        return self.update(Message::HardwareSlot(slot));
                                    }
                                    return self.update(Message::ReadMouse);
                                } else if let Some(slot) = hw_slot {
                                    return self.update(Message::HardwareSlot(slot));
                                }
                            }
                        }
                    }
                    Err(err) => {
                        self.device = None;
                        self.devices.clear();
                        self.hardware_status = format!("Device scan failed. {err}");
                    }
                }
            }
            Message::Device(device) if !self.busy && self.devices.contains(&device) => {
                self.device = Some(device);
                self.hardware_rate = None;
                self.device_status = None;
                self.confirm_reset = false;
                self.hardware_status = "Ready to read the selected interface.".into();
            }
            Message::ReadMouse if !self.busy => {
                let Some(device) = self.device.clone() else {
                    return Task::none();
                };
                self.busy = true;
                self.confirm_reset = false;
                self.hardware_status = "Reading configuration and device status…".into();
                return Task::perform(
                    async move {
                        let status = transport::read_status(&device)
                            .map_err(|e| format!("{} — {e}", device.path.display()))?;
                        if !status.online {
                            return Ok((None, status));
                        }
                        let profile = transport::read_profile(&device)
                            .map_err(|e| format!("{} — {e}", device.path.display()))?;
                        Ok((Some(profile), status))
                    },
                    Message::MouseRead,
                );
            }
            Message::MouseRead(result) => {
                self.busy = false;
                match result {
                    Ok((Some(profile), status)) => {
                        self.hardware_rate = profile.rate_hz.and_then(report_rate_for_hz);
                        if let Some(stage) = profile.active_stage.filter(|&s| s < 6) {
                            self.stage = stage;
                        }
                        *self.profile_mut() = profile;
                        self.sync_input();
                        self.save();
                        self.hardware_status =
                            "Mouse settings loaded into the active profile.".into();
                        self.device_status = Some(status);
                    }
                    Ok((None, status)) => {
                        self.device_status = Some(status);
                        self.hardware_status =
                            "Wireless mouse is offline or asleep. Move or click the mouse (or connect via USB), then retry.".into();
                    }
                    Err(err) => {
                        self.hardware_status = format!("Mouse communication failed. {err}");
                    }
                }
            }
            Message::ApplyProfile if !self.busy => {
                if !self.commit_pending_dpi() {
                    self.hardware_status = self
                        .edit_error
                        .clone()
                        .unwrap_or_else(|| "Fix the DPI value before applying.".into());
                    return Task::none();
                }
                if self.profile().active_stage.is_none() {
                    let stage = self.stage;
                    let _ = self.profile_mut().set_active_stage(Some(stage));
                    self.save();
                }
                let Some(device) = self.device.clone() else {
                    return Task::none();
                };
                let profile = self.profile().clone();
                self.busy = true;
                self.confirm_reset = false;
                self.hardware_status = "Applying active profile to the mouse…".into();
                return Task::perform(
                    async move {
                        transport::apply_profile(&device, &profile)
                            .map_err(|e| format!("{} — {e}", device.path.display()))?;
                        transport::read_status(&device)
                            .map_err(|e| format!("{} — {e}", device.path.display()))
                    },
                    Message::ProfileApplied,
                );
            }
            Message::ProfileApplied(result) => {
                self.busy = false;
                match result {
                    Ok(status) => {
                        self.hardware_rate = self.profile().rate_hz.and_then(report_rate_for_hz);
                        self.device_status = Some(status);
                        self.hardware_status = "Active profile applied and verified.".into();
                    }
                    Err(err) => {
                        self.hardware_status = format!("Failed to apply profile. {err}");
                    }
                }
            }
            Message::WriteRate if !self.busy => {
                let Some(rate) = self.selected_rate() else {
                    return Task::none();
                };
                return self.send_rate(rate);
            }
            Message::RateResult(result) => {
                self.busy = false;
                match result {
                    Ok(rate) => {
                        self.hardware_rate = Some(rate);
                        self.hardware_status = format!("Mouse polling rate set to {} Hz.", rate.hz);
                    }
                    Err(err) => {
                        self.hardware_status = format!("Mouse communication failed. {err}");
                    }
                }
            }
            Message::DpiApplied(result) => {
                self.busy = false;
                match result {
                    Ok((stage, dpi)) => {
                        self.hardware_status =
                            format!("Active DPI Stage {} set to {dpi} DPI on mouse.", stage + 1);
                    }
                    Err(err) => {
                        self.hardware_status = format!("Failed to set DPI. {err}");
                    }
                }
            }
            Message::HardwareSlot(slot) if !self.busy && slot < 4 => {
                let Some(device) = self.device.clone() else {
                    return Task::none();
                };
                self.busy = true;
                self.confirm_reset = false;
                self.hardware_status = format!("Switching to hardware slot {}…", slot + 1);
                return Task::perform(
                    async move {
                        transport::set_config_slot(&device, slot)
                            .map_err(|e| format!("{} — {e}", device.path.display()))?;
                        let status = transport::read_status(&device)
                            .map_err(|e| format!("{} — {e}", device.path.display()))?;
                        if !status.online {
                            return Ok((None, status));
                        }
                        let profile = transport::read_profile(&device)
                            .map_err(|e| format!("{} — {e}", device.path.display()))?;
                        Ok((Some(profile), status))
                    },
                    Message::MouseRead,
                );
            }
            Message::FactoryReset if !self.busy => {
                if !self.confirm_reset {
                    self.confirm_reset = true;
                    self.hardware_status =
                        "Click Confirm reset to restore mouse hardware defaults.".into();
                    return Task::none();
                }
                let Some(device) = self.device.clone() else {
                    return Task::none();
                };
                self.confirm_reset = false;
                self.busy = true;
                self.hardware_status = "Restoring factory defaults on mouse…".into();
                return Task::perform(
                    async move {
                        transport::reset_defaults(&device)
                            .map_err(|e| format!("{} — {e}", device.path.display()))?;
                        let status = transport::read_status(&device)
                            .map_err(|e| format!("{} — {e}", device.path.display()))?;
                        if !status.online {
                            return Ok((None, status));
                        }
                        let profile = transport::read_profile(&device)
                            .map_err(|e| format!("{} — {e}", device.path.display()))?;
                        Ok((Some(profile), status))
                    },
                    Message::MouseRead,
                );
            }
            Message::CancelReset => {
                self.confirm_reset = false;
                self.hardware_status = "Factory reset cancelled.".into();
            }
            _ => {}
        }
        Task::none()
    }

    fn selected_rate(&self) -> Option<ReportRate> {
        REPORT_RATES
            .into_iter()
            .find(|r| Some(r.hz) == self.profile().rate_hz)
    }

    fn theme(&self) -> Theme {
        let t = &self.config.theme;
        Theme::custom(
            "ArmaMouse",
            theme::Palette {
                background: t.background.to_iced(),
                text: t.text.to_iced(),
                primary: t.primary.to_iced(),
                success: t.success.to_iced(),
                warning: t.warning.to_iced(),
                danger: t.danger.to_iced(),
            },
        )
    }

    fn view(&self) -> Element<'_, Message> {
        views::panel(self)
    }
}
