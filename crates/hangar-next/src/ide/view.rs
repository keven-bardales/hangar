//! What the code view draws: its bar, the side panel (explorer, folder search, commits), the
//! tab strip, the open editor or review, and the quick-open box over everything.

use crate::typography as ty;
use std::path::Path;

use hangar_core::search;
use hangar_editor::diff_view;
use hangar_proto::code::{ReviewBase, ReviewFrom};
use iced::widget::{
    Space, button, column, container, mouse_area, opaque, row, rule, scrollable, stack, text,
    text_input, tooltip,
};
use iced::{Background, Border, Color, Element, Font, Length, font};

use super::palette::{self, Mode};
use super::{
    Cmd, Focus, Ide, MenuItem, Msg, NAME_INPUT, Page, QUICK_INPUT, REPLACE_INPUT, Review,
    SEARCH_INPUT, SearchOption, Side, Tab, base_label, files, host, replace,
};
use crate::controls;
use crate::icons::{self, Icon};
use crate::terminal_view::MONO;
use crate::tokens::{Rgba, Theme as Palette};

use crate::typography::{UI, UI_STRONG};
/// The most search hits drawn at once; the count still says how many there are.
pub const SHOW_MORE: usize = 400;
/// The most rows the quick-open box lists.
const QUICK_ROWS: usize = 14;

fn c(rgba: Rgba) -> Color {
    Color::from_rgba8(rgba.r, rgba.g, rgba.b, f32::from(rgba.a) / 255.0)
}

fn bg(color: Color) -> Option<Background> {
    Some(Background::Color(color))
}

/// A flat button: text on nothing, a hover tint, the accent line when `on`.
fn flat<'a>(
    label: impl text::IntoFragment<'a>,
    msg: Msg,
    on: bool,
    p: &'a Palette,
) -> Element<'a, Msg> {
    let label = text(label).size(ty::BODY).font(if on { UI_STRONG } else { UI });
    button(container(label).center_y(Length::Fill))
        .padding([0, 10])
        .height(controls::SMALL)
        .on_press(msg)
        .style(move |_, status| {
            let mut s = controls::ghost(p, status);
            if on {
                s.background = bg(c(p.bg.selected));
                s.text_color = c(p.text.primary);
            }
            s
        })
        .into()
}

/// An icon-only flat button with a 28 px square hit area.
fn flat_icon<'a>(icon: Icon, msg: Msg, p: &'a Palette) -> Element<'a, Msg> {
    controls::icon_button(icon, Some(msg), false, controls::SMALL, p).into()
}

/// A list row: the whole width, highlighted when selected.
fn list_row<'a>(
    content: Element<'a, Msg>,
    msg: Msg,
    selected: bool,
    p: &'a Palette,
) -> Element<'a, Msg> {
    button(content)
        .width(Length::Fill)
        .padding([2, 8])
        .on_press(msg)
        .style(move |_, status| button::Style {
            background: bg(match status {
                _ if selected => c(p.bg.selected),
                button::Status::Hovered => c(p.bg.hover),
                _ => Color::TRANSPARENT,
            }),
            text_color: c(p.text.primary),
            ..button::Style::default()
        })
        .into()
}

fn muted<'a>(words: impl text::IntoFragment<'a>, p: &Palette) -> Element<'a, Msg> {
    text(words).size(ty::SMALL).color(c(p.text.tertiary)).into()
}

/// Below this width of its pane the code view shows the side panel or the editor, not both,
/// and the bar keeps only its glyphs.
pub const COMPACT_WIDTH: f32 = 560.0;
/// Below this width the breadcrumb keeps only the file and its folder.
pub const MEDIUM_WIDTH: f32 = 900.0;

/// The whole code view of a session, on the page it shows.
pub fn view<'a>(ide: &'a Ide, p: &'a Palette) -> Element<'a, Msg> {
    page_view(ide, ide.page.clone(), p)
}

/// One page of the code view, as a pane's tab shows it: the files, a review or the commits,
/// laid out for the width of the pane it is drawn in.
pub fn page_view<'a>(ide: &'a Ide, page: Page, p: &'a Palette) -> Element<'a, Msg> {
    iced::widget::responsive(move |size| page_sized(ide, &page, size.width, p)).into()
}

fn page_sized<'a>(ide: &'a Ide, page: &Page, width: f32, p: &'a Palette) -> Element<'a, Msg> {
    let body: Element<'a, Msg> = match page {
        Page::Files => files_page(ide, width, p),
        // The window draws the list over this page: it holds what hangard collected.
        Page::Artifacts | Page::PullRequests => {
            Space::new().width(Length::Fill).height(Length::Fill).into()
        }
        Page::Commits => container(commits_panel(ide, p))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: bg(c(p.bg.panel)),
                ..Default::default()
            })
            .into(),
        Page::Review(base) => {
            let focused = ide.focus == Focus::Editor && ide.quick.is_none();
            let shown: Element<'a, Msg> = match ide.review(base) {
                Some(review) => review_body(review, focused, width, p),
                None => container(muted("Leyendo los cambios…", p)).center(Length::Fill).into(),
            };
            // Its messages name the review, so a pane beside another review reaches its own.
            let base = base.clone();
            shown.map(move |m| match m {
                Msg::Diff(d) => Msg::DiffIn(base.clone(), d),
                other => other,
            })
        }
    };
    let mut page = column![body];
    if let Some(notice) = &ide.notice {
        let mut line = row![
            text(notice.as_str()).size(ty::SMALL).color(c(p.text.secondary)),
            Space::new().width(Length::Fill),
        ];
        if ide.offer_trust {
            line = line.push(flat(TRUST_ACTION, Msg::TrustAnswer(true), false, p));
        }
        let line = line.push(flat_icon(Icon::Close, Msg::Notice(None), p)).spacing(8);
        page = page.push(
            container(line.align_y(iced::alignment::Vertical::Center))
                .padding([2, 10])
                .width(Length::Fill)
                .style(move |_| container::Style {
                    background: bg(c(p.bg.elevated)),
                    ..Default::default()
                }),
        );
    }
    let mut layers = stack![page.width(Length::Fill).height(Length::Fill)];
    if ide.dragging {
        layers = layers.push(
            mouse_area(container(Space::new()).width(Length::Fill).height(Length::Fill))
                .on_move(|at| Msg::SideMove(at.x))
                .on_release(Msg::SideDrag(false))
                .interaction(iced::mouse::Interaction::ResizingHorizontally),
        );
    }
    if ide.quick.is_some() {
        layers = layers.push(quick_box(ide, p));
    }
    if let Some(dialog) = dialog(ide, p) {
        layers = layers.push(dialog);
    }
    layers.width(Length::Fill).height(Length::Fill).into()
}

/// The explorer with the open files. One row of chrome sits above the text (the file tabs,
/// the open file's path and the panel buttons); the side panel beside it hides with Ctrl+B.
/// A compact pane shows the side panel or the editor, whichever has the focus.
fn files_page<'a>(ide: &'a Ide, width: f32, p: &'a Palette) -> Element<'a, Msg> {
    let compact = width < COMPACT_WIDTH;
    let mut middle = row![];
    let side_shown = ide.side.filter(|_| !compact || ide.focus == Focus::Side);
    if let Some(side) = side_shown {
        let panel = match side {
            Side::Explorer => explorer(ide, p),
            Side::Search => search_panel(ide, p),
        };
        let panel_width = if compact { Length::Fill } else { Length::Fixed(ide.side_width) };
        middle = middle.push(container(panel).width(panel_width).height(Length::Fill).style(
            move |_| container::Style { background: bg(c(p.bg.panel)), ..Default::default() },
        ));
        // The edge is the handle that resizes the panel.
        if !compact {
            let edge = container(rule::vertical(1)).width(5).height(Length::Fill);
            middle = middle.push(
                mouse_area(edge)
                    .on_press(Msg::SideDrag(true))
                    .interaction(iced::mouse::Interaction::ResizingHorizontally),
            );
        }
    }
    if compact && side_shown.is_some() {
        // The panel takes the pane; the bar above it still leads back to the editor.
        return column![bar(ide, width, p), middle.height(Length::Fill)].into();
    }
    // The bar sits over the editor only, so it lays out for what the side panel leaves.
    let beside = match side_shown {
        Some(_) => (width - ide.side_width - 5.0).max(0.0),
        None => width,
    };
    middle = middle.push(column![bar(ide, beside, p), body(ide, p)].width(Length::Fill));
    middle.height(Length::Fill).into()
}

/// The notice's action that trusts a repository the user put off or declined.
pub const TRUST_ACTION: &str = "Confiar en este repositorio";

/// Under the question about a repository: what trusting it lets run.
pub const TRUST_DETAIL: &str = "Hangar va a ejecutar sus herramientas de lenguaje \
     (autocompletado, ir a la definición), que pueden correr código del repositorio. \
     Tu respuesta se guarda; con Esc se vuelve a preguntar la próxima vez.";

/// The question about trusting the repository, the delete confirmation or an explorer error,
/// over the code view.
fn dialog<'a>(ide: &'a Ide, p: &'a Palette) -> Option<Element<'a, Msg>> {
    let body: Element<'a, Msg> = if ide.trust_question {
        column![
            text("¿Confiás en este repositorio?").size(ty::HEADING).font(UI_STRONG),
            text(TRUST_DETAIL).size(ty::SMALL).color(c(p.text.secondary)),
            row![
                Space::new().width(Length::Fill),
                flat("Ahora no", Msg::TrustAnswer(false), false, p),
                flat("Confiar", Msg::TrustAnswer(true), true, p),
            ]
            .spacing(8),
        ]
        .spacing(12)
        .into()
    } else if let Some(error) = &ide.error {
        column![
            text(error.as_str()).size(ty::BODY),
            row![Space::new().width(Length::Fill), flat("Entendido", Msg::ErrorClose, true, p)],
        ]
        .spacing(12)
        .into()
    } else {
        let path = ide.confirm.as_ref()?;
        let (question, detail) = files::delete_question(path);
        let delete = button(text("Borrar").size(ty::BODY).font(UI_STRONG))
            .padding([4, 12])
            .on_press(Msg::ConfirmDelete(true))
            .style(move |_, _| button::Style {
                background: bg(c(p.status.danger)),
                text_color: c(p.bg.base),
                border: Border { radius: 4.0.into(), ..Border::default() },
                ..button::Style::default()
            });
        column![
            text(question).size(ty::HEADING).font(UI_STRONG),
            text(detail).size(ty::SMALL).color(c(p.text.secondary)),
            row![
                Space::new().width(Length::Fill),
                flat("Cancelar", Msg::ConfirmDelete(false), false, p),
                delete
            ]
            .spacing(8),
        ]
        .spacing(12)
        .into()
    };
    let boxed = container(body).width(420).padding(16).style(move |_| container::Style {
        background: bg(c(p.bg.elevated)),
        border: Border { color: c(p.border.default), width: 1.0, radius: 6.0.into() },
        ..Default::default()
    });
    let scrim = container(opaque(boxed))
        .center(Length::Fill)
        .style(move |_| container::Style { background: bg(c(p.bg.scrim)), ..Default::default() });
    Some(opaque(scrim))
}

/// The explorer's right-click menu, for the window to place where the pointer was.
pub fn menu<'a>(ide: &'a Ide, p: &'a Palette) -> Option<Element<'a, Msg>> {
    let menu = ide.menu.as_ref()?;
    let mut items = column![].spacing(1);
    for (label, item) in menu.items() {
        let danger = item == MenuItem::Delete;
        let entry = button(text(label).size(ty::BODY))
            .width(Length::Fill)
            .padding([4, 10])
            .on_press(Msg::MenuPick(item))
            .style(move |_, status| button::Style {
                background: bg(match status {
                    button::Status::Hovered => c(p.bg.hover),
                    _ => Color::TRANSPARENT,
                }),
                text_color: c(if danger { p.status.danger } else { p.text.primary }),
                border: Border { radius: 4.0.into(), ..Border::default() },
                ..button::Style::default()
            });
        items = items.push(entry);
    }
    Some(
        container(items)
            .padding(4)
            .width(250)
            .style(move |_| container::Style {
                background: bg(c(p.bg.elevated)),
                border: Border { color: c(p.border.default), width: 1.0, radius: 6.0.into() },
                ..Default::default()
            })
            .into(),
    )
}

/// The open file's folders and name, as VS Code's breadcrumb shows them.
pub fn breadcrumb(ide: &Ide) -> Option<String> {
    let path = ide.editor()?.path()?;
    let rel = host::relative(&ide.worktree, path).unwrap_or_else(|| path.display().to_string());
    Some(rel.split('/').collect::<Vec<_>>().join(" › "))
}

/// The breadcrumb for a pane of `width`: whole when wide, the file and its folder when medium,
/// nothing when compact (the tab says the file).
pub fn breadcrumb_for(ide: &Ide, width: f32) -> Option<String> {
    let whole = breadcrumb(ide)?;
    if width < COMPACT_WIDTH {
        return None;
    }
    if width < MEDIUM_WIDTH {
        let parts: Vec<&str> = whole.split(" › ").collect();
        return Some(parts[parts.len().saturating_sub(2)..].join(" › "));
    }
    Some(whole)
}

/// The one row of chrome above the text: the file tabs, the open file's path, and the buttons
/// of the panels; Ctrl+P and F1 live in the palette and the empty view's hints. A compact pane
/// keeps the icons of the buttons only.
fn bar<'a>(ide: &'a Ide, width: f32, p: &'a Palette) -> Element<'a, Msg> {
    let compact = width < COMPACT_WIDTH;
    let side = |s: Side, label: &'static str, icon: Icon| -> Element<'a, Msg> {
        let on = ide.side == Some(s);
        if compact {
            controls::icon_button(icon, Some(Msg::ShowSide(s)), on, controls::SMALL, p).into()
        } else {
            flat(label, Msg::ShowSide(s), on, p)
        }
    };
    let run = |label: &'static str, icon: Icon, msg: Msg| -> Element<'a, Msg> {
        if compact { flat_icon(icon, msg, p) } else { flat(label, msg, false, p) }
    };
    let mut line = row![container(tab_strip(ide, p)).width(Length::Fill)]
        .spacing(4)
        .align_y(iced::alignment::Vertical::Center);
    if let Some(crumb) = breadcrumb_for(ide, width) {
        line = line.push(
            text(crumb).size(ty::SMALL).color(c(p.text.tertiary)).wrapping(text::Wrapping::None),
        );
    }
    if let Some(path) = ide.previewable() {
        let preview = Msg::Preview(path);
        line = line.push(tip_on(
            run("Vista previa", Icon::FileText, preview),
            "Ver formateado, como en VS Code (Ctrl+Shift+V)",
            p,
        ));
    }
    line = line.push(
        row![
            side(Side::Explorer, "Archivos", Icon::FolderTree),
            side(Side::Search, "Buscar", Icon::Search),
            run("Commits", Icon::History, Msg::Run(Cmd::Commits)),
            run("Revisión", Icon::Diff, Msg::Run(Cmd::Review(ReviewBase::Session))),
            if compact {
                flat_icon(Icon::ArrowLeft, Msg::Run(Cmd::Terminal), p)
            } else {
                controls::labelled(
                    controls::with_icon(
                        Icon::ArrowLeft,
                        c(p.text.secondary),
                        text("Volver (Ctrl+`)").size(ty::BODY),
                    ),
                    controls::Kind::Ghost,
                    controls::SMALL,
                    Some(Msg::Run(Cmd::Terminal)),
                    p,
                )
                .into()
            },
        ]
        .spacing(2),
    );
    container(line)
        .padding(iced::Padding { right: 6.0, ..iced::Padding::ZERO })
        .width(Length::Fill)
        .style(move |_| container::Style { background: bg(c(p.bg.panel)), ..Default::default() })
        .into()
}

/// A colour per language for the explorer's file dot, as VS Code's icons tint them.
fn language_color(name: &str, p: &Palette) -> Color {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    let rgb = |r, g, b| Color::from_rgb8(r, g, b);
    match ext.as_str() {
        "rs" => rgb(0xde, 0x7a, 0x4a),
        "ts" | "tsx" | "mts" | "cts" => rgb(0x3b, 0x8e, 0xd8),
        "js" | "jsx" | "mjs" | "cjs" => rgb(0xe8, 0xc8, 0x4a),
        "py" => rgb(0x4b, 0x9b, 0xd6),
        "go" => rgb(0x2f, 0xb8, 0xc9),
        "rb" => rgb(0xcf, 0x3e, 0x3e),
        "json" | "toml" | "yaml" | "yml" => rgb(0xc9, 0xa2, 0x4b),
        "md" | "txt" => rgb(0x8a, 0x9b, 0xb0),
        "css" | "scss" => rgb(0xa0, 0x6c, 0xd5),
        "html" => rgb(0xe3, 0x6b, 0x3c),
        "sh" | "bash" | "ps1" => rgb(0x6a, 0xb0, 0x4c),
        _ => c(p.text.tertiary),
    }
}

/// The inline box where a new name is typed, Enter to make it, Esc to give up.
fn name_box<'a>(ide: &'a Ide, depth: u32, p: &'a Palette) -> Element<'a, Msg> {
    let placeholder = match ide.naming {
        Some(files::Pending::NewFolder(_)) => "Nombre de la carpeta",
        Some(files::Pending::Rename(_)) => "Nombre nuevo",
        _ => "Nombre del archivo",
    };
    container(
        row![
            Space::new().width(depth as f32 * 12.0 + 14.0),
            text_input(placeholder, &ide.name)
                .id(iced::widget::Id::new(NAME_INPUT))
                .on_input(Msg::NameInput)
                .on_submit(Msg::NameSubmit)
                .size(ty::BODY)
                .padding([2, 6])
                .style(move |_, status| controls::input(p, status)),
        ]
        .align_y(iced::alignment::Vertical::Center),
    )
    .padding([1, 8])
    .style(move |_| container::Style { background: bg(c(p.bg.selected)), ..Default::default() })
    .into()
}

fn header_button<'a>(icon: Icon, tip: &'static str, msg: Msg, p: &'a Palette) -> Element<'a, Msg> {
    tip_on(controls::icon_button(icon, Some(msg), false, 24.0, p).into(), tip, p)
}

fn explorer<'a>(ide: &'a Ide, p: &'a Palette) -> Element<'a, Msg> {
    let mut list = column![].spacing(0);
    let focused = ide.focus == Focus::Side;
    let open = ide.editor().and_then(|e| e.path()).and_then(|p| host::relative(&ide.worktree, p));
    let new_in = match &ide.naming {
        Some(files::Pending::NewFile(dir) | files::Pending::NewFolder(dir)) => Some(dir.as_str()),
        _ => None,
    };
    let renaming = match &ide.naming {
        Some(files::Pending::Rename(rel)) => Some(rel.as_str()),
        _ => None,
    };
    if new_in == Some("") {
        list = list.push(name_box(ide, 0, p));
    }
    for (i, r) in ide.rows.iter().enumerate() {
        if renaming == Some(r.path.as_str()) {
            list = list.push(name_box(ide, r.depth, p));
            continue;
        }
        let arrow = match (r.is_dir, r.expanded) {
            (true, true) => Icon::ChevronDown,
            (true, false) => Icon::ChevronRight,
            (false, _) => Icon::File,
        };
        let arrow_color = if r.is_dir { c(p.text.tertiary) } else { language_color(&r.label, p) };
        let label_color = if r.ignored {
            c(p.text.tertiary)
        } else if r.change.is_some() {
            c(p.state.needs)
        } else {
            c(p.text.primary)
        };
        let mark = r.change.as_deref().unwrap_or("");
        let line = row![
            Space::new().width(r.depth as f32 * 12.0),
            container(icons::icon(arrow, if r.is_dir { icons::TINY } else { 13.0 }, arrow_color))
                .center_x(16),
            Space::new().width(4),
            text(r.label.as_str()).size(ty::BODY).color(label_color),
            Space::new().width(Length::Fill),
            text(mark).font(MONO).size(ty::MICRO).color(c(p.state.needs)),
        ]
        .align_y(iced::alignment::Vertical::Center);
        let item = list_row(
            line.into(),
            Msg::RowClicked(r.path.clone()),
            (focused && i == ide.row_at) || open.as_deref() == Some(r.path.as_str()),
            p,
        );
        list = list.push(mouse_area(item).on_right_press(Msg::RowMenu(Some(r.path.clone()))));
        if r.is_dir && new_in == Some(r.path.as_str()) {
            list = list.push(name_box(ide, r.depth + 1, p));
        }
    }
    let name = ide
        .worktree
        .file_name()
        .map(|n| n.to_string_lossy().to_uppercase())
        .unwrap_or_else(|| "EXPLORADOR".into());
    let mut panel = column![
        container(
            row![
                text(name)
                    .size(ty::MICRO)
                    .font(UI_STRONG)
                    .color(c(p.text.tertiary))
                    .wrapping(text::Wrapping::None)
                    .width(Length::Fill),
                header_button(Icon::FilePlus, "Archivo nuevo", Msg::NewFile, p),
                header_button(Icon::FolderPlus, "Carpeta nueva", Msg::NewFolder, p),
                header_button(Icon::FoldAll, "Plegar todo", Msg::CollapseAll, p),
                header_button(Icon::Refresh, "Volver a leer la carpeta y git", Msg::ReloadTree, p),
            ]
            .spacing(2)
            .align_y(iced::alignment::Vertical::Center)
        )
        .padding([4, 6])
    ];
    if let Some(e) = &ide.tree_error {
        panel = panel.push(container(muted(e.as_str(), p)).padding([4, 10]));
    } else if ide.rows.is_empty() {
        panel = panel.push(container(muted("Leyendo el worktree…", p)).padding([4, 10]));
    }
    // The right padding keeps the change marks clear of the scrollbar. A right click on the
    // space below the rows acts on the worktree itself.
    let rows = scrollable(list.padding(iced::Padding { right: 10.0, ..iced::Padding::ZERO }))
        .height(Length::Fill);
    panel.push(mouse_area(rows).on_right_press(Msg::RowMenu(None))).into()
}

fn toggle<'a>(
    label: &'static str,
    tip: &'static str,
    on: bool,
    option: SearchOption,
    p: &'a Palette,
) -> Element<'a, Msg> {
    let b = button(container(text(label).font(MONO).size(ty::SMALL)).center(24))
        .padding(0)
        .width(24)
        .height(24)
        .on_press(Msg::SearchToggle(option))
        .style(move |_, status| controls::ghost_on(p, on, status));
    tip_on(b.into(), tip, p)
}

/// A tooltip in the window's style under `content`.
fn tip_on<'a>(
    content: Element<'a, Msg>,
    tip: impl Into<String>,
    p: &'a Palette,
) -> Element<'a, Msg> {
    let tip = container(text(tip.into()).size(ty::SMALL)).padding([4, 8]).style(move |_| {
        container::Style { text_color: Some(c(p.text.primary)), ..controls::panel(p) }
    });
    tooltip(content, tip, tooltip::Position::Bottom)
        .delay(std::time::Duration::from_millis(500))
        .into()
}

fn search_panel<'a>(ide: &'a Ide, p: &'a Palette) -> Element<'a, Msg> {
    let s = &ide.search;
    let field = text_input("Buscar en todos los archivos", &s.query)
        .id(iced::widget::Id::new(SEARCH_INPUT))
        .on_input(Msg::SearchInput)
        .size(ty::BODY)
        .padding([6, 8])
        .style(move |_, status| controls::input(p, status));
    let include = text_input("Incluir, por ejemplo *.rs", &s.include)
        .on_input(Msg::SearchInclude)
        .size(ty::SMALL)
        .padding([5, 8])
        .style(move |_, status| controls::input(p, status));
    let groups = search::group(&s.hits);
    let summary = match (&s.error, s.running) {
        (Some(e), _) => e.clone(),
        (None, true) => "Buscando…".into(),
        (None, false) if s.query.trim().is_empty() => String::new(),
        (None, false) => summary(s.hits.len(), groups.len(), s.truncated),
    };
    let needle = s.query.chars().count();
    let pattern = s.pattern();
    let mut list = column![];
    let mut drawn = 0;
    'files: for (path, hits) in &groups {
        let shown =
            host::relative(&ide.worktree, path).unwrap_or_else(|| path.display().to_string());
        list = list.push(
            container(
                row![
                    text(file_name(path)).size(ty::BODY).font(UI_STRONG),
                    text(shown).size(ty::MICRO).color(c(p.text.tertiary)),
                    Space::new().width(Length::Fill),
                    text(hits.len().to_string()).size(ty::MICRO).color(c(p.text.secondary)),
                ]
                .spacing(6),
            )
            .padding([3, 8]),
        );
        for hit in hits {
            if drawn >= s.shown {
                break 'files;
            }
            drawn += 1;
            let number = text(format!("{:>4}", hit.line))
                .font(MONO)
                .size(ty::MICRO)
                .color(c(p.text.tertiary));
            let preview = pattern.as_ref().and_then(|pat| replace::preview(&hit.text, pat));
            let line: Element<'a, Msg> = match &preview {
                Some(pieces) => row![number, replace_preview(pieces, p)].spacing(6).into(),
                None => {
                    let (before, found, after) = split_hit(&hit.text, hit.column, needle, s.regex);
                    row![
                        number,
                        row![
                            text(before).font(MONO).size(ty::SMALL).wrapping(text::Wrapping::None),
                            text(found)
                                .font(Font { weight: font::Weight::Bold, ..MONO })
                                .size(ty::SMALL)
                                .color(c(p.accent.default))
                                .wrapping(text::Wrapping::None),
                            text(after).font(MONO).size(ty::SMALL).wrapping(text::Wrapping::None),
                        ],
                    ]
                    .spacing(6)
                    .into()
                }
            };
            let at = (hit.line.saturating_sub(1) as usize, hit.column.saturating_sub(1) as usize);
            let open = list_row(line, Msg::Open(hit.path.clone(), Some(at)), false, p);
            list = list.push(if preview.is_some() {
                row![
                    open,
                    flat("Reemplazar", Msg::ReplaceHit(hit.path.clone(), hit.line), false, p)
                ]
                .align_y(iced::alignment::Vertical::Center)
                .into()
            } else {
                open
            });
        }
    }
    let hidden = s.hits.len().saturating_sub(s.shown);
    if hidden > 0 {
        let more = hidden.min(SHOW_MORE);
        list = list.push(
            container(flat(format!("Mostrar {more} resultados más"), Msg::SearchMore, false, p))
                .padding([4, 8]),
        );
    }
    column![
        container(text("BUSCAR").size(ty::MICRO).font(UI_STRONG).color(c(p.text.tertiary)))
            .padding([6, 10]),
        container(
            column![
                row![
                    field,
                    toggle("Aa", "Distinguir mayúsculas", s.case, SearchOption::Case, p),
                    toggle("ab", "Palabra completa", s.word, SearchOption::Word, p),
                    toggle(".*", "Expresión regular", s.regex, SearchOption::Regex, p),
                ]
                .spacing(3)
                .align_y(iced::alignment::Vertical::Center),
                replace_box(ide, p),
                include,
                scope(ide, p),
                muted(summary, p),
            ]
            .spacing(4)
        )
        .padding([0, 8]),
        scrollable(list).height(Length::Fill),
    ]
    .spacing(4)
    .into()
}

/// The replace box under the search box, or the button that opens it.
fn replace_box<'a>(ide: &'a Ide, p: &'a Palette) -> Element<'a, Msg> {
    let Some(with) = &ide.search.replace else {
        return row![flat("Reemplazar…", Msg::SearchReplaceToggle, false, p)].into();
    };
    let field = text_input("Reemplazar con ($1 para un grupo)", with)
        .id(iced::widget::Id::new(REPLACE_INPUT))
        .on_input(Msg::SearchReplaceInput)
        .on_submit(Msg::ReplaceAll)
        .size(13)
        .padding([6, 8])
        .style(move |_, status| controls::input(p, status));
    let any = !ide.search.hits.is_empty();
    let all = controls::labelled(
        text("Reemplazar todo").size(12).font(UI),
        controls::Kind::Secondary,
        controls::SMALL,
        any.then_some(Msg::ReplaceAll),
        p,
    );
    row![field, all, flat_icon(Icon::Close, Msg::SearchReplaceToggle, p)]
        .spacing(3)
        .align_y(iced::alignment::Vertical::Center)
        .into()
}

/// A hit's line as the replace leaves it: each match struck out, its replacement after it.
fn replace_preview<'a>(pieces: &[replace::Piece], p: &'a Palette) -> Element<'a, Msg> {
    let spans: Vec<text::Span<'a, std::convert::Infallible, Font>> = pieces
        .iter()
        .map(|piece| match piece {
            replace::Piece::Same(t) => text::Span::new(t.clone()).font(MONO),
            replace::Piece::Removed(t) => {
                text::Span::new(t.clone()).font(MONO).strikethrough(true).color(c(p.text.tertiary))
            }
            replace::Piece::Added(t) => text::Span::new(t.clone())
                .font(Font { weight: font::Weight::Bold, ..MONO })
                .color(c(p.accent.default)),
        })
        .collect();
    iced::widget::rich_text(spans)
        .on_link_click(iced::never)
        .size(12)
        .wrapping(text::Wrapping::None)
        .into()
}

/// "1 resultado", "12 resultados en 3 archivos", "más de 2000 ...", as the GTK panel says it.
pub fn summary(hits: usize, files: usize, truncated: bool) -> String {
    let more = if truncated { "más de " } else { "" };
    match (hits, files) {
        (0, _) => "Sin resultados".to_string(),
        (1, _) => "1 resultado".to_string(),
        (n, 1) => format!("{more}{n} resultados en 1 archivo"),
        (n, f) => format!("{more}{n} resultados en {f} archivos"),
    }
}

/// A hit's line cut around its match, with the leading indentation dropped, for drawing the
/// match in bold. A regex match has no known length, so only its start is marked.
pub fn split_hit(line: &str, column: u32, needle: usize, regex: bool) -> (String, String, String) {
    let chars: Vec<char> = line.chars().collect();
    let len = if regex { 0 } else { needle };
    let Some((start, end)) = search::highlight_span(line, column, len) else {
        return (line.trim().to_string(), String::new(), String::new());
    };
    let indent = chars.iter().take_while(|c| c.is_whitespace()).count().min(start);
    let end = end.min(chars.len());
    let part = |a: usize, b: usize| chars[a.min(b)..b].iter().collect::<String>();
    (part(indent, start), part(start, end), part(end, chars.len()).trim_end().to_string())
}

/// The folder the search is limited to, with the way back to the whole worktree.
fn scope<'a>(ide: &'a Ide, p: &'a Palette) -> Element<'a, Msg> {
    let Some(folder) = &ide.search.inside else { return Space::new().into() };
    row![
        text(format!("En {folder}")).size(ty::SMALL).color(c(p.text.secondary)),
        Space::new().width(Length::Fill),
        flat("Buscar en todo el worktree", Msg::SearchIn(None), false, p),
    ]
    .align_y(iced::alignment::Vertical::Center)
    .into()
}

fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn commits_panel<'a>(ide: &'a Ide, p: &'a Palette) -> Element<'a, Msg> {
    let review = |base: ReviewBase| flat(base_label(&base), Msg::Run(Cmd::Review(base)), false, p);
    let mut list = column![];
    match &ide.commits {
        None => list = list.push(container(muted("Leyendo los commits…", p)).padding([4, 10])),
        Some(commits) if commits.is_empty() => {
            list = list.push(container(muted("Sin commits", p)).padding([4, 10]));
        }
        Some(commits) => {
            let filter = ide.commit_filter.to_lowercase();
            let shown = commits.iter().filter(|c| {
                filter.is_empty()
                    || c.subject.to_lowercase().contains(&filter)
                    || c.author.to_lowercase().contains(&filter)
            });
            for commit in shown {
                let line = column![
                    text(commit.subject.as_str()).size(ty::BODY),
                    row![
                        text(commit.short.as_str())
                            .font(MONO)
                            .size(ty::MICRO)
                            .color(c(p.accent.default)),
                        text(commit.author.as_str()).size(ty::MICRO).color(c(p.text.secondary)),
                        text(commit.when.as_str()).size(ty::MICRO).color(c(p.text.tertiary)),
                    ]
                    .spacing(6),
                ];
                let base = ReviewBase::Commit { sha: commit.sha.clone() };
                list = list.push(list_row(line.into(), Msg::Run(Cmd::Review(base)), false, p));
            }
        }
    }
    column![
        container(text("COMMITS Y RAMA").size(ty::MICRO).font(UI_STRONG).color(c(p.text.tertiary)))
            .padding([6, 10]),
        container(
            row![
                review(ReviewBase::Session),
                review(ReviewBase::Uncommitted),
                review(ReviewBase::Staged),
                review(ReviewBase::Branch)
            ]
            .spacing(2)
        )
        .padding([0, 6]),
        container(
            row![
                text_input("Filtrar por mensaje o autor", &ide.commit_filter)
                    .on_input(Msg::CommitFilter)
                    .size(ty::SMALL)
                    .padding([5, 8])
                    .style(move |_, status| controls::input(p, status)),
                tip_on(
                    flat_icon(Icon::Refresh, Msg::CommitsReload, p),
                    "Volver a leer el historial",
                    p
                ),
            ]
            .spacing(4)
            .align_y(iced::alignment::Vertical::Center)
        )
        .padding([0, 8]),
        container(muted(
            format!("los últimos {} commits", ide.commits.as_ref().map_or(0, Vec::len)),
            p
        ))
        .padding([0, 10]),
        scrollable(list).height(Length::Fill),
    ]
    .spacing(4)
    .into()
}

/// The open files; the reviews are tabs of the pane's strip.
fn tab_strip<'a>(ide: &'a Ide, p: &'a Palette) -> Element<'a, Msg> {
    let mut strip = row![].spacing(1);
    let shown = ide.file_at();
    // Two open files of one name show as much of their folders as tells them apart.
    let paths: Vec<_> = ide
        .tabs
        .iter()
        .map(|t| match t {
            Tab::File(e) => e.path().map(std::path::Path::to_path_buf),
            Tab::Review(_) => None,
        })
        .collect();
    let titles = crate::app::tabs::titles(&paths);
    for (i, tab) in ide.tabs.iter().enumerate() {
        if matches!(tab, Tab::Review(_)) {
            continue;
        }
        let active = Some(i) == shown;
        let dirty = matches!(tab, Tab::File(e) if e.is_dirty());
        let mark: Element<'a, Msg> = match dirty {
            // An unsaved file keeps its dot until the pointer offers to close it.
            true => text("●").size(ty::SMALL).color(c(p.text.tertiary)).into(),
            false => icons::icon(Icon::Close, icons::TINY, c(p.text.tertiary)).into(),
        };
        let close = button(mark).padding([2, 2]).on_press(Msg::CloseTab(tab.key())).style(
            move |_, status| button::Style {
                border: Border { radius: 4.0.into(), ..Border::default() },
                ..controls::ghost(p, status)
            },
        );
        let label = row![
            text(titles.get(i).cloned().flatten().unwrap_or_else(|| tab.title()))
                .size(ty::BODY)
                .font(if active { UI_STRONG } else { UI }),
            tip_on(close.into(), "Cerrar", p),
        ]
        .spacing(6)
        .align_y(iced::alignment::Vertical::Center);
        let full = match tab {
            Tab::File(e) => e.path().map(|p| p.display().to_string()).unwrap_or_default(),
            Tab::Review(_) => tab.title(),
        };
        let tab_button = button(label).padding([4, 10]).on_press(Msg::SelectTab(tab.key())).style(
            move |_, status| button::Style {
                background: bg(match status {
                    _ if active => c(p.bg.base),
                    button::Status::Hovered => c(p.bg.hover),
                    _ => c(p.bg.panel),
                }),
                text_color: c(if active { p.text.primary } else { p.text.secondary }),
                border: Border {
                    color: if active { c(p.accent.default) } else { Color::TRANSPARENT },
                    width: if active { 1.0 } else { 0.0 },
                    radius: 0.0.into(),
                },
                ..button::Style::default()
            },
        );
        strip = strip.push(tip_on(tab_button.into(), full, p));
    }
    container(scrollable(strip).direction(scrollable::Direction::Horizontal(
        scrollable::Scrollbar::new().width(2).scroller_width(2),
    )))
    .width(Length::Fill)
    .style(move |_| container::Style { background: bg(c(p.bg.panel)), ..Default::default() })
    .into()
}

fn body<'a>(ide: &'a Ide, p: &'a Palette) -> Element<'a, Msg> {
    let focused = ide.focus == Focus::Editor && ide.quick.is_none();
    match ide.file_at().and_then(|at| ide.tabs.get(at)) {
        Some(Tab::File(editor)) => hangar_editor::view(editor, focused).map(Msg::Editor),
        Some(Tab::Review(_)) | None => container(
            column![
                text("Nada abierto").size(ty::HEADING).font(UI_STRONG),
                muted("Ctrl+P ir al archivo · F1 comandos · Ctrl+Shift+F buscar en la carpeta", p),
                muted("Ctrl+Shift+G revisión de lo que cambió la sesión · Ctrl+` la terminal", p),
            ]
            .spacing(8)
            .align_x(iced::alignment::Horizontal::Center),
        )
        .center(Length::Fill)
        .into(),
    }
}

/// A review on its own page; a compact pane drops the "desde…" words and "Volver a leer".
fn review_body<'a>(
    review: &'a Review,
    focused: bool,
    width: f32,
    p: &'a Palette,
) -> Element<'a, Msg> {
    let compact = width < COMPACT_WIDTH;
    let pick = |base: ReviewBase| {
        let on = base == review.base;
        flat(base_label(&base), Msg::Run(Cmd::Review(base)), on, p)
    };
    let from = match review.from {
        Some(ReviewFrom::SessionStart) => "desde el commit en que empezó la sesión",
        Some(ReviewFrom::BranchBase) => "desde donde la rama salió de la principal",
        _ => "",
    };
    let mut line = row![
        pick(ReviewBase::Session),
        pick(ReviewBase::Uncommitted),
        pick(ReviewBase::Staged),
        pick(ReviewBase::Branch),
    ]
    .spacing(4)
    .align_y(iced::alignment::Vertical::Center);
    if !compact {
        line = line.push(muted(from, p)).push(Space::new().width(Length::Fill)).push(flat(
            "Volver a leer",
            Msg::Run(Cmd::Review(review.base.clone())),
            false,
            p,
        ));
    }
    let switcher = container(scrollable(line).direction(scrollable::Direction::Horizontal(
        scrollable::Scrollbar::new().width(2).scroller_width(2),
    )))
    .padding([2, 8])
    .width(Length::Fill);
    let content: Element<'a, Msg> = match (&review.view, &review.error) {
        (_, Some(e)) => container(muted(e.as_str(), p)).center(Length::Fill).into(),
        (None, None) => container(muted("Leyendo los cambios…", p)).center(Length::Fill).into(),
        (Some(view), None) if view.files().is_empty() => {
            container(muted("Nada cambió todavía", p)).center(Length::Fill).into()
        }
        (Some(view), None) => diff_view::view(view, focused).map(Msg::Diff),
    };
    column![switcher, content].into()
}

fn quick_box<'a>(ide: &'a Ide, p: &'a Palette) -> Element<'a, Msg> {
    let Some(quick) = &ide.quick else { return Space::new().into() };
    let field = text_input(
        "Parte del nombre o de la ruta · > comandos · : línea · @ símbolo · # proyecto",
        &quick.text,
    )
    .id(iced::widget::Id::new(QUICK_INPUT))
    .on_input(Msg::QuickInput)
    .on_submit(Msg::QuickSubmit)
    .size(ty::READ)
    .padding([8, 10])
    .style(move |_, status| controls::input(p, status));
    let mut list = column![];
    match palette::mode(&quick.text) {
        Mode::Files(_) => {
            for (i, rel) in quick.files.iter().enumerate().take(QUICK_ROWS.max(quick.at + 1)) {
                let path = Path::new(rel);
                let folder = path.parent().map(|f| f.display().to_string()).unwrap_or_default();
                let line = row![
                    text(file_name(path)).size(ty::BODY),
                    text(folder).size(ty::MICRO).color(c(p.text.tertiary)),
                ]
                .spacing(8)
                .align_y(iced::alignment::Vertical::Center);
                list = list.push(list_row(line.into(), Msg::QuickPick(i), i == quick.at, p));
            }
            if quick.files.is_empty() && !quick.text.trim().is_empty() {
                list = list.push(container(muted("Ningún archivo coincide", p)).padding([4, 8]));
            }
            list = list.push(
                container(muted(format!("{} archivos en el worktree", quick.total), p))
                    .padding([2, 8]),
            );
        }
        Mode::Commands(filter) => {
            for (i, e) in
                palette::commands(filter).into_iter().enumerate().take(QUICK_ROWS.max(quick.at + 1))
            {
                let line = row![
                    text(e.label).size(ty::BODY),
                    Space::new().width(Length::Fill),
                    text(e.keys).font(ty::UI).size(ty::MICRO).color(c(p.text.tertiary)),
                ]
                .align_y(iced::alignment::Vertical::Center);
                list = list.push(list_row(line.into(), Msg::QuickPick(i), i == quick.at, p));
            }
        }
        Mode::Line(target) => {
            let words = match palette::line_target(target) {
                Some((line, _)) => format!("Ir a la línea {}", line + 1),
                None => "Escribí el número de línea".into(),
            };
            list =
                list.push(list_row(text(words).size(ty::BODY).into(), Msg::QuickSubmit, true, p));
        }
        Mode::Workspace(query) => {
            for (i, s) in quick.symbols.iter().enumerate().take(QUICK_ROWS.max(quick.at + 1)) {
                let path = host::relative(&ide.worktree, &s.place.path)
                    .unwrap_or_else(|| s.place.path.display().to_string());
                let line = row![
                    text(s.name.as_str()).size(ty::BODY),
                    text(s.container.clone().unwrap_or_default())
                        .size(ty::MICRO)
                        .color(c(p.text.secondary)),
                    Space::new().width(Length::Fill),
                    text(format!("{path}:{}", s.place.span.start.line + 1))
                        .size(ty::MICRO)
                        .color(c(p.text.tertiary)),
                ]
                .spacing(8)
                .align_y(iced::alignment::Vertical::Center);
                list = list.push(list_row(line.into(), Msg::QuickPick(i), i == quick.at, p));
            }
            let words = match (query.is_empty(), quick.symbols.is_empty()) {
                (true, _) => "Escribí parte del nombre de un símbolo del proyecto",
                (false, true) => "Ningún símbolo coincide",
                (false, false) if quick.from_index => "Del índice de nombres de Hangar",
                _ => "",
            };
            if !words.is_empty() {
                list = list.push(container(muted(words, p)).padding([2, 8]));
            }
        }
        Mode::Symbols(_) => {
            list = list.push(list_row(
                text("Ir a un símbolo del archivo").size(ty::BODY).into(),
                Msg::QuickSubmit,
                true,
                p,
            ));
        }
    }
    let boxed = container(column![field, scrollable(list).height(Length::Shrink)].spacing(4))
        .width(640)
        .max_height(460)
        .padding(6)
        .style(move |_| container::Style {
            background: bg(c(p.bg.elevated)),
            border: Border { color: c(p.border.default), width: 1.0, radius: 6.0.into() },
            ..Default::default()
        });
    mouse_area(
        container(opaque(boxed))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(iced::alignment::Horizontal::Center)
            .padding(iced::Padding { top: 36.0, ..iced::Padding::ZERO }),
    )
    .on_press(Msg::Escape)
    .into()
}
