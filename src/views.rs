use super::{Filter, Message, Page, Panel};
use armamouse::{
    config::ThemePalette,
    profile::{ButtonAction, LiftOff},
    sensor::{DEBOUNCE_MAX_INDEX, REPORT_RATES, ReportRate},
};
use iced::widget::{
    Space, button, column, container, image, pick_list, row, rule, scrollable, text, text_input,
};
use iced::{Alignment, Background, Border, Color, Element, Fill, FillPortion, Font, Shadow};
use std::fmt::Display;
use std::sync::OnceLock;

const KREO_ICON_PNG: &[u8] = include_bytes!("../packaging/linux/armamouse.png");

fn kreo_logo_handle() -> image::Handle {
    static HANDLE: OnceLock<image::Handle> = OnceLock::new();
    HANDLE
        .get_or_init(|| image::Handle::from_bytes(KREO_ICON_PNG))
        .clone()
}

#[derive(Clone, Copy)]
struct Colors {
    canvas: Color,
    header: Color,
    card: Color,
    surface: Color,
    surface_hover: Color,
    primary_wash: Color,
    danger_wash: Color,
    danger_hover: Color,
    danger_pressed: Color,
    border_subtle: Color,
    border_strong: Color,
    border_danger: Color,
    mint: Color,
    mint_hover: Color,
    mint_pressed: Color,
    mint_disabled: Color,
    on_mint: Color,
    text_primary: Color,
    text_muted: Color,
    text_warning: Color,
    text_danger: Color,
    warning_wash: Color,
    selection: Color,
}

impl Colors {
    fn from_palette(p: &ThemePalette) -> Self {
        Self {
            canvas: p.background.to_iced(),
            header: p.header.to_iced(),
            card: p.card.to_iced(),
            surface: p.surface.to_iced(),
            surface_hover: p.surface_hover.to_iced(),
            primary_wash: p.primary_wash.to_iced(),
            danger_wash: p.danger_wash.to_iced(),
            danger_hover: p.danger_wash.scaled(1.25),
            danger_pressed: p.danger_wash.scaled(0.8),
            border_subtle: p.border_subtle.to_iced(),
            border_strong: p.border_strong.to_iced(),
            border_danger: p.border_danger.to_iced(),
            mint: p.primary.to_iced(),
            mint_hover: p.primary.scaled(1.12),
            mint_pressed: p.primary.scaled(0.86),
            mint_disabled: p.primary.mix(p.card, 0.72),
            on_mint: p.on_primary.to_iced(),
            text_primary: p.text.to_iced(),
            text_muted: p.text_muted.to_iced(),
            text_warning: p.warning.to_iced(),
            text_danger: p.danger.to_iced(),
            warning_wash: p.warning.mix(p.background, 0.85),
            selection: p.primary.mix(p.surface, 0.65),
        }
    }
}

const BOLD: Font = Font {
    weight: iced::font::Weight::Bold,
    ..Font::DEFAULT
};

const SEMIBOLD: Font = Font {
    weight: iced::font::Weight::Semibold,
    ..Font::DEFAULT
};

fn box_style(c: Colors, background: Color, border_color: Color, radius: f32) -> container::Style {
    container::Style {
        background: Some(Background::Color(background)),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: radius.into(),
        },
        shadow: Shadow::default(),
        text_color: Some(c.text_primary),
        snap: true,
    }
}

fn card<'a>(c: Colors, content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content)
        .width(Fill)
        .padding(20)
        .style(move |_| box_style(c, c.card, c.border_subtle, 12.0))
        .into()
}

fn chip_badge<'a>(c: Colors, label: impl Into<String>, accented: bool) -> Element<'a, Message> {
    let label = label.into();
    let (bg, border, fg) = if accented {
        (c.primary_wash, c.mint, c.mint)
    } else {
        (c.surface, c.border_subtle, c.text_muted)
    };
    container(text(label).size(12).color(fg).font(SEMIBOLD))
        .padding([4, 10])
        .style(move |_| box_style(c, bg, border, 999.0))
        .into()
}

fn hairline<'a>(c: Colors) -> Element<'a, Message> {
    container(rule::horizontal(1))
        .style(move |_| container::Style {
            background: Some(Background::Color(c.border_subtle)),
            ..Default::default()
        })
        .height(1)
        .width(Fill)
        .into()
}

fn pill_button_style(
    c: Colors,
    selected: bool,
    status: button::Status,
    primary_fill: bool,
) -> button::Style {
    if primary_fill {
        let bg = match status {
            button::Status::Hovered => c.mint_hover,
            button::Status::Pressed => c.mint_pressed,
            button::Status::Disabled => c.mint_disabled,
            button::Status::Active => c.mint,
        };
        return button::Style {
            background: Some(Background::Color(bg)),
            text_color: c.on_mint,
            border: Border {
                color: bg,
                width: 1.0,
                radius: 8.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        };
    }

    let (bg, border, fg) = match (selected, status) {
        (true, _) => (c.primary_wash, c.mint, c.mint),
        (false, button::Status::Hovered) => (c.surface_hover, c.border_strong, c.text_primary),
        (false, button::Status::Pressed) => (c.card, c.border_strong, c.text_primary),
        (false, button::Status::Disabled) => (c.card, c.border_subtle, c.text_muted),
        (false, button::Status::Active) => (c.surface, c.border_subtle, c.text_primary),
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
}

fn danger_button_style(c: Colors, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered => c.danger_hover,
        button::Status::Pressed => c.danger_pressed,
        _ => c.danger_wash,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: c.text_danger,
        border: Border {
            color: c.border_danger,
            width: 1.0,
            radius: 8.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

fn nav_tab<'a>(c: Colors, label: &'static str, selected: bool, page: Page) -> Element<'a, Message> {
    let indicator = container(Space::new().height(2).width(28)).style(move |_| container::Style {
        background: Some(Background::Color(if selected {
            c.mint
        } else {
            Color::TRANSPARENT
        })),
        ..Default::default()
    });
    button(
        column![
            text(label)
                .size(15)
                .font(if selected { SEMIBOLD } else { Font::DEFAULT })
                .color(if selected {
                    c.text_primary
                } else {
                    c.text_muted
                }),
            indicator,
        ]
        .spacing(5)
        .align_x(Alignment::Center)
        .width(Fill),
    )
    .width(88)
    .padding([8, 10])
    .style(move |_, status| {
        let bg = match status {
            button::Status::Hovered => Some(Background::Color(c.surface)),
            _ => None,
        };
        button::Style {
            background: bg,
            text_color: c.text_primary,
            border: Border {
                radius: 8.0.into(),
                ..Default::default()
            },
            shadow: Shadow::default(),
            snap: true,
        }
    })
    .on_press(Message::Page(page))
    .into()
}

fn rate_option_button<'a>(c: Colors, rate: ReportRate, selected: bool) -> Element<'a, Message> {
    button(
        container(text(format!("{} Hz", rate.hz)).size(14).font(if selected {
            SEMIBOLD
        } else {
            Font::DEFAULT
        }))
        .width(Fill)
        .align_x(Alignment::Center),
    )
    .width(Fill)
    .padding([9, 8])
    .style(move |_, status| pill_button_style(c, selected, status, false))
    .on_press(Message::Rate(rate))
    .into()
}

fn surface_input_style(c: Colors, status: text_input::Status) -> text_input::Style {
    let border_color = match status {
        text_input::Status::Focused { .. } => c.mint,
        text_input::Status::Hovered => c.border_strong,
        _ => c.border_subtle,
    };
    text_input::Style {
        background: Background::Color(c.surface),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 8.0.into(),
        },
        icon: c.text_muted,
        placeholder: c.text_muted,
        value: c.text_primary,
        selection: c.selection,
    }
}

fn surface_pick_style(c: Colors, status: pick_list::Status) -> pick_list::Style {
    let border_color = match status {
        pick_list::Status::Opened { .. } => c.mint,
        pick_list::Status::Hovered => c.border_strong,
        pick_list::Status::Active => c.border_subtle,
    };
    pick_list::Style {
        text_color: c.text_primary,
        placeholder_color: c.text_muted,
        handle_color: c.text_muted,
        background: Background::Color(c.surface),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 8.0.into(),
        },
    }
}

pub(super) fn panel(p: &Panel) -> Element<'_, Message> {
    let c = Colors::from_palette(&p.config.theme);
    let brand_badge = container(image(kreo_logo_handle()).width(34).height(34))
        .padding(3)
        .style(move |_| box_style(c, c.surface, c.border_strong, 8.0));

    let brand = row![
        brand_badge,
        column![
            text("ArmaMouse").size(20).font(BOLD).color(c.text_primary),
            text("Kreo ARMA Control Suite").size(12).color(c.text_muted),
        ]
        .spacing(1),
    ]
    .spacing(12)
    .align_y(Alignment::Center);

    let mut tabs = row![].spacing(8).align_y(Alignment::Center);
    for (page, label) in [
        (Page::Sensor, "Sensor"),
        (Page::Buttons, "Buttons"),
        (Page::Macros, "Macros"),
        (Page::Device, "Device"),
    ] {
        tabs = tabs.push(nav_tab(c, label, p.page == page, page));
    }

    let (conn_label, conn_online) = match (&p.device, &p.device_status) {
        (Some(d), Some(status)) => {
            let mut label = if status.online {
                format!("{} · Online", d.connection)
            } else {
                format!("{} · Asleep", d.connection)
            };
            if let Some(pct) = status.battery_percent {
                if status.charging {
                    label.push_str(&format!(" · {pct}% (charging)"));
                } else {
                    label.push_str(&format!(" · {pct}%"));
                }
            }
            (label, status.online)
        }
        (Some(d), None) => (format!("{} detected", d.connection), true),
        (None, _) => ("Offline".into(), false),
    };

    let status_dot = container(Space::new().width(8).height(8)).style(move |_| {
        box_style(
            c,
            if conn_online { c.mint } else { c.text_danger },
            if conn_online { c.mint } else { c.text_danger },
            999.0,
        )
    });
    let conn_pill = container(
        row![status_dot, text(conn_label).size(13).color(c.text_primary)]
            .spacing(8)
            .align_y(Alignment::Center),
    )
    .padding([6, 12])
    .style(move |_| box_style(c, c.card, c.border_subtle, 999.0));

    let header = container(
        row![
            container(brand).width(Fill),
            tabs,
            container(conn_pill).width(Fill).align_x(Alignment::End),
        ]
        .align_y(Alignment::Center)
        .spacing(16),
    )
    .width(Fill)
    .padding([12, 24])
    .style(move |_| container::Style {
        background: Some(Background::Color(c.header)),
        border: Border {
            color: c.border_subtle,
            width: 0.0,
            radius: 0.0.into(),
        },
        ..Default::default()
    });

    let mut content = column![].spacing(18);
    if let Some(error) = &p.config_error {
        content = content.push(
            container(
                text(format!("Config warning: {error}"))
                    .size(14)
                    .color(c.text_warning),
            )
            .width(Fill)
            .padding([10, 14])
            .style(move |_| box_style(c, c.warning_wash, c.text_warning, 8.0)),
        );
    }
    if let Some(error) = &p.save_error {
        content = content.push(
            container(text(error).size(14).color(c.text_warning))
                .width(Fill)
                .padding([10, 14])
                .style(move |_| box_style(c, c.warning_wash, c.text_warning, 8.0)),
        );
    }

    if p.page != Page::Macros {
        let mut slot_group = row![].spacing(4);
        for i in 0..p.workspace.profiles.len() {
            let selected = !p.workspace.gaming_active && i == p.workspace.active;
            slot_group = slot_group.push(
                button(
                    container(text((i + 1).to_string()).size(13).font(if selected {
                        BOLD
                    } else {
                        Font::DEFAULT
                    }))
                    .width(Fill)
                    .align_x(Alignment::Center),
                )
                .width(34)
                .padding([7, 0])
                .style(move |_, status| pill_button_style(c, selected, status, false))
                .on_press(Message::SwitchProfile(i)),
            );
        }
        let gaming_selected = p.workspace.gaming_active;
        slot_group = slot_group.push(
            button(
                text("Gaming")
                    .size(13)
                    .font(if gaming_selected { BOLD } else { SEMIBOLD }),
            )
            .padding([7, 12])
            .style(move |_, status| pill_button_style(c, gaming_selected, status, false))
            .on_press(Message::SelectGamingPreset),
        );
        let slot_strip = container(slot_group)
            .padding(4)
            .style(move |_| box_style(c, c.header, c.border_subtle, 10.0));

        let preset_action_btn = if p.workspace.gaming_active {
            button(text("Reset Defaults").size(13).font(SEMIBOLD))
                .padding([8, 14])
                .style(move |_, status| pill_button_style(c, false, status, false))
                .on_press(Message::ResetGamingPreset)
        } else {
            let matches_gaming = *p.profile() == p.workspace.gaming_preset;
            button(
                text(if matches_gaming {
                    "Gaming Preset ✓"
                } else {
                    "Use Gaming Preset"
                })
                .size(13)
                .font(SEMIBOLD),
            )
            .padding([8, 14])
            .style(move |_, status| pill_button_style(c, matches_gaming, status, false))
            .on_press(Message::ApplyGamingPreset)
        };

        let status_note = if p.hardware_status.is_empty() {
            text(if p.workspace.gaming_active {
                "Gaming Preset active".into()
            } else {
                format!("Profile {} active", p.workspace.active + 1)
            })
            .size(13)
            .color(c.text_muted)
        } else {
            let color = if p.hardware_status.contains("failed")
                || p.hardware_status.contains("Failed")
                || p.hardware_status.contains("offline")
                || p.hardware_status.contains("Permission denied")
            {
                c.text_warning
            } else {
                c.mint
            };
            text(&p.hardware_status).size(13).color(color)
        };

        let mut action_bar = row![
            text("Profile").size(13).color(c.text_muted).font(SEMIBOLD),
            slot_strip,
            preset_action_btn,
            container(status_note).width(Fill).padding([0, 4]),
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        if p.device.is_some() {
            let enabled = !p.busy;
            action_bar = action_bar
                .push(
                    button(text("Read Mouse").size(13).font(SEMIBOLD))
                        .padding([8, 14])
                        .style(move |_, status| pill_button_style(c, false, status, false))
                        .on_press_maybe(enabled.then_some(Message::ReadMouse)),
                )
                .push(
                    button(text("Apply to Mouse").size(13).font(BOLD))
                        .padding([8, 16])
                        .style(move |_, status| pill_button_style(c, false, status, true))
                        .on_press_maybe(enabled.then_some(Message::ApplyProfile)),
                );
        }

        content = content.push(
            container(action_bar)
                .width(Fill)
                .padding([10, 14])
                .style(move |_| box_style(c, c.card, c.border_subtle, 10.0)),
        );
    }

    let body = match p.page {
        Page::Sensor => sensor(p, c),
        Page::Buttons => buttons(p, c),
        Page::Device => device(p, c),
        Page::Macros => p
            .macros
            .view_with_palette(&p.config.theme)
            .map(Message::Macro),
    };
    content = content.push(body);

    let main_scroll = scrollable(container(content).width(Fill).padding([18, 24])).height(Fill);

    container(column![header, hairline(c), main_scroll])
        .width(Fill)
        .height(Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(c.canvas)),
            text_color: Some(c.text_primary),
            ..Default::default()
        })
        .into()
}

fn sensor(p: &Panel, c: Colors) -> Element<'_, Message> {
    let profile = p.profile();
    let rate_btn = |idx: usize| -> Element<'_, Message> {
        let rate = REPORT_RATES[idx];
        rate_option_button(c, rate, profile.rate_hz == Some(rate.hz))
    };
    let rates = column![
        row![rate_btn(0), rate_btn(1), rate_btn(2), rate_btn(3)].spacing(8),
        row![
            rate_btn(4),
            rate_btn(5),
            rate_btn(6),
            Space::new().width(Fill),
        ]
        .spacing(8),
    ]
    .spacing(8);
    let interval_badge = p
        .selected_rate()
        .map(|r| chip_badge(c, format!("{} ms report interval", r.interval_ms()), true))
        .unwrap_or_else(|| chip_badge(c, "Rate not selected", false));

    let polling_card = card(
        c,
        column![
            row![
                text("Polling Rate").size(18).font(BOLD),
                Space::new().width(Fill),
                interval_badge,
            ]
            .align_y(Alignment::Center),
            rates,
            text("Selecting a frequency saves locally and updates the connected mouse.")
                .size(13)
                .color(c.text_muted),
        ]
        .spacing(14),
    );

    let stage_tile = |index: usize| -> Element<'_, Message> {
        let dpi = profile.dpi[index];
        let selected = p.stage == index;
        let is_active = profile.active_stage == Some(index);
        let top_row = row![
            text(format!("Stage {}", index + 1))
                .size(12)
                .color(if selected { c.mint } else { c.text_muted }),
            Space::new().width(Fill),
            text(if is_active { "ACTIVE" } else { " " })
                .size(11)
                .font(BOLD)
                .color(c.mint),
        ]
        .align_y(Alignment::Center);
        let value_row = row![
            text(dpi.to_string())
                .size(22)
                .font(BOLD)
                .color(c.text_primary),
            text("DPI").size(12).color(c.text_muted),
        ]
        .spacing(5)
        .align_y(Alignment::End);

        button(column![top_row, value_row].spacing(6).width(Fill))
            .width(Fill)
            .padding([12, 14])
            .style(move |_, status| pill_button_style(c, selected, status, false))
            .on_press(Message::Stage(index))
            .into()
    };

    let stage_grid = column![
        row![stage_tile(0), stage_tile(1), stage_tile(2)].spacing(10),
        row![stage_tile(3), stage_tile(4), stage_tile(5)].spacing(10),
    ]
    .spacing(10);

    let input = text_input("DPI", &p.dpi_input)
        .on_input(Message::DpiInput)
        .on_submit(Message::CommitDpi)
        .style(move |_, status| surface_input_style(c, status))
        .padding([8, 12])
        .width(110);

    let is_active_stage = profile.active_stage == Some(p.stage);
    let active_toggle = button(
        text(if is_active_stage {
            "Active Stage"
        } else {
            "Set Active"
        })
        .size(13)
        .font(SEMIBOLD),
    )
    .padding([9, 14])
    .style(move |_, status| pill_button_style(c, is_active_stage, status, false))
    .on_press(Message::ActiveStage(if is_active_stage {
        None
    } else {
        Some(p.stage)
    }));

    let mut dpi_col = column![
        row![
            text("DPI Stages").size(18).font(BOLD),
            Space::new().width(Fill),
            chip_badge(c, "6 Hardware Stages", false),
        ]
        .align_y(Alignment::Center),
        stage_grid,
        hairline(c),
        row![
            text(format!("Stage {}", p.stage + 1))
                .size(14)
                .font(SEMIBOLD)
                .color(c.text_primary),
            input,
            button(text("Set DPI").size(13).font(SEMIBOLD))
                .padding([9, 14])
                .style(move |_, status| pill_button_style(c, false, status, false))
                .on_press(Message::CommitDpi),
            Space::new().width(Fill),
            active_toggle,
        ]
        .spacing(10)
        .align_y(Alignment::Center),
        text("50–26,000 (step 50) · 26,100–32,000 (step 100)")
            .size(12)
            .color(c.text_muted),
    ]
    .spacing(14);
    if let Some(error) = &p.edit_error {
        dpi_col = dpi_col.push(text(error).size(13).color(c.text_danger));
    }
    let dpi_card = card(c, dpi_col);

    let left_col = column![polling_card, dpi_card]
        .spacing(16)
        .width(FillPortion(3));

    let pref_row = |title_str: &'static str,
                    desc: &'static str,
                    control: Element<'static, Message>|
     -> Element<'static, Message> {
        row![
            column![
                text(title_str)
                    .size(14)
                    .font(SEMIBOLD)
                    .color(c.text_primary),
                text(desc).size(12).color(c.text_muted),
            ]
            .spacing(2)
            .width(Fill),
            control,
        ]
        .spacing(12)
        .align_y(Alignment::Center)
        .into()
    };

    let lod_pick: Element<'static, Message> =
        pick_list(LiftOff::ALL, profile.lift_off, Message::LiftOff)
            .placeholder("Unspecified")
            .style(move |_, status| surface_pick_style(c, status))
            .padding([7, 12])
            .into();

    let tracking_card = card(
        c,
        column![
            row![
                text("Tracking Preferences").size(18).font(BOLD),
                Space::new().width(Fill),
                chip_badge(c, "PAW3395 Sensor", false),
            ]
            .align_y(Alignment::Center),
            pref_row(
                "Lift-off Distance",
                "Sensor tracking cut-off height",
                lod_pick
            ),
            hairline(c),
            pref_row(
                "Key Response / Debounce",
                "Click latency filter",
                debounce_picker(c, profile.debounce),
            ),
            hairline(c),
            pref_row(
                "Motion Sync",
                "Align sensor frames with USB polling",
                filter_picker(c, Filter::MotionSync, profile.motion_sync),
            ),
            hairline(c),
            pref_row(
                "Angle Snapping",
                "Straighten horizontal cursor lines",
                filter_picker(c, Filter::AngleSnapping, profile.angle_snapping),
            ),
            hairline(c),
            pref_row(
                "Ripple Control",
                "Smooth high-DPI jitter",
                filter_picker(c, Filter::RippleControl, profile.ripple_control),
            ),
        ]
        .spacing(12),
    );

    let right_col = column![tracking_card].spacing(16).width(FillPortion(2));

    row![left_col, right_col].spacing(18).into()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum DebounceChoice {
    Unspecified,
    Level(u8),
}

impl Display for DebounceChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unspecified => f.write_str("Unspecified"),
            Self::Level(v) => write!(f, "Level {v}"),
        }
    }
}

fn debounce_picker(c: Colors, current: Option<u8>) -> Element<'static, Message> {
    let mut options = Vec::with_capacity(usize::from(DEBOUNCE_MAX_INDEX) + 2);
    options.push(DebounceChoice::Unspecified);
    for level in 0..=DEBOUNCE_MAX_INDEX {
        options.push(DebounceChoice::Level(level));
    }
    let selected = match current {
        None => DebounceChoice::Unspecified,
        Some(v) => DebounceChoice::Level(v.min(DEBOUNCE_MAX_INDEX)),
    };
    pick_list(options, Some(selected), |choice| {
        Message::Debounce(match choice {
            DebounceChoice::Unspecified => None,
            DebounceChoice::Level(v) => Some(v),
        })
    })
    .style(move |_, status| surface_pick_style(c, status))
    .padding([7, 12])
    .into()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Preference {
    Unspecified,
    Off,
    On,
}

impl Display for Preference {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Unspecified => "Unspecified",
            Self::Off => "Off",
            Self::On => "On",
        })
    }
}

fn filter_picker(c: Colors, id: Filter, current: Option<bool>) -> Element<'static, Message> {
    use Preference::*;
    let selected = match current {
        None => Unspecified,
        Some(false) => Off,
        Some(true) => On,
    };
    pick_list([Unspecified, Off, On], Some(selected), move |s| {
        Message::Filter(
            id,
            match s {
                Unspecified => None,
                Off => Some(false),
                On => Some(true),
            },
        )
    })
    .style(move |_, status| surface_pick_style(c, status))
    .padding([7, 12])
    .into()
}

fn buttons(p: &Panel, c: Colors) -> Element<'_, Message> {
    const BUTTON_NAMES: [(&str, &str); 6] = [
        ("Button 1", "Primary Click"),
        ("Button 2", "Secondary Click"),
        ("Button 3", "Scroll Wheel Press"),
        ("Button 4", "Side Rear"),
        ("Button 5", "Side Front"),
        ("Button 6", "Top DPI Switch"),
    ];

    let mut list = column![].spacing(10);
    for (i, action) in p.profile().buttons.iter().enumerate() {
        if i > 0 {
            list = list.push(hairline(c));
        }
        let (title_str, role_str) = BUTTON_NAMES[i];
        let badge = container(
            text(format!("M{}", i + 1))
                .size(12)
                .font(BOLD)
                .color(c.text_muted),
        )
        .width(40)
        .align_x(Alignment::Center)
        .padding([6, 0])
        .style(move |_| box_style(c, c.surface, c.border_subtle, 6.0));
        let picker = pick_list(ButtonAction::ALL, Some(*action), move |a| {
            Message::Bind(i, a)
        })
        .style(move |_, status| surface_pick_style(c, status))
        .padding([7, 12])
        .width(210);
        list = list.push(
            row![
                badge,
                column![
                    text(title_str)
                        .size(14)
                        .font(SEMIBOLD)
                        .color(c.text_primary),
                    text(role_str).size(12).color(c.text_muted),
                ]
                .spacing(2)
                .width(Fill),
                picker,
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        );
    }

    let mut assignments = column![
        row![
            column![
                text("Button Assignments").size(18).font(BOLD),
                text("Configure hardware key mappings for the active profile")
                    .size(13)
                    .color(c.text_muted),
            ]
            .spacing(3),
            Space::new().width(Fill),
            chip_badge(c, "6 Inputs", false),
        ]
        .align_y(Alignment::Center),
        list,
        container(
            text("Keep at least one button assigned to Left click.")
                .size(12)
                .color(c.text_muted)
        )
        .width(Fill)
        .padding([10, 12])
        .style(move |_| box_style(c, c.surface, c.border_subtle, 8.0)),
    ]
    .spacing(16);

    if let Some(error) = &p.edit_error {
        assignments = assignments.push(text(error).size(13).color(c.text_danger));
    }
    card(c, assignments)
}

fn device(p: &Panel, c: Colors) -> Element<'_, Message> {
    let mut controls = column![
        row![
            column![
                text("Mouse Connection & Hardware").size(18).font(BOLD),
                text("Interface selection, telemetry & onboard memory")
                    .size(13)
                    .color(c.text_muted),
            ]
            .spacing(3),
            Space::new().width(Fill),
            chip_badge(
                c,
                if p.device.is_some() {
                    "Interface Ready"
                } else {
                    "No Device"
                },
                p.device.is_some(),
            ),
        ]
        .align_y(Alignment::Center),
        row![
            pick_list(&p.devices[..], p.device.as_ref(), Message::Device)
                .placeholder("Select interface")
                .style(move |_, status| surface_pick_style(c, status))
                .padding([8, 12])
                .width(Fill),
            button(text("Refresh").size(13).font(SEMIBOLD))
                .padding([8, 16])
                .style(move |_, status| pill_button_style(c, false, status, false))
                .on_press_maybe((!p.busy).then_some(Message::Scan)),
        ]
        .align_y(Alignment::Center)
        .spacing(10),
    ]
    .spacing(16);

    if !p.hardware_status.is_empty() {
        controls = controls.push(
            container(text(&p.hardware_status).size(13).color(c.mint))
                .width(Fill)
                .padding([10, 12])
                .style(move |_| box_style(c, c.surface, c.border_subtle, 8.0)),
        );
    }

    if p.device.is_some() {
        let enabled = !p.busy;
        let target = p
            .selected_rate()
            .map(|r| format!("{} Hz", r.hz))
            .unwrap_or_else(|| "Unspecified".into());
        let reported = p
            .hardware_rate
            .map(|r| format!("{} Hz", r.hz))
            .unwrap_or_else(|| "Unknown".into());
        let fw = p
            .device_status
            .as_ref()
            .and_then(armamouse::transport::DeviceStatus::firmware_label)
            .unwrap_or_else(|| "Unknown".into());
        let battery = match &p.device_status {
            Some(status) => match status.battery_percent {
                Some(pct) if status.charging => format!("{pct}% (charging)"),
                Some(pct) => format!("{pct}%"),
                None => "Unknown".into(),
            },
            None => "Unknown".into(),
        };

        let metric_row =
            |label: &'static str, value: String, accented: bool| -> Element<'_, Message> {
                row![
                    text(label).size(13).color(c.text_muted).width(Fill),
                    text(value).size(14).font(SEMIBOLD).color(if accented {
                        c.mint
                    } else {
                        c.text_primary
                    }),
                ]
                .padding([6, 0])
                .align_y(Alignment::Center)
                .into()
            };

        let telemetry_box = container(
            column![
                metric_row("Firmware", fw, false),
                hairline(c),
                metric_row("Battery", battery, true),
                hairline(c),
                metric_row("Profile polling rate", target, true),
                hairline(c),
                metric_row("Mouse polling rate", reported, false),
            ]
            .spacing(4),
        )
        .width(Fill)
        .padding([10, 14])
        .style(move |_| box_style(c, c.surface, c.border_subtle, 10.0));

        let active_slot = p.device_status.as_ref().and_then(|s| s.hardware_slot);
        let mut slot_row = row![].spacing(8);
        for slot in 0u8..4 {
            let selected = active_slot == Some(slot);
            let mut btn = button(
                container(
                    text(format!("Slot {}", slot + 1))
                        .size(13)
                        .font(if selected { SEMIBOLD } else { Font::DEFAULT }),
                )
                .width(Fill)
                .align_x(Alignment::Center),
            )
            .width(Fill)
            .padding([9, 12])
            .style(move |_, status| pill_button_style(c, selected, status, false));
            if enabled {
                btn = btn.on_press(Message::HardwareSlot(slot));
            }
            slot_row = slot_row.push(btn);
        }

        let reset_controls: Element<'_, Message> = if p.confirm_reset {
            row![
                button(text("Confirm Reset").size(13).font(BOLD))
                    .padding([9, 14])
                    .style(move |_, status| danger_button_style(c, status))
                    .on_press_maybe(enabled.then_some(Message::FactoryReset)),
                button(text("Cancel").size(13).font(SEMIBOLD))
                    .padding([9, 14])
                    .style(move |_, status| pill_button_style(c, false, status, false))
                    .on_press_maybe(enabled.then_some(Message::CancelReset)),
            ]
            .spacing(8)
            .into()
        } else {
            button(text("Factory Reset").size(13).font(SEMIBOLD))
                .padding([9, 16])
                .style(move |_, status| danger_button_style(c, status))
                .on_press_maybe(enabled.then_some(Message::FactoryReset))
                .into()
        };

        controls = controls
            .push(telemetry_box)
            .push(
                column![
                    text("Onboard Profile Slot")
                        .size(13)
                        .font(SEMIBOLD)
                        .color(c.text_muted),
                    slot_row,
                ]
                .spacing(8),
            )
            .push(
                row![
                    button(text("Read Mouse").size(13).font(SEMIBOLD))
                        .padding([9, 14])
                        .style(move |_, status| pill_button_style(c, false, status, false))
                        .on_press_maybe(enabled.then_some(Message::ReadMouse)),
                    button(text("Apply Profile").size(13).font(BOLD))
                        .padding([9, 16])
                        .style(move |_, status| pill_button_style(c, false, status, true))
                        .on_press_maybe(enabled.then_some(Message::ApplyProfile)),
                    button(text("Apply Polling Rate").size(13).font(SEMIBOLD))
                        .padding([9, 14])
                        .style(move |_, status| pill_button_style(c, false, status, false))
                        .on_press_maybe(
                            (enabled && p.selected_rate().is_some()).then_some(Message::WriteRate),
                        ),
                    Space::new().width(Fill),
                    reset_controls,
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            );
    }

    card(c, controls)
}
