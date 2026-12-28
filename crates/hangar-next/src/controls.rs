//! The window's controls, styled once after T3 Code's shadcn set: buttons (primary, secondary,
//! ghost, danger and icon-only), text fields, chips that toggle, pickers and menus. Every view
//! takes its styles from here so a button is the same height, radius and hover everywhere.
//! `docs/ui.md` lists the sizes; the colors are the palette's tokens.

use crate::icons::{self, Icon};
use crate::tokens::{Rgba, Theme as Palette};
use iced::widget::{button, container, pick_list, text_editor, text_input};
use iced::{Background, Border, Color, Element, Length, Padding, Shadow};

/// A small control: icon buttons in headers and toolbars, chips, menu rows (T3's `h-7`).
pub const SMALL: f32 = 28.0;
/// A default control: dialog buttons, the composer's send, text fields (T3's `h-8`).
pub const DEFAULT: f32 = 32.0;
/// The corner of buttons and fields (T3's `rounded-lg`).
pub const RADIUS: f32 = 8.0;
/// The corner of rows inside a menu or a list, which sit inside an 8 px panel.
pub const ROW_RADIUS: f32 = 6.0;
/// Space between a control's border and its label.
pub const PAD_X: f32 = 10.0;

pub fn color(c: Rgba) -> Color {
    Color::from_rgba8(c.r, c.g, c.b, f32::from(c.a) / 255.0)
}

fn fill(c: Color) -> Option<Background> {
    Some(Background::Color(c))
}

/// What a button is for, which decides its fill and text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The one action of a box: the accent fill.
    Primary,
    /// The other actions: a quiet fill with a border.
    Secondary,
    /// Toolbar and header actions: no fill until the pointer is on it.
    Ghost,
    /// An action that removes something: the danger fill.
    Danger,
    /// A quiet button whose words refuse or remove.
    DangerSoft,
}

/// The style of a `kind` button in `status`.
pub fn style(p: &Palette, kind: Kind, status: button::Status) -> button::Style {
    let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
    let disabled = matches!(status, button::Status::Disabled);
    let border = |c: Rgba, width: f32| Border { color: color(c), width, radius: RADIUS.into() };
    let none = Border { radius: RADIUS.into(), ..Border::default() };
    let mut s = match kind {
        Kind::Primary => button::Style {
            background: fill(color(match status {
                button::Status::Pressed => p.accent.pressed,
                button::Status::Hovered => p.accent.hover,
                _ => p.accent.default,
            })),
            text_color: color(p.accent.on),
            border: none,
            ..button::Style::default()
        },
        Kind::Secondary => button::Style {
            background: fill(color(if hovered { p.bg.hover } else { p.bg.elevated })),
            text_color: color(p.text.primary),
            border: border(p.border.default, 1.0),
            ..button::Style::default()
        },
        Kind::Ghost => button::Style {
            background: hovered.then(|| Background::Color(color(p.bg.hover))),
            text_color: color(if hovered { p.text.primary } else { p.text.secondary }),
            border: none,
            ..button::Style::default()
        },
        Kind::Danger => button::Style {
            background: fill(color(p.status.danger)),
            text_color: color(p.accent.on),
            border: none,
            ..button::Style::default()
        },
        Kind::DangerSoft => button::Style {
            background: fill(color(if hovered { p.bg.hover } else { p.bg.elevated })),
            text_color: color(p.status.danger),
            border: border(p.border.default, 1.0),
            ..button::Style::default()
        },
    };
    if disabled {
        s.text_color = color(p.text.disabled);
        if kind == Kind::Ghost {
            s.background = None;
        }
    }
    s.shadow = Shadow::default();
    s
}

pub fn secondary(p: &Palette, status: button::Status) -> button::Style {
    style(p, Kind::Secondary, status)
}

pub fn ghost(p: &Palette, status: button::Status) -> button::Style {
    style(p, Kind::Ghost, status)
}

pub fn danger_soft(p: &Palette, status: button::Status) -> button::Style {
    style(p, Kind::DangerSoft, status)
}

/// A ghost button that is on: the accent's soft fill and the accent text, as T3 marks the
/// active item of a toolbar.
pub fn ghost_on(p: &Palette, on: bool, status: button::Status) -> button::Style {
    let mut s = ghost(p, status);
    if on {
        s.background = fill(color(p.accent.soft));
        s.text_color = color(p.accent.default);
    }
    s
}

/// How wide the ring of the control under the keyboard is: `border.focus_width` of the tokens.
pub const RING: f32 = 2.0;

/// The border of a control while the keyboard is on it: the accent, keeping its corners.
pub fn ring(p: &Palette, base: Border) -> Border {
    Border { color: color(p.accent.default), width: RING, ..base }
}

/// A chip that toggles a filter: a 1 px border, the accent's soft fill and border when on.
pub fn chip(p: &Palette, on: bool, status: button::Status) -> button::Style {
    let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
    button::Style {
        background: fill(color(match (on, hovered) {
            (true, _) => p.accent.soft,
            (false, true) => p.bg.hover,
            (false, false) => p.bg.elevated,
        })),
        text_color: color(if on { p.text.primary } else { p.text.secondary }),
        border: Border {
            color: color(if on { p.accent.default } else { p.border.default }),
            width: 1.0,
            radius: RADIUS.into(),
        },
        ..button::Style::default()
    }
}

/// A row of a menu or a list: no fill until hovered, `lit` while the keyboard is on it.
pub fn menu_row(p: &Palette, enabled: bool, lit: bool, status: button::Status) -> button::Style {
    let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
    button::Style {
        background: match () {
            _ if lit => fill(color(p.bg.selected)),
            _ if hovered && enabled => fill(color(p.bg.hover)),
            _ => None,
        },
        text_color: color(if enabled { p.text.primary } else { p.text.disabled }),
        border: Border { radius: ROW_RADIUS.into(), ..Border::default() },
        ..button::Style::default()
    }
}

/// The panel a menu, a popover or a dialog sits in.
pub fn panel(p: &Palette) -> container::Style {
    container::Style {
        background: fill(color(p.bg.elevated)),
        border: Border { color: color(p.border.default), width: 1.0, radius: RADIUS.into() },
        ..container::Style::default()
    }
}

/// The 1 px line between groups of a menu.
pub fn separator<'a, M: 'a>(p: &'a Palette) -> Element<'a, M> {
    container(iced::widget::Space::new())
        .width(Length::Fill)
        .height(1)
        .style(move |_| container::Style {
            background: fill(color(p.border.subtle)),
            ..container::Style::default()
        })
        .into()
}

/// A text field: 1 px border, the accent's border when focused, the tertiary placeholder.
pub fn input(p: &Palette, status: text_input::Status) -> text_input::Style {
    let (border, background) = match status {
        text_input::Status::Focused { .. } => (p.accent.default, p.bg.base),
        text_input::Status::Hovered => (p.border.strong, p.bg.base),
        text_input::Status::Disabled => (p.border.subtle, p.bg.panel),
        text_input::Status::Active => (p.border.default, p.bg.base),
    };
    text_input::Style {
        background: Background::Color(color(background)),
        border: Border { color: color(border), width: 1.0, radius: RADIUS.into() },
        icon: color(p.text.tertiary),
        placeholder: color(p.text.tertiary),
        value: color(p.text.primary),
        selection: color(p.accent.soft),
    }
}

/// A multi-line field, the composer's box: the same border and focus as [`input`].
pub fn editor(p: &Palette, status: text_editor::Status) -> text_editor::Style {
    let border = match status {
        text_editor::Status::Focused { .. } => p.accent.default,
        text_editor::Status::Hovered => p.border.strong,
        text_editor::Status::Disabled | text_editor::Status::Active => p.border.default,
    };
    text_editor::Style {
        background: Background::Color(color(p.bg.elevated)),
        border: Border { color: color(border), width: 1.0, radius: RADIUS.into() },
        placeholder: color(p.text.tertiary),
        value: color(p.text.primary),
        selection: color(p.bg.selected),
    }
}

/// A picker's closed box, styled as a secondary button with its chevron.
pub fn picker(p: &Palette, status: pick_list::Status) -> pick_list::Style {
    let hovered = matches!(status, pick_list::Status::Hovered | pick_list::Status::Opened { .. });
    pick_list::Style {
        text_color: color(p.text.primary),
        placeholder_color: color(p.text.tertiary),
        handle_color: color(p.text.secondary),
        background: Background::Color(color(if hovered { p.bg.hover } else { p.bg.elevated })),
        border: Border { color: color(p.border.default), width: 1.0, radius: RADIUS.into() },
    }
}

/// A picker's open list: the menu panel with the hovered row in the hover fill.
pub fn picker_menu(p: &Palette) -> iced::overlay::menu::Style {
    iced::overlay::menu::Style {
        background: Background::Color(color(p.bg.elevated)),
        border: Border { color: color(p.border.default), width: 1.0, radius: RADIUS.into() },
        text_color: color(p.text.primary),
        selected_text_color: color(p.text.primary),
        selected_background: Background::Color(color(p.bg.hover)),
        shadow: Shadow::default(),
    }
}

/// An icon-only button with a square `size` hit area (28 or 32 px), the icon at 16 px in the
/// secondary text and the accent while `on`. Without a message it is drawn disabled.
pub fn icon_button<'a, M: Clone + 'a>(
    icon: Icon,
    message: Option<M>,
    on: bool,
    size: f32,
    p: &'a Palette,
) -> button::Button<'a, M> {
    let enabled = message.is_some();
    let tint = match (enabled, on) {
        (false, _) => p.text.disabled,
        (true, true) => p.accent.default,
        (true, false) => p.text.secondary,
    };
    let glyph = icons::icon(icon, icons::SIZE, color(tint));
    let b = button(container(glyph).center(size)).width(size).height(size).padding(0).style(
        move |_, status| {
            let mut s = ghost_on(p, on, status);
            // The glyph carries its own color; the hover only lifts it to the primary text.
            if enabled && !on && matches!(status, button::Status::Hovered) {
                s.text_color = color(p.text.primary);
            }
            s
        },
    );
    match message {
        Some(message) => b.on_press(message),
        None => b,
    }
}

/// The disclosure chevron of a section that folds: down when open, right when closed.
pub fn chevron<'a>(open: bool, p: &Palette) -> iced::widget::text::Text<'a> {
    let which = if open { Icon::ChevronDown } else { Icon::ChevronRight };
    icons::icon(which, icons::TINY, color(p.text.tertiary))
}

/// An icon before a label, centered on one line: menu entries, chips, labelled buttons.
pub fn with_icon<'a, M: 'a>(
    icon: Icon,
    tint: Color,
    label: impl Into<Element<'a, M>>,
) -> Element<'a, M> {
    iced::widget::row![icons::icon(icon, icons::SMALL, tint), label.into()]
        .spacing(6)
        .align_y(iced::Alignment::Center)
        .into()
}

/// A labelled button of `kind` at `height` (28 or 32 px), its label centered on the middle.
pub fn labelled<'a, M: Clone + 'a>(
    label: impl Into<Element<'a, M>>,
    kind: Kind,
    height: f32,
    message: Option<M>,
    p: &'a Palette,
) -> button::Button<'a, M> {
    let b = button(container(label).center_y(Length::Fill))
        .height(height)
        .padding(Padding::from([0.0, PAD_X]))
        .style(move |_, status| style(p, kind, status));
    match message {
        Some(message) => b.on_press(message),
        None => b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokens::Tokens;

    fn dark() -> Palette {
        Tokens::bundled().expect("the tokens load").theme("dark").clone()
    }

    #[test]
    fn primary_is_the_accent_and_ghost_is_bare_until_hovered() {
        let p = dark();
        let primary = style(&p, Kind::Primary, button::Status::Active);
        assert_eq!(primary.background, fill(color(p.accent.default)));
        assert_eq!(primary.text_color, color(p.accent.on));
        assert_eq!(ghost(&p, button::Status::Active).background, None);
        assert_eq!(ghost(&p, button::Status::Hovered).background, fill(color(p.bg.hover)));
        assert_eq!(ghost_on(&p, true, button::Status::Active).text_color, color(p.accent.default));
    }

    #[test]
    fn every_button_kind_and_field_shares_one_radius() {
        let p = dark();
        let kinds = [Kind::Primary, Kind::Secondary, Kind::Ghost, Kind::Danger, Kind::DangerSoft];
        for kind in kinds {
            assert_eq!(style(&p, kind, button::Status::Active).border.radius, RADIUS.into());
        }
        assert_eq!(chip(&p, false, button::Status::Active).border.radius, RADIUS.into());
        assert_eq!(input(&p, text_input::Status::Active).border.radius, RADIUS.into());
        assert_eq!(panel(&p).border.radius, RADIUS.into());
    }

    #[test]
    fn a_focused_field_wears_the_accent_and_its_placeholder_is_tertiary() {
        let p = dark();
        let focused = input(&p, text_input::Status::Focused { is_hovered: false });
        assert_eq!(focused.border.color, color(p.accent.default));
        assert_eq!(focused.border.width, 1.0);
        assert_eq!(focused.placeholder, color(p.text.tertiary));
        let idle = input(&p, text_input::Status::Active);
        assert_eq!(idle.border.color, color(p.border.default));
    }

    #[test]
    fn a_disabled_button_reads_disabled() {
        let p = dark();
        for kind in [Kind::Primary, Kind::Secondary, Kind::Ghost] {
            let s = style(&p, kind, button::Status::Disabled);
            assert_eq!(s.text_color, color(p.text.disabled), "{kind:?}");
        }
    }
}
