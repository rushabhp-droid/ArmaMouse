//! Local macro editor. Command names follow the installer’s macro.InsertEventOptions.
use iced::widget::{Space, button, column, container, pick_list, row, text, text_input};
use iced::{
    Alignment, Background, Border, Element, Fill, Font, Shadow, Subscription, Theme, keyboard,
};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    Press,
    Release,
    LeftClick,
    RightClick,
    MiddleClick,
    Forward,
    Backward,
    Delay,
}

impl Command {
    const ALL: [Self; 8] = [
        Self::Press,
        Self::Release,
        Self::LeftClick,
        Self::RightClick,
        Self::MiddleClick,
        Self::Forward,
        Self::Backward,
        Self::Delay,
    ];
    fn needs_key(self) -> bool {
        matches!(self, Self::Press | Self::Release)
    }
}
impl std::fmt::Display for Command {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Press => "Key press",
            Self::Release => "Key release",
            Self::LeftClick => "Left click",
            Self::RightClick => "Right click",
            Self::MiddleClick => "Middle click",
            Self::Forward => "Forward",
            Self::Backward => "Backward",
            Self::Delay => "Delay",
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub command: Command,
    pub argument: String,
}
impl Step {
    pub fn new(command: Command, argument: &str) -> Result<Self, &'static str> {
        let argument = argument.trim();
        let argument = if command.needs_key() {
            if argument.is_empty() || argument.chars().any(char::is_control) {
                return Err("Enter a key name.");
            }
            argument.to_owned()
        } else if command == Command::Delay {
            argument
                .parse::<u32>()
                .map_err(|_| "Enter a delay in whole milliseconds.")?
                .to_string()
        } else {
            String::new()
        };
        Ok(Self { command, argument })
    }
}
impl std::fmt::Display for Step {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.command {
            Command::Delay => write!(f, "Delay · {} ms", self.argument),
            cmd if cmd.needs_key() => write!(f, "{cmd} · {}", self.argument),
            cmd => write!(f, "{cmd}"),
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Sequence {
    pub name: String,
    pub steps: Vec<Step>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Library {
    version: u8,
    sequences: Vec<Sequence>,
}

impl Default for Library {
    fn default() -> Self {
        Self {
            version: 1,
            sequences: vec![],
        }
    }
}

impl Library {
    fn read(path: &Path) -> io::Result<Self> {
        let library: Self = serde_json::from_reader(io::BufReader::new(File::open(path)?))?;
        if library.version != 1 {
            return Err(io::Error::other("Unsupported macro library version."));
        }
        let mut names = std::collections::HashSet::new();
        for item in &library.sequences {
            if item.name.trim().is_empty() || !names.insert(&item.name) {
                return Err(io::Error::other("Macro names must be unique and nonempty."));
            }
            for step in &item.steps {
                if Step::new(step.command, &step.argument).as_ref() != Ok(step) {
                    return Err(io::Error::other("Invalid saved macro action."));
                }
            }
        }
        Ok(library)
    }

    fn save(&self, path: &Path) -> io::Result<()> {
        let parent = path.parent().unwrap_or(Path::new("."));
        fs::create_dir_all(parent)?;
        let mut temp = tempfile::NamedTempFile::new_in(parent)?;
        serde_json::to_writer_pretty(&mut temp, self)?;
        temp.write_all(b"\n")?;
        temp.as_file().sync_all()?;
        temp.persist(path)?;
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub enum Message {
    Select(String),
    Name(String),
    Create,
    Rename,
    Delete,
    ConfirmDelete,
    CancelDelete,
    Choose(Command),
    Argument(String),
    Add,
    Remove(usize),
    Move(usize, usize),
    Record,
    Stop,
    Captured(KeyboardAction, Instant),
    Save,
}

#[derive(Debug, Clone)]
pub struct KeyboardAction {
    command: Command,
    key: String,
}

pub struct MacroEditor {
    library: Library,
    path: Option<PathBuf>,
    selected: Option<usize>,
    name: String,
    command: Command,
    argument: String,
    recording: bool,
    last_event: Option<Instant>,
    confirm_delete: bool,
    dirty: bool,
    notice: String,
}

impl Default for MacroEditor {
    fn default() -> Self {
        let path = crate::profile::storage_path().map(|p| p.with_file_name("macros.json"));
        Self::load(path)
    }
}

impl MacroEditor {
    fn load(path: io::Result<PathBuf>) -> Self {
        let mut notice = String::new();
        let mut library = Library::default();
        let path = path
            .and_then(|p| {
                match Library::read(&p) {
                    Ok(saved) => library = saved,
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e),
                }
                Ok(p)
            })
            .map_err(|e| notice = format!("Could not open the macro library: {e}"))
            .ok();
        let selected = (!library.sequences.is_empty()).then_some(0);
        let name = library
            .sequences
            .first()
            .map(|s| s.name.clone())
            .unwrap_or_default();
        Self {
            library,
            path,
            selected,
            name,
            command: Command::Press,
            argument: String::new(),
            recording: false,
            last_event: None,
            confirm_delete: false,
            dirty: false,
            notice,
        }
    }

    pub fn stop_recording(&mut self) {
        self.recording = false;
        self.last_event = None;
    }

    pub fn disable_saving(&mut self) {
        self.path = None;
    }

    pub fn merge_configured_sequences(&mut self, sequences: Vec<Sequence>, overwrite: bool) {
        for seq in sequences {
            if let Some(pos) = self
                .library
                .sequences
                .iter()
                .position(|existing| existing.name == seq.name)
            {
                if overwrite {
                    self.library.sequences[pos] = seq;
                }
            } else {
                self.library.sequences.push(seq);
            }
        }
        if !self.library.sequences.is_empty() && self.selected.is_none() {
            self.select(Some(0));
        } else if let Some(sel) = self.selected
            && sel < self.library.sequences.len()
        {
            self.name = self.library.sequences[sel].name.clone();
        }
    }

    pub fn subscription(&self) -> Subscription<Message> {
        if !self.recording {
            return Subscription::none();
        }
        iced::event::listen_with(|event, _, _| {
            let (key, command) = match event {
                iced::Event::Window(iced::window::Event::Unfocused) => return Some(Message::Stop),
                iced::Event::Keyboard(keyboard::Event::KeyPressed {
                    key, repeat: false, ..
                }) => (key, Command::Press),
                iced::Event::Keyboard(keyboard::Event::KeyReleased { key, .. }) => {
                    (key, Command::Release)
                }
                _ => return None,
            };
            let key = match key {
                keyboard::Key::Character(s) => s.to_string(),
                keyboard::Key::Named(key) => format!("{key:?}"),
                _ => return None,
            };
            Some(Message::Captured(
                KeyboardAction { command, key },
                Instant::now(),
            ))
        })
    }

    fn select(&mut self, index: Option<usize>) {
        self.selected = index;
        self.name = index
            .map(|i| self.library.sequences[i].name.clone())
            .unwrap_or_default();
        self.confirm_delete = false;
        self.stop_recording();
    }

    pub fn update(&mut self, message: Message) {
        if self.recording && !matches!(message, Message::Captured(..) | Message::Stop) {
            return;
        }
        match message {
            Message::Select(name) => {
                self.select(self.library.sequences.iter().position(|s| s.name == name))
            }
            Message::Name(value) => self.name = value,
            Message::Create | Message::Rename => {
                let name = self.name.trim().to_owned();
                let create = matches!(message, Message::Create);
                if name.is_empty() {
                    self.notice = "Enter a macro name.".into();
                    return;
                }
                if self
                    .library
                    .sequences
                    .iter()
                    .enumerate()
                    .any(|(i, s)| s.name == name && (create || Some(i) != self.selected))
                {
                    self.notice = "A macro already has that name.".into();
                    return;
                }
                if create {
                    self.library.sequences.push(Sequence {
                        name,
                        steps: vec![],
                    });
                    self.select(Some(self.library.sequences.len() - 1));
                } else if let Some(i) = self.selected {
                    self.library.sequences[i].name = name;
                    self.select(Some(i));
                } else {
                    return;
                }
                self.dirty = true;
                self.notice.clear();
            }
            Message::Delete => self.confirm_delete = self.selected.is_some(),
            Message::CancelDelete => self.confirm_delete = false,
            Message::ConfirmDelete if self.confirm_delete => {
                if let Some(i) = self.selected {
                    self.library.sequences.remove(i);
                    self.select(
                        self.library
                            .sequences
                            .len()
                            .checked_sub(1)
                            .map(|last| i.min(last)),
                    );
                    self.dirty = true;
                }
            }
            Message::Choose(command) => {
                self.command = command;
                self.argument.clear();
            }
            Message::Argument(argument) => self.argument = argument,
            Message::Add => {
                if let Some(i) = self.selected {
                    match Step::new(self.command, &self.argument) {
                        Ok(step) => {
                            self.library.sequences[i].steps.push(step);
                            self.dirty = true;
                            self.notice.clear();
                        }
                        Err(error) => self.notice = error.into(),
                    }
                }
            }
            Message::Move(from, to) => {
                if let Some(i) = self.selected {
                    let steps = &mut self.library.sequences[i].steps;
                    if from < steps.len() && to < steps.len() && from.abs_diff(to) == 1 {
                        steps.swap(from, to);
                        self.dirty = true;
                    }
                }
            }
            Message::Remove(idx) => {
                if let Some(i) = self.selected
                    && idx < self.library.sequences[i].steps.len()
                {
                    self.library.sequences[i].steps.remove(idx);
                    self.dirty = true;
                }
            }
            Message::Record => {
                self.recording = self.selected.is_some();
                self.last_event = None;
            }
            Message::Stop => self.stop_recording(),
            Message::Captured(action, time) if self.recording => {
                if let Some(i) = self.selected
                    && let Ok(step) = Step::new(action.command, &action.key)
                {
                    let steps = &mut self.library.sequences[i].steps;
                    if let Some(previous) = self.last_event.replace(time) {
                        let millis = time
                            .saturating_duration_since(previous)
                            .as_millis()
                            .min(u32::MAX.into());
                        steps.push(Step {
                            command: Command::Delay,
                            argument: millis.to_string(),
                        });
                    }
                    steps.push(step);
                    self.dirty = true;
                }
            }
            Message::Save => {
                if let Some(path) = &self.path {
                    match self.library.save(path) {
                        Ok(()) => {
                            self.dirty = false;
                            self.notice = "Macro library saved.".into();
                        }
                        Err(e) => self.notice = format!("Save failed: {e}"),
                    }
                }
            }
            _ => {}
        }
    }

    pub fn view(&self) -> Element<'_, Message> {
        self.view_with_palette(&crate::config::ThemePalette::default())
    }

    pub fn view_with_palette(&self, palette: &crate::config::ThemePalette) -> Element<'_, Message> {
        let card_bg = palette.card.to_iced();
        let surface_bg = palette.surface.to_iced();
        let surface_hover = palette.surface_hover.to_iced();
        let border_subtle = palette.border_subtle.to_iced();
        let border_strong = palette.border_strong.to_iced();
        let mint = palette.primary.to_iced();
        let mint_hover = palette.primary.scaled(1.12);
        let mint_pressed = palette.primary.scaled(0.86);
        let mint_disabled = palette.primary.mix(palette.card, 0.72);
        let on_mint = palette.on_primary.to_iced();
        let text_primary = palette.text.to_iced();
        let text_muted = palette.text_muted.to_iced();
        let danger_bg = palette.danger_wash.to_iced();
        let danger_hover = palette.danger_wash.scaled(1.25);
        let danger_pressed = palette.danger_wash.scaled(0.8);
        let danger_border = palette.border_danger.to_iced();
        let danger_fg = palette.danger.to_iced();
        let selection_bg = palette.primary.mix(palette.surface, 0.65);
        let bold = Font {
            weight: iced::font::Weight::Bold,
            ..Font::DEFAULT
        };
        let semibold = Font {
            weight: iced::font::Weight::Semibold,
            ..Font::DEFAULT
        };

        let sec_btn_style = move |_: &Theme, status: button::Status| {
            let (bg, border, fg) = match status {
                button::Status::Hovered => (surface_hover, border_strong, text_primary),
                button::Status::Pressed => (card_bg, border_strong, text_primary),
                button::Status::Disabled => (card_bg, border_subtle, text_muted),
                button::Status::Active => (surface_bg, border_subtle, text_primary),
            };
            button::Style {
                background: Some(Background::Color(bg)),
                text_color: fg,
                border: Border {
                    color: border,
                    width: 1.0,
                    radius: 8.0.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            }
        };
        let primary_btn_style = move |_: &Theme, status: button::Status| {
            let bg = match status {
                button::Status::Hovered => mint_hover,
                button::Status::Pressed => mint_pressed,
                button::Status::Disabled => mint_disabled,
                button::Status::Active => mint,
            };
            button::Style {
                background: Some(Background::Color(bg)),
                text_color: on_mint,
                border: Border {
                    color: bg,
                    width: 1.0,
                    radius: 8.0.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            }
        };
        let danger_btn_style = move |_: &Theme, status: button::Status| {
            let bg = match status {
                button::Status::Hovered => danger_hover,
                button::Status::Pressed => danger_pressed,
                button::Status::Disabled => card_bg,
                button::Status::Active => danger_bg,
            };
            button::Style {
                background: Some(Background::Color(bg)),
                text_color: if matches!(status, button::Status::Disabled) {
                    text_muted
                } else {
                    danger_fg
                },
                border: Border {
                    color: if matches!(status, button::Status::Disabled) {
                        border_subtle
                    } else {
                        danger_border
                    },
                    width: 1.0,
                    radius: 8.0.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            }
        };
        let input_style = move |_: &Theme, status: text_input::Status| {
            let border = match status {
                text_input::Status::Focused { .. } => mint,
                text_input::Status::Hovered => border_strong,
                _ => border_subtle,
            };
            text_input::Style {
                background: Background::Color(surface_bg),
                border: Border {
                    color: border,
                    width: 1.0,
                    radius: 8.0.into(),
                },
                icon: text_muted,
                placeholder: text_muted,
                value: text_primary,
                selection: selection_bg,
            }
        };
        let pick_style = move |_: &Theme, status: pick_list::Status| {
            let border = match status {
                pick_list::Status::Opened { .. } => mint,
                pick_list::Status::Hovered => border_strong,
                pick_list::Status::Active => border_subtle,
            };
            pick_list::Style {
                text_color: text_primary,
                placeholder_color: text_muted,
                handle_color: text_muted,
                background: Background::Color(surface_bg),
                border: Border {
                    color: border,
                    width: 1.0,
                    radius: 8.0.into(),
                },
            }
        };

        let names: Vec<String> = self
            .library
            .sequences
            .iter()
            .map(|s| s.name.clone())
            .collect();
        let selected = self.selected.map(|i| &self.library.sequences[i]);
        let mut body = column![
            column![
                text("Macros").size(18).font(bold).color(text_primary),
                text("Build and save local event sequences. Mouse binding is pending.")
                    .size(13)
                    .color(text_muted),
            ]
            .spacing(3)
        ]
        .spacing(14);
        if self.recording {
            return container(
                body.push(
                    text("Recording keys in this window. Each interval is added as a delay.")
                        .size(13)
                        .color(text_primary),
                )
                .push(
                    button(text("Stop recording").size(13).font(bold))
                        .padding([9, 14])
                        .style(danger_btn_style)
                        .on_press(Message::Stop),
                )
                .push(
                    text(format!("{} events", selected.map_or(0, |s| s.steps.len())))
                        .size(13)
                        .color(mint),
                ),
            )
            .width(Fill)
            .padding(20)
            .style(move |_| container::Style {
                background: Some(Background::Color(card_bg)),
                border: Border {
                    color: border_subtle,
                    width: 1.0,
                    radius: 12.0.into(),
                },
                ..Default::default()
            })
            .into();
        }
        if !names.is_empty() {
            body = body.push(
                pick_list(names, selected.map(|s| s.name.clone()), Message::Select)
                    .style(pick_style)
                    .padding([8, 12])
                    .width(Fill),
            );
        }
        let controls = row![
            text_input("Macro name", &self.name)
                .on_input(Message::Name)
                .style(input_style)
                .padding([8, 12])
                .width(Fill),
            button(text("Create").size(13).font(semibold))
                .padding([9, 14])
                .style(sec_btn_style)
                .on_press(Message::Create),
            button(text("Rename").size(13).font(semibold))
                .padding([9, 14])
                .style(sec_btn_style)
                .on_press_maybe(selected.map(|_| Message::Rename)),
            button(text("Delete").size(13).font(semibold))
                .padding([9, 14])
                .style(danger_btn_style)
                .on_press_maybe(selected.map(|_| Message::Delete)),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        body = body.push(controls);
        if self.confirm_delete {
            body = body.push(
                row![
                    text("Delete the selected macro?").size(13).color(danger_fg),
                    Space::new().width(Fill),
                    button(text("Delete macro").size(13).font(bold))
                        .padding([9, 14])
                        .style(danger_btn_style)
                        .on_press(Message::ConfirmDelete),
                    button(text("Cancel").size(13).font(semibold))
                        .padding([9, 14])
                        .style(sec_btn_style)
                        .on_press(Message::CancelDelete),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            );
        }
        if let Some(seq) = selected {
            let mut add = row![
                pick_list(Command::ALL, Some(self.command), Message::Choose)
                    .style(pick_style)
                    .padding([8, 12])
            ]
            .spacing(8)
            .align_y(Alignment::Center);
            if self.command.needs_key() || self.command == Command::Delay {
                add = add.push(
                    text_input(
                        if self.command == Command::Delay {
                            "Milliseconds"
                        } else {
                            "Key name"
                        },
                        &self.argument,
                    )
                    .on_input(Message::Argument)
                    .on_submit(Message::Add)
                    .style(input_style)
                    .padding([8, 12])
                    .width(160),
                );
            }
            body = body.push(
                add.push(
                    button(text("Add event").size(13).font(semibold))
                        .padding([9, 14])
                        .style(sec_btn_style)
                        .on_press(Message::Add),
                )
                .push(
                    button(text("Record keys").size(13).font(semibold))
                        .padding([9, 14])
                        .style(sec_btn_style)
                        .on_press(Message::Record),
                )
                .wrap()
                .vertical_spacing(8),
            );
            for (i, step) in seq.steps.iter().enumerate() {
                body = body.push(
                    row![
                        text(format!("{}.  {step}", i + 1))
                            .size(13)
                            .color(text_primary)
                            .width(Fill),
                        button(text("Up").size(12).font(semibold))
                            .padding([7, 12])
                            .style(sec_btn_style)
                            .on_press_maybe(i.checked_sub(1).map(|j| Message::Move(i, j))),
                        button(text("Down").size(12).font(semibold))
                            .padding([7, 12])
                            .style(sec_btn_style)
                            .on_press_maybe(
                                (i + 1 < seq.steps.len()).then_some(Message::Move(i, i + 1)),
                            ),
                        button(text("Remove").size(12).font(semibold))
                            .padding([7, 12])
                            .style(danger_btn_style)
                            .on_press(Message::Remove(i)),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                );
            }
        }
        if self.dirty {
            body = body.push(text("Unsaved changes").size(13).color(mint));
        }
        if !self.notice.is_empty() {
            body = body.push(text(&self.notice).size(13).color(text_muted));
        }
        container(
            body.push(
                button(text("Save library").size(13).font(bold))
                    .padding([9, 16])
                    .style(primary_btn_style)
                    .on_press_maybe((self.dirty && self.path.is_some()).then_some(Message::Save)),
            ),
        )
        .width(Fill)
        .padding(20)
        .style(move |_| container::Style {
            background: Some(Background::Color(card_bg)),
            border: Border {
                color: border_subtle,
                width: 1.0,
                radius: 12.0.into(),
            },
            ..Default::default()
        })
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor(path: &Path) -> MacroEditor {
        MacroEditor::load(Ok(path.to_owned()))
    }

    #[test]
    fn sequences_can_be_edited_reordered_and_reopened() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("macros.json");
        let mut app = editor(&path);
        for message in [
            Message::Name("Copy".into()),
            Message::Create,
            Message::Argument("Control".into()),
            Message::Add,
            Message::Choose(Command::Delay),
            Message::Argument("20".into()),
            Message::Add,
            Message::Choose(Command::Release),
            Message::Argument("Control".into()),
            Message::Add,
            Message::Move(1, 2),
            Message::Remove(2),
            Message::Save,
        ] {
            app.update(message);
        }
        let reopened = editor(&path);
        assert_eq!(reopened.name, "Copy");
        assert_eq!(
            reopened.library.sequences[0].steps,
            vec![
                Step::new(Command::Press, "Control").unwrap(),
                Step::new(Command::Release, "Control").unwrap()
            ]
        );
        app.update(Message::Create);
        assert_eq!(app.library.sequences.len(), 1);
        app.update(Message::Delete);
        app.update(Message::CancelDelete);
        assert_eq!(app.library.sequences.len(), 1);
    }

    #[test]
    fn recording_inserts_elapsed_delays_and_ignores_events_after_stop() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = editor(&dir.path().join("macros.json"));
        app.update(Message::Name("Test".into()));
        app.update(Message::Create);
        app.update(Message::Record);
        let start = Instant::now();
        let press = KeyboardAction {
            command: Command::Press,
            key: "A".into(),
        };
        let release = KeyboardAction {
            command: Command::Release,
            key: "A".into(),
        };
        app.update(Message::Captured(press.clone(), start));
        app.update(Message::Captured(
            release,
            start + std::time::Duration::from_millis(125),
        ));
        app.update(Message::Stop);
        app.update(Message::Captured(press, start));
        let steps = &app.library.sequences[0].steps;
        assert_eq!(steps.len(), 3);
        assert_eq!(steps[1], Step::new(Command::Delay, "125").unwrap());
        assert!(app.dirty);
    }

    #[test]
    fn corrupt_file_is_preserved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("macros.json");
        fs::write(&path, "broken").unwrap();
        let mut app = editor(&path);
        app.update(Message::Save);
        assert!(app.path.is_none());
        assert_eq!(fs::read_to_string(path).unwrap(), "broken");
    }
}
