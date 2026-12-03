//! The `hangar` fences of an answer drawn as what they describe: option cards, KPI tiles,
//! charts, flow diagrams, checklists, timelines, notes, key/value cards, JSON trees, diffs,
//! pictures, folder trees and progress bars. Reading and checking the JSON is
//! [`hangar_chat::components`]; this module only builds widgets, in the chat's palette.
//!
//! A block is parsed once and kept, as `code.rs` keeps coloured runs, so a frame only looks
//! it up. What the drawing remembers (folded JSON branches, an opened diff, pictures read
//! from disk) lives here too, on the window's thread, and changes through [`Msg`].

use hangar_chat::components::{
    self as model, Bar, Body, Chart, ChartKind, Choice, Component, DiffMark, DiffRow, Event, Flow,
    JsonKind, JsonRow, Source, Stat, Status, Step, Tone, TreeRow,
};
use iced::advanced::text::Alignment as TextAlign;
use iced::alignment::Vertical;
use iced::widget::canvas::{self, Geometry, Path as Shape, Stroke};
use iced::widget::{
    Space, button, canvas as canvas_widget, column, container, image, mouse_area, pin,
    progress_bar, row, rule, scrollable, sensor, stack, text,
};
use iced::{
    Background, Border, Color, Element, Font, Length, Point, Radians, Rectangle, Renderer, Size,
    Theme, Vector, mouse,
};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::controls::{self, color};
use crate::icons::{self, Icon};
use crate::terminal_view::MONO;
use crate::tokens::Theme as Palette;
use crate::typography as ty;

/// Blocks kept parsed before the cache starts over.
const CACHED_BLOCKS: usize = 400;
/// Pictures kept read before the cache starts over.
const CACHED_PICTURES: usize = 48;
/// A diff longer than this shows its first lines and a button for the rest.
const DIFF_FOLDED: usize = 40;
/// JSON branches this deep or deeper start folded.
const JSON_OPEN_DEPTH: usize = 2;
/// Width of an option card and of a KPI tile.
const CARD_WIDTH: f32 = 236.0;
const TILE_WIDTH: f32 = 168.0;
/// The plot of a bar, line or area chart, and the side of a pie.
const CHART_HEIGHT: f32 = 220.0;
const PIE_SIDE: f32 = 190.0;
/// A flow node's box, and the room between layers and between nodes of one layer.
const NODE_WIDTH: f32 = 150.0;
const NODE_HEIGHT: f32 = 44.0;
const LAYER_GAP: f32 = 64.0;
const NODE_GAP: f32 = 18.0;
/// The tallest a picture draws inside an answer; a click opens it large.
const PICTURE_HEIGHT: f32 = 320.0;

/// What a component's widgets ask the window for.
#[derive(Clone, Debug)]
pub enum Msg {
    /// Fold or unfold a part of block `.0`: a JSON branch by its row, a diff by `usize::MAX`.
    Fold(u64, usize),
    /// A picture came into view and has not been read yet.
    Load(PathBuf),
    /// A picture was read off the window's thread; `None` when it is missing or unreadable.
    Read(PathBuf, Option<image::Handle>),
    /// A web picture or link to open in the browser.
    Open(String),
    /// A picture clicked, to show large.
    View(image::Handle),
}

/// What the window does after [`update`].
#[derive(Debug)]
pub enum Action {
    None,
    /// Read this picture on a worker thread and hand [`read_picture`]'s message back.
    Read(PathBuf),
    Open(String),
    View(image::Handle),
}

#[derive(Clone, Debug)]
enum Picture {
    Loading,
    Ready(image::Handle),
    Missing,
}

thread_local! {
    static PARSED: RefCell<HashMap<u64, Option<Rc<Component>>>> = RefCell::new(HashMap::new());
    /// Parts drawn the other way from their default: folded JSON that starts open and the
    /// reverse, opened diffs.
    static TOGGLED: RefCell<HashSet<(u64, usize)>> = RefCell::new(HashSet::new());
    static PICTURES: RefCell<HashMap<PathBuf, Picture>> = RefCell::new(HashMap::new());
}

/// The component a fence holds, parsed once per body, with the key its state is kept under.
pub fn parsed(language: &str, body: &str) -> Option<(u64, Rc<Component>)> {
    if !language.trim().eq_ignore_ascii_case(model::LANGUAGE) {
        return None;
    }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    body.hash(&mut hasher);
    let key = hasher.finish();
    let found = PARSED.with(|cache| cache.borrow().get(&key).cloned());
    let component = match found {
        Some(component) => component,
        None => {
            let read = model::parse(language, body).map(Rc::new);
            PARSED.with(|cache| {
                let mut cache = cache.borrow_mut();
                if cache.len() >= CACHED_BLOCKS {
                    cache.clear();
                }
                cache.insert(key, read.clone());
            });
            read
        }
    };
    component.map(|c| (key, c))
}

pub fn update(msg: Msg) -> Action {
    match msg {
        Msg::Fold(block, part) => {
            TOGGLED.with(|toggled| {
                let mut toggled = toggled.borrow_mut();
                if !toggled.remove(&(block, part)) {
                    toggled.insert((block, part));
                }
            });
            Action::None
        }
        Msg::Load(path) => {
            let fresh = PICTURES.with(|pictures| {
                let mut pictures = pictures.borrow_mut();
                if pictures.contains_key(&path) {
                    return false;
                }
                if pictures.len() >= CACHED_PICTURES {
                    pictures.clear();
                }
                pictures.insert(path.clone(), Picture::Loading);
                true
            });
            if fresh { Action::Read(path) } else { Action::None }
        }
        Msg::Read(path, handle) => {
            let picture = handle.map_or(Picture::Missing, Picture::Ready);
            PICTURES.with(|pictures| pictures.borrow_mut().insert(path, picture));
            Action::None
        }
        Msg::Open(url) => Action::Open(url),
        Msg::View(handle) => Action::View(handle),
    }
}

/// Reads a picture's file; runs on a worker thread.
pub fn read_picture(path: PathBuf) -> Msg {
    let handle = picture_bytes(&path).map(image::Handle::from_bytes);
    Msg::Read(path, handle)
}

/// The largest picture file a component reads.
const PICTURE_BYTES: u64 = 20 * 1024 * 1024;

/// The bytes of the picture file at `path`, read only when it is a plain file of this machine
/// and not too large: the path comes from the model's text, and a share on another machine
/// would get the user's Windows credentials, a device would never end.
fn picture_bytes(path: &Path) -> Option<Vec<u8>> {
    if hangar_core::links::remote(path) {
        return None;
    }
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > PICTURE_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(
        &mut std::io::Read::take(std::fs::File::open(path).ok()?, PICTURE_BYTES + 1),
        &mut bytes,
    )
    .ok()?;
    (bytes.len() as u64 <= PICTURE_BYTES).then_some(bytes)
}

fn toggled(block: u64, part: usize) -> bool {
    TOGGLED.with(|toggled| toggled.borrow().contains(&(block, part)))
}

/// A `hangar` fence drawn as its component, or `None` to draw it as code.
pub fn view<'a, M: Clone + 'a>(
    language: &str,
    body: &str,
    cwd: &Path,
    p: &'a Palette,
    wrap: impl Fn(Msg) -> M + Clone + 'a,
) -> Option<Element<'a, M>> {
    let (key, component) = parsed(language, body)?;
    let drawn: Element<'a, M> = match &component.body {
        Body::Options(options) => options_view(options, p),
        Body::Stats(items) => stats_view(items, p),
        Body::Chart(chart) => chart_view(chart, component.clone(), p),
        Body::Flow(flow) => flow_view(flow, component.clone(), p),
        Body::Steps(steps) => steps_view(steps, p),
        Body::Timeline(events) => timeline_view(events, p),
        Body::Callout { tone, text } => {
            return Some(callout(*tone, text, component.title.as_deref(), p));
        }
        Body::Kv(rows) => kv_view(rows, p),
        Body::Json(rows) => json_view(key, rows, p, wrap),
        Body::Diff { path, lines } => diff_view(key, path.as_deref(), lines, p, wrap),
        Body::Image { source, caption } => picture_view(source, caption.as_deref(), cwd, p, wrap),
        Body::Tree(rows) => tree_view(rows, p),
        Body::Progress(bars) => progress_view(bars, p),
    };
    let mut card = column![].spacing(10).width(Length::Fill);
    if let Some(title) = &component.title {
        card = card.push(
            text(title.clone()).size(ty::READ).font(ty::UI_STRONG).color(color(p.text.primary)),
        );
    }
    card = card.push(drawn);
    if component.clipped > 0 {
        let said = match component.clipped {
            1 => "1 elemento más no se muestra".to_string(),
            n => format!("{n} elementos más no se muestran"),
        };
        card = card.push(text(said).size(ty::MICRO).color(color(p.text.tertiary)));
    }
    Some(
        container(card)
            .padding([12, 14])
            .width(Length::Fill)
            .style(move |_| frame(p, color(p.border.subtle)))
            .into(),
    )
}

fn frame(p: &Palette, edge: Color) -> container::Style {
    container::Style {
        background: Some(Background::Color(color(p.bg.panel))),
        border: Border { color: edge, width: 1.0, radius: 8.0.into() },
        ..container::Style::default()
    }
}

/// A tone in the palette's colours.
fn tone(p: &Palette, tone: Tone) -> Color {
    color(match tone {
        Tone::Info => p.accent.default,
        Tone::Ok => p.state.working,
        Tone::Warn => p.state.needs,
        Tone::Danger => p.status.danger,
        Tone::Neutral => p.text.secondary,
    })
}

/// The `at`-th series' colour, from the palette's tones.
fn series(p: &Palette, at: usize) -> Color {
    let tones = [
        p.accent.default,
        p.state.working,
        p.state.needs,
        p.state.paused,
        p.status.danger,
        p.accent.hover,
        p.text.secondary,
        p.border.strong,
    ];
    color(tones[at % tones.len()])
}

fn faded(c: Color, a: f32) -> Color {
    Color { a, ..c }
}

/// A box filled with `c` faded, its edge `c` a little stronger.
fn tinted(c: Color, radius: f32) -> container::Style {
    container::Style {
        background: Some(Background::Color(faded(c, 0.12))),
        border: Border { color: faded(c, 0.45), width: 1.0, radius: radius.into() },
        ..container::Style::default()
    }
}

fn words<'a>(said: &str, size: f32, tint: Color) -> text::Text<'a> {
    text(said.to_string()).size(size).color(tint).wrapping(text::Wrapping::WordOrGlyph)
}

fn options_view<'a, M: Clone + 'a>(options: &[Choice], p: &'a Palette) -> Element<'a, M> {
    let cards = options.iter().map(|o| {
        let mut card = column![].spacing(8);
        let mut head = row![words(&o.name, ty::READ, color(p.text.primary)).font(ty::UI_STRONG)]
            .spacing(8)
            .align_y(iced::Alignment::Center);
        if o.recommended {
            let badge = container(
                text("Recomendada")
                    .size(ty::TINY)
                    .font(ty::UI_MEDIUM)
                    .color(color(p.accent.default)),
            )
            .padding([2, 6])
            .style(move |_| container::Style {
                background: Some(Background::Color(color(p.accent.soft))),
                border: Border { radius: 4.0.into(), ..Border::default() },
                ..container::Style::default()
            });
            head = head.push(badge);
        }
        card = card.push(head);
        if let Some(summary) = &o.summary {
            card = card.push(words(summary, ty::BODY, color(p.text.secondary)));
        }
        let point = |mark: Icon, tint: Color, said: &String| -> Element<'a, M> {
            row![
                container(icons::icon(mark, icons::TINY, tint)).padding([3, 0]),
                words(said, ty::SMALL, color(p.text.primary))
            ]
            .spacing(6)
            .into()
        };
        if !o.pros.is_empty() {
            let good = color(p.state.working);
            card = card.push(column(o.pros.iter().map(|s| point(Icon::Check, good, s))).spacing(3));
        }
        if !o.cons.is_empty() {
            let bad = color(p.status.danger);
            card = card.push(column(o.cons.iter().map(|s| point(Icon::Close, bad, s))).spacing(3));
        }
        if let Some(cost) = &o.cost {
            card = card.push(
                row![
                    text("Costo").size(ty::MICRO).color(color(p.text.tertiary)),
                    words(cost, ty::SMALL, color(p.text.primary)).font(ty::UI_MEDIUM)
                ]
                .spacing(6)
                .align_y(iced::Alignment::Center),
            );
        }
        let edge = if o.recommended { color(p.accent.default) } else { color(p.border.default) };
        let width = if o.recommended { 1.5 } else { 1.0 };
        container(card)
            .padding(12)
            .width(Length::Fixed(CARD_WIDTH))
            .style(move |_| container::Style {
                background: Some(Background::Color(color(p.bg.elevated))),
                border: Border { color: edge, width, radius: 8.0.into() },
                ..container::Style::default()
            })
            .into()
    });
    row(cards).spacing(10).wrap().vertical_spacing(10).into()
}

fn stats_view<'a, M: Clone + 'a>(items: &[Stat], p: &'a Palette) -> Element<'a, M> {
    let tiles = items.iter().map(|s| {
        let dot = container(Space::new().width(6).height(6)).style({
            let c = tone(p, s.tone);
            move |_| container::Style {
                background: Some(Background::Color(c)),
                border: Border { radius: 3.0.into(), ..Border::default() },
                ..container::Style::default()
            }
        });
        let mut label = row![].spacing(6).align_y(iced::Alignment::Center);
        if s.tone != Tone::Neutral {
            label = label.push(dot);
        }
        label = label.push(words(&s.label, ty::SMALL, color(p.text.tertiary)));
        let mut tile =
            column![label, words(&s.value, 22.0, color(p.text.primary)).font(ty::UI_STRONG)]
                .spacing(4);
        if let Some(delta) = &s.delta {
            let tint = match s.delta_tone() {
                Tone::Neutral => color(p.text.secondary),
                other => tone(p, other),
            };
            tile = tile.push(words(delta, ty::SMALL, tint).font(ty::UI_MEDIUM));
        }
        container(tile)
            .padding([10, 12])
            .width(Length::Fixed(TILE_WIDTH))
            .style(move |_| container::Style {
                background: Some(Background::Color(color(p.bg.elevated))),
                border: Border { color: color(p.border.subtle), width: 1.0, radius: 8.0.into() },
                ..container::Style::default()
            })
            .into()
    });
    row(tiles).spacing(10).wrap().vertical_spacing(10).into()
}

fn swatch<'a, M: 'a>(c: Color) -> Element<'a, M> {
    container(Space::new().width(10).height(10))
        .style(move |_| container::Style {
            background: Some(Background::Color(c)),
            border: Border { radius: 2.0.into(), ..Border::default() },
            ..container::Style::default()
        })
        .into()
}

fn chart_view<'a, M: Clone + 'a>(
    chart: &Chart,
    component: Rc<Component>,
    p: &'a Palette,
) -> Element<'a, M> {
    let plot = ChartPlot { component, palette: p.clone() };
    let unit = chart.unit.clone().map(|u| format!(" {u}")).unwrap_or_default();
    if matches!(chart.kind, ChartKind::Pie | ChartKind::Donut) {
        let values = chart.series.first().map(|s| s.values.as_slice()).unwrap_or_default();
        let shares = model::shares(values);
        let legend = chart.labels.iter().zip(values).enumerate().map(|(at, (label, value))| {
            let share = shares.get(at).copied().unwrap_or(0.0) * 100.0;
            row![
                swatch(series(p, at)),
                words(label, ty::SMALL, color(p.text.primary)).width(Length::Fill),
                text(format!("{}{unit}", model::short_number(*value)))
                    .size(ty::SMALL)
                    .font(ty::UI_MEDIUM)
                    .color(color(p.text.primary)),
                text(format!("{share:.0} %")).size(ty::SMALL).color(color(p.text.tertiary)),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center)
            .into()
        });
        return row![
            canvas_widget(plot).width(PIE_SIDE).height(PIE_SIDE),
            column(legend).spacing(6).width(Length::Fill)
        ]
        .spacing(18)
        .align_y(iced::Alignment::Center)
        .into();
    }
    let mut legend: Vec<Element<'a, M>> = chart
        .series
        .iter()
        .enumerate()
        .map(|(at, s)| {
            row![
                swatch(series(p, at)),
                text(s.name.clone()).size(ty::SMALL).color(color(p.text.secondary))
            ]
            .spacing(6)
            .align_y(iced::Alignment::Center)
            .into()
        })
        .collect();
    if !unit.is_empty() {
        legend.push(text(format!("en{unit}")).size(ty::SMALL).color(color(p.text.tertiary)).into());
    }
    let legend = row(legend).spacing(14).wrap().vertical_spacing(4);
    column![canvas_widget(plot).width(Length::Fill).height(CHART_HEIGHT), legend].spacing(8).into()
}

/// A chart's plot, drawn from its component on every frame: a few hundred shapes at most.
struct ChartPlot {
    component: Rc<Component>,
    palette: Palette,
}

impl<M> canvas::Program<M> for ChartPlot {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        if let Body::Chart(chart) = &self.component.body {
            match chart.kind {
                ChartKind::Pie | ChartKind::Donut => pie(&mut frame, chart, &self.palette),
                _ => plot(&mut frame, chart, &self.palette),
            }
        }
        vec![frame.into_geometry()]
    }
}

fn label(
    frame: &mut canvas::Frame,
    said: String,
    at: Point,
    tint: Color,
    x: TextAlign,
    y: Vertical,
) {
    frame.fill_text(canvas::Text {
        content: said,
        position: at,
        color: tint,
        size: 10.5.into(),
        font: ty::UI,
        align_x: x,
        align_y: y,
        ..canvas::Text::default()
    });
}

fn plot(frame: &mut canvas::Frame, chart: &Chart, p: &Palette) {
    let size = frame.size();
    let (left, right, top, bottom) = (44.0, 8.0, 10.0, 22.0);
    let (w, h) = (size.width - left - right, size.height - top - bottom);
    let points = chart.labels.len();
    if w <= 10.0 || h <= 10.0 || points == 0 {
        return;
    }
    let from_zero = matches!(chart.kind, ChartKind::Bar | ChartKind::Area);
    let axis =
        model::axis(chart.series.iter().flat_map(|s| s.values.iter().copied()), from_zero, 5);
    let y_of = |v: f64| top + h - (axis.place(v) as f32) * h;
    let faint = color(p.text.tertiary);
    for tick in &axis.ticks {
        let y = y_of(*tick);
        let grid = Shape::line(Point::new(left, y), Point::new(left + w, y));
        frame.stroke(&grid, Stroke::default().with_width(1.0).with_color(color(p.border.subtle)));
        let at = Point::new(left - 6.0, y);
        label(frame, model::short_number(*tick), at, faint, TextAlign::Right, Vertical::Center);
    }
    let slot = w / points as f32;
    // Every label when they fit, else every n-th so they never overlap.
    let every = ((points as f32 * 56.0) / w).ceil().max(1.0) as usize;
    for (at, name) in chart.labels.iter().enumerate().step_by(every) {
        let x = left + slot * (at as f32 + 0.5);
        let short: String = name.chars().take(12).collect();
        label(frame, short, Point::new(x, top + h + 6.0), faint, TextAlign::Center, Vertical::Top);
    }
    let zero = y_of(0.0f64.clamp(axis.lo, axis.hi));
    let show_values = points * chart.series.len() <= 24;
    match chart.kind {
        ChartKind::Bar => {
            let group = slot * 0.72;
            let bar = group / chart.series.len().max(1) as f32;
            for (si, s) in chart.series.iter().enumerate() {
                let tint = series(p, si);
                for (at, v) in s.values.iter().enumerate() {
                    let x = left + slot * at as f32 + (slot - group) / 2.0 + bar * si as f32;
                    let y = y_of(*v);
                    let (y0, y1) = (y.min(zero), y.max(zero));
                    let shape = Shape::rounded_rectangle(
                        Point::new(x + 1.0, y0),
                        Size::new((bar - 2.0).max(1.0), (y1 - y0).max(1.0)),
                        2.0.into(),
                    );
                    frame.fill(&shape, tint);
                    if show_values {
                        let above = Point::new(x + bar / 2.0, y0 - 3.0);
                        let said = model::short_number(*v);
                        label(
                            frame,
                            said,
                            above,
                            color(p.text.secondary),
                            TextAlign::Center,
                            Vertical::Bottom,
                        );
                    }
                }
            }
        }
        ChartKind::Line | ChartKind::Area => {
            for (si, s) in chart.series.iter().enumerate() {
                let tint = series(p, si);
                let at = |i: usize, v: f64| Point::new(left + slot * (i as f32 + 0.5), y_of(v));
                if s.values.is_empty() {
                    continue;
                }
                let line = Shape::new(|b| {
                    for (i, v) in s.values.iter().enumerate() {
                        if i == 0 { b.move_to(at(i, *v)) } else { b.line_to(at(i, *v)) }
                    }
                });
                if chart.kind == ChartKind::Area {
                    let last = s.values.len() - 1;
                    let area = Shape::new(|b| {
                        b.move_to(Point::new(at(0, 0.0).x, zero));
                        for (i, v) in s.values.iter().enumerate() {
                            b.line_to(at(i, *v));
                        }
                        b.line_to(Point::new(at(last, 0.0).x, zero));
                        b.close();
                    });
                    frame.fill(&area, faded(tint, 0.18));
                }
                frame.stroke(&line, Stroke::default().with_width(2.0).with_color(tint));
                if s.values.len() <= 40 {
                    for (i, v) in s.values.iter().enumerate() {
                        frame.fill(&Shape::circle(at(i, *v), 3.0), tint);
                        if show_values {
                            let above = at(i, *v) + Vector::new(0.0, -6.0);
                            let said = model::short_number(*v);
                            label(
                                frame,
                                said,
                                above,
                                color(p.text.secondary),
                                TextAlign::Center,
                                Vertical::Bottom,
                            );
                        }
                    }
                }
            }
        }
        ChartKind::Pie | ChartKind::Donut => {}
    }
}

fn pie(frame: &mut canvas::Frame, chart: &Chart, p: &Palette) {
    let size = frame.size();
    let center = Point::new(size.width / 2.0, size.height / 2.0);
    let radius = size.width.min(size.height) / 2.0 - 4.0;
    let values = chart.series.first().map(|s| s.values.as_slice()).unwrap_or_default();
    let mut start = -std::f32::consts::FRAC_PI_2;
    for (at, share) in model::shares(values).into_iter().enumerate() {
        if share <= 0.0 {
            continue;
        }
        let end = start + share as f32 * std::f32::consts::TAU;
        let slice = Shape::new(|b| {
            b.move_to(center);
            b.arc(canvas::path::Arc {
                center,
                radius,
                start_angle: Radians(start),
                end_angle: Radians(end),
            });
            b.close();
        });
        frame.fill(&slice, series(p, at));
        // A thin gap between slices, in the card's colour.
        let edge = Point::new(center.x + radius * start.cos(), center.y + radius * start.sin());
        frame.stroke(
            &Shape::line(center, edge),
            Stroke::default().with_width(1.5).with_color(color(p.bg.panel)),
        );
        start = end;
    }
    if chart.kind == ChartKind::Donut {
        frame.fill(&Shape::circle(center, radius * 0.6), color(p.bg.panel));
        let total: f64 = values.iter().map(|v| v.max(0.0)).sum();
        frame.fill_text(canvas::Text {
            content: model::short_number(total),
            position: center,
            color: color(p.text.primary),
            size: 18.0.into(),
            font: ty::UI_STRONG,
            align_x: TextAlign::Center,
            align_y: Vertical::Center,
            ..canvas::Text::default()
        });
    }
}

/// Where each node of a flow sits, and the size of the whole diagram.
fn flow_places(flow: &Flow) -> (Vec<Point>, Size) {
    let edges: Vec<(usize, usize)> = flow.edges.iter().map(|e| (e.from, e.to)).collect();
    let layers = model::layers(flow.nodes.len(), &edges);
    let widest = layers.iter().map(Vec::len).max().unwrap_or(0) as f32;
    let (along, across) = if flow.down {
        (NODE_HEIGHT + LAYER_GAP, NODE_WIDTH + NODE_GAP)
    } else {
        (NODE_WIDTH + LAYER_GAP, NODE_HEIGHT + NODE_GAP)
    };
    let span = widest * across - NODE_GAP;
    let mut places = vec![Point::ORIGIN; flow.nodes.len()];
    for (l, layer) in layers.iter().enumerate() {
        // Each layer centered across the widest one.
        let offset = (span - (layer.len() as f32 * across - NODE_GAP)) / 2.0;
        for (i, &node) in layer.iter().enumerate() {
            let a = l as f32 * along;
            let c = offset + i as f32 * across;
            places[node] = if flow.down { Point::new(c, a) } else { Point::new(a, c) };
        }
    }
    let depth = layers.len() as f32 * along - LAYER_GAP;
    let size = if flow.down { Size::new(span, depth) } else { Size::new(depth, span) };
    (places, size)
}

fn flow_view<'a, M: Clone + 'a>(
    flow: &Flow,
    component: Rc<Component>,
    p: &'a Palette,
) -> Element<'a, M> {
    let (places, size) = flow_places(flow);
    let mut layers = stack![
        canvas_widget(FlowArrows { component, places: places.clone(), palette: p.clone() })
            .width(size.width)
            .height(size.height)
    ];
    for (node, at) in flow.nodes.iter().zip(&places) {
        let tint = tone(p, node.tone);
        let neutral = node.tone == Tone::Neutral;
        let boxed = container(
            text(node.label.clone())
                .size(ty::SMALL)
                .font(ty::UI_MEDIUM)
                .color(color(p.text.primary))
                .wrapping(text::Wrapping::WordOrGlyph)
                .align_x(iced::alignment::Horizontal::Center),
        )
        .center(Length::Fill)
        .padding([4, 8])
        .width(NODE_WIDTH)
        .height(NODE_HEIGHT)
        .clip(true)
        .style(move |_| {
            if neutral {
                container::Style {
                    background: Some(Background::Color(color(p.bg.elevated))),
                    border: Border {
                        color: color(p.border.default),
                        width: 1.0,
                        radius: 8.0.into(),
                    },
                    ..container::Style::default()
                }
            } else {
                tinted(tint, 8.0)
            }
        });
        layers = layers.push(pin(boxed).x(at.x).y(at.y));
    }
    let diagram = container(layers).width(size.width).height(size.height);
    scrollable(diagram)
        .direction(scrollable::Direction::Horizontal(
            scrollable::Scrollbar::new().width(4).scroller_width(4),
        ))
        .width(Length::Fill)
        .into()
}

/// A flow's arrows, under its nodes.
struct FlowArrows {
    component: Rc<Component>,
    places: Vec<Point>,
    palette: Palette,
}

impl<M> canvas::Program<M> for FlowArrows {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let Body::Flow(flow) = &self.component.body else { return vec![] };
        let p = &self.palette;
        let ink = color(p.border.strong);
        for edge in &flow.edges {
            let (Some(a), Some(b)) = (self.places.get(edge.from), self.places.get(edge.to)) else {
                continue;
            };
            let (from, to, bend) = if flow.down {
                let from = Point::new(a.x + NODE_WIDTH / 2.0, a.y + NODE_HEIGHT);
                let to = Point::new(b.x + NODE_WIDTH / 2.0, b.y);
                (from, to, Vector::new(0.0, LAYER_GAP / 2.0))
            } else {
                let from = Point::new(a.x + NODE_WIDTH, a.y + NODE_HEIGHT / 2.0);
                let to = Point::new(b.x, b.y + NODE_HEIGHT / 2.0);
                (from, to, Vector::new(LAYER_GAP / 2.0, 0.0))
            };
            let curve = Shape::new(|path| {
                path.move_to(from);
                path.bezier_curve_to(from + bend, to - bend, to);
            });
            frame.stroke(&curve, Stroke::default().with_width(1.5).with_color(ink));
            // The head points along the last stretch of the curve.
            let dir = bend * (1.0 / (bend.x.abs() + bend.y.abs()).max(1.0));
            let side = Vector::new(-dir.y, dir.x);
            let head = Shape::new(|path| {
                path.move_to(to);
                path.line_to(to - dir * 8.0 + side * 4.5);
                path.line_to(to - dir * 8.0 - side * 4.5);
                path.close();
            });
            frame.fill(&head, ink);
            if let Some(said) = &edge.label {
                let mid = Point::new((from.x + to.x) / 2.0, (from.y + to.y) / 2.0);
                let short: String = said.chars().take(18).collect();
                let width = short.chars().count() as f32 * 6.0 + 8.0;
                let back = Shape::rounded_rectangle(
                    Point::new(mid.x - width / 2.0, mid.y - 8.0),
                    Size::new(width, 16.0),
                    4.0.into(),
                );
                frame.fill(&back, color(p.bg.panel));
                label(
                    &mut frame,
                    short,
                    mid,
                    color(p.text.secondary),
                    TextAlign::Center,
                    Vertical::Center,
                );
            }
        }
        vec![frame.into_geometry()]
    }
}

fn steps_view<'a, M: Clone + 'a>(steps: &[Step], p: &'a Palette) -> Element<'a, M> {
    let done = steps.iter().filter(|s| s.status == Status::Done).count();
    let total = steps.len();
    let head = row![
        text(format!("{done} de {total} hechos")).size(ty::SMALL).color(color(p.text.tertiary)),
        progress_bar(0.0..=total as f32, done as f32)
            .girth(4)
            .length(Length::Fill)
            .style(move |_| bar_style(p, color(p.state.working)))
    ]
    .spacing(10)
    .align_y(iced::Alignment::Center);
    let rows = steps.iter().map(|s| {
        let (mark, tint, strong): (Element<'a, M>, Color, bool) = match s.status {
            Status::Done => (
                icons::icon(Icon::Check, icons::SMALL, color(p.state.working)).into(),
                color(p.text.secondary),
                false,
            ),
            Status::Doing => (ring(color(p.accent.default), true), color(p.text.primary), true),
            Status::Todo => (ring(color(p.text.tertiary), false), color(p.text.primary), false),
            Status::Failed => (
                icons::icon(Icon::Failed, icons::SMALL, color(p.status.danger)).into(),
                color(p.status.danger),
                true,
            ),
        };
        let mut said = column![words(&s.label, ty::BODY, tint).font(if strong {
            ty::UI_MEDIUM
        } else {
            ty::UI
        })];
        if let Some(detail) = &s.detail {
            said = said.push(words(detail, ty::SMALL, color(p.text.tertiary)));
        }
        row![container(mark).padding([2, 0]).width(18), said.spacing(2)].spacing(8).into()
    });
    column![head, column(rows).spacing(8)].spacing(10).into()
}

/// A round mark: filled for the step under way, hollow for one still to do.
fn ring<'a, M: 'a>(tint: Color, filled: bool) -> Element<'a, M> {
    container(Space::new().width(10).height(10))
        .style(move |_| container::Style {
            background: filled.then_some(Background::Color(tint)),
            border: Border { color: tint, width: 1.5, radius: 5.0.into() },
            ..container::Style::default()
        })
        .padding(3)
        .into()
}

fn bar_style(p: &Palette, fill: Color) -> progress_bar::Style {
    progress_bar::Style {
        background: Background::Color(color(p.border.subtle)),
        bar: Background::Color(fill),
        border: Border { radius: 3.0.into(), ..Border::default() },
    }
}

fn timeline_view<'a, M: Clone + 'a>(events: &[Event], p: &'a Palette) -> Element<'a, M> {
    let last = events.len().saturating_sub(1);
    let rows = events.iter().enumerate().map(|(at, e)| {
        let tint = if e.tone == Tone::Neutral { color(p.accent.default) } else { tone(p, e.tone) };
        let mut said = column![].spacing(2);
        if !e.at.is_empty() {
            said = said
                .push(text(e.at.clone()).font(MONO).size(ty::MICRO).color(color(p.text.tertiary)));
        }
        said = said.push(words(&e.label, ty::BODY, color(p.text.primary)).font(ty::UI_MEDIUM));
        if let Some(detail) = &e.detail {
            said = said.push(words(detail, ty::SMALL, color(p.text.secondary)));
        }
        let gap = if at == last { 0.0 } else { 14.0 };
        let said = container(said)
            .padding(iced::Padding { left: 24.0, bottom: gap, ..iced::Padding::ZERO })
            .width(Length::Fill);
        let dot = container(Space::new().width(10).height(10)).style(move |_| container::Style {
            background: Some(Background::Color(tint)),
            border: Border { color: faded(tint, 0.35), width: 3.0, radius: 6.0.into() },
            ..container::Style::default()
        });
        let mut rail =
            column![container(dot).padding(iced::Padding { top: 3.0, ..iced::Padding::ZERO })]
                .align_x(iced::Alignment::Center)
                .width(12);
        if at != last {
            let line = container(Space::new().width(2).height(Length::Fill)).style(move |_| {
                container::Style {
                    background: Some(Background::Color(color(p.border.default))),
                    ..container::Style::default()
                }
            });
            rail = rail.push(line.height(Length::Fill));
        }
        // The words size the row; the rail then fills its height.
        stack![said, rail.height(Length::Fill)].into()
    });
    column(rows).into()
}

fn callout<'a, M: Clone + 'a>(
    t: Tone,
    said: &str,
    title: Option<&str>,
    p: &'a Palette,
) -> Element<'a, M> {
    let tint = if t == Tone::Neutral { color(p.accent.default) } else { tone(p, t) };
    let glyph = match t {
        Tone::Ok => Icon::Check,
        Tone::Warn => Icon::Alert,
        Tone::Danger => Icon::Failed,
        Tone::Info | Tone::Neutral => Icon::Info,
    };
    let mut words_ = column![].spacing(4).width(Length::Fill);
    if let Some(title) = title {
        words_ = words_.push(words(title, ty::BODY, color(p.text.primary)).font(ty::UI_STRONG));
    }
    words_ = words_.push(words(said, ty::BODY, color(p.text.primary)).line_height(ty::READ_LINE));
    container(
        row![container(icons::icon(glyph, icons::SMALL, tint)).padding([3, 0]), words_].spacing(10),
    )
    .padding([10, 14])
    .width(Length::Fill)
    .style(move |_| tinted(tint, 8.0))
    .into()
}

fn kv_view<'a, M: Clone + 'a>(rows: &[(String, String)], p: &'a Palette) -> Element<'a, M> {
    let mut out = column![].spacing(0);
    for (at, (key, value)) in rows.iter().enumerate() {
        if at > 0 {
            out = out.push(rule::horizontal(1).style(move |_| rule::Style {
                color: color(p.border.subtle),
                radius: 0.0.into(),
                fill_mode: rule::FillMode::Full,
                snap: true,
            }));
        }
        out = out.push(
            row![
                words(key, ty::SMALL, color(p.text.tertiary)).width(Length::FillPortion(2)),
                words(value, ty::BODY, color(p.text.primary)).width(Length::FillPortion(5)),
            ]
            .spacing(12)
            .padding([6, 0])
            .align_y(iced::Alignment::Center),
        );
    }
    out.into()
}

fn json_view<'a, M: Clone + 'a>(
    block: u64,
    rows: &[JsonRow],
    p: &'a Palette,
    wrap: impl Fn(Msg) -> M + 'a,
) -> Element<'a, M> {
    let mut out = column![].spacing(1);
    let mut at = 0;
    while at < rows.len() {
        let r = &rows[at];
        let indent = iced::Padding { left: r.depth as f32 * 14.0, ..iced::Padding::ZERO };
        let key: Element<'a, M> = match &r.key {
            Some(key) => {
                text(format!("{key}:")).font(MONO).size(12.5).color(color(p.text.secondary)).into()
            }
            None => Space::new().width(0).into(),
        };
        if r.is_branch() {
            let open = (r.depth < JSON_OPEN_DEPTH) != toggled(block, at);
            let line = row![
                controls::chevron(open, p),
                key,
                text(r.text.clone()).font(MONO).size(12.5).color(color(p.text.tertiary)),
            ]
            .spacing(6)
            .align_y(iced::Alignment::Center);
            out = out.push(
                container(
                    button(line)
                        .padding([1, 4])
                        .on_press(wrap(Msg::Fold(block, at)))
                        .style(move |_, status| controls::ghost(p, status)),
                )
                .padding(indent),
            );
            at = if open { at + 1 } else { r.end.max(at + 1) };
            continue;
        }
        let tint = match r.kind {
            JsonKind::Text => color(p.state.working),
            JsonKind::Number => color(p.state.needs),
            JsonKind::Bool => color(p.state.paused),
            _ => color(p.text.tertiary),
        };
        let leaf = row![
            Space::new().width(icons::TINY),
            key,
            text(r.text.clone())
                .font(MONO)
                .size(12.5)
                .color(tint)
                .wrapping(text::Wrapping::WordOrGlyph),
        ]
        .spacing(6);
        out =
            out.push(container(leaf).padding(iced::Padding { left: indent.left + 4.0, ..indent }));
        at += 1;
    }
    out.into()
}

fn diff_view<'a, M: Clone + 'a>(
    block: u64,
    path: Option<&str>,
    lines: &[DiffRow],
    p: &'a Palette,
    wrap: impl Fn(Msg) -> M + 'a,
) -> Element<'a, M> {
    let added = lines.iter().filter(|l| l.mark == DiffMark::Added).count();
    let removed = lines.iter().filter(|l| l.mark == DiffMark::Removed).count();
    let mut head = row![].spacing(10).align_y(iced::Alignment::Center);
    if let Some(path) = path {
        head = head
            .push(text(path.to_string()).font(MONO).size(ty::SMALL).color(color(p.text.secondary)));
    }
    head = head
        .push(text(format!("+{added}")).font(MONO).size(ty::SMALL).color(color(p.state.working)))
        .push(text(format!("−{removed}")).font(MONO).size(ty::SMALL).color(color(p.status.danger)));
    let long = lines.len() > DIFF_FOLDED;
    let open = toggled(block, usize::MAX);
    let shown = if long && !open { DIFF_FOLDED } else { lines.len() };
    let body = lines.iter().take(shown).map(|l| {
        let (mark, tint, back) = match l.mark {
            DiffMark::Added => {
                ("+", color(p.state.working), Some(faded(color(p.state.working), 0.10)))
            }
            DiffMark::Removed => {
                ("−", color(p.status.danger), Some(faded(color(p.status.danger), 0.10)))
            }
            DiffMark::Hunk => (" ", color(p.accent.default), None),
            DiffMark::Same => (" ", color(p.text.tertiary), None),
        };
        let ink =
            if l.mark == DiffMark::Hunk { color(p.text.tertiary) } else { color(p.text.primary) };
        container(
            row![
                text(mark).font(MONO).size(12.5).color(tint).width(14),
                text(l.text.clone())
                    .font(MONO)
                    .size(12.5)
                    .color(ink)
                    .wrapping(text::Wrapping::WordOrGlyph),
            ]
            .spacing(4),
        )
        .padding([0, 6])
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: back.map(Background::Color),
            ..container::Style::default()
        })
        .into()
    });
    let mut out = column![head, column(body)].spacing(6);
    if long {
        let said = if open {
            "Mostrar menos".to_string()
        } else {
            format!("Mostrar todo el diff ({} líneas)", lines.len())
        };
        out = out.push(
            button(text(said).size(ty::SMALL).color(color(p.accent.default)))
                .padding([2, 0])
                .on_press(wrap(Msg::Fold(block, usize::MAX)))
                .style(move |_, status| controls::ghost(p, status)),
        );
    }
    out.into()
}

fn picture_view<'a, M: Clone + 'a>(
    source: &Source,
    caption: Option<&str>,
    cwd: &Path,
    p: &'a Palette,
    wrap: impl Fn(Msg) -> M + Clone + 'a,
) -> Element<'a, M> {
    let shown: Element<'a, M> = match source {
        Source::Url(url) => {
            let note = words(
                "Las imágenes de la web se abren en el navegador.",
                ty::SMALL,
                color(p.text.tertiary),
            );
            let open = button(controls::with_icon(
                Icon::External,
                color(p.accent.default),
                text(url.clone()).size(ty::SMALL).color(color(p.accent.default)),
            ))
            .padding([3, 8])
            .on_press(wrap(Msg::Open(url.clone())))
            .style(move |_, status| controls::secondary(p, status));
            column![note, open].spacing(6).into()
        }
        Source::Path(written) => {
            let path = crate::chat::media::resolve(written, cwd);
            let picture = PICTURES.with(|pictures| pictures.borrow().get(&path).cloned());
            match picture {
                Some(Picture::Ready(handle)) => mouse_area(
                    image(handle.clone())
                        .height(Length::Shrink)
                        .content_fit(iced::ContentFit::ScaleDown),
                )
                .on_press(wrap(Msg::View(handle)))
                .interaction(mouse::Interaction::Pointer)
                .into(),
                Some(Picture::Missing) => column![
                    text("No encontré la imagen").size(ty::SMALL).color(color(p.text.secondary)),
                    words(&path.display().to_string(), ty::MICRO, color(p.text.tertiary)),
                ]
                .spacing(2)
                .into(),
                Some(Picture::Loading) | None => {
                    let load = wrap(Msg::Load(path.clone()));
                    sensor(
                        container(text("imagen…").size(ty::MICRO).color(color(p.text.tertiary)))
                            .center_x(Length::Fixed(160.0))
                            .center_y(Length::Fixed(100.0)),
                    )
                    .key(path.to_string_lossy().into_owned())
                    .anticipate(400.0)
                    .on_show(move |_| load.clone())
                    .into()
                }
            }
        }
    };
    let mut out = column![container(shown).max_height(PICTURE_HEIGHT)].spacing(6);
    if let Some(caption) = caption {
        out = out.push(words(caption, ty::SMALL, color(p.text.secondary)));
    }
    out.into()
}

fn tree_view<'a, M: Clone + 'a>(rows: &[TreeRow], p: &'a Palette) -> Element<'a, M> {
    let rows = rows.iter().map(|r| {
        let (glyph, tint) = if r.dir {
            (Icon::Folder, color(p.state.needs))
        } else {
            (Icon::File, color(p.text.tertiary))
        };
        let ink = if r.highlight { color(p.accent.default) } else { color(p.text.primary) };
        let font =
            if r.highlight { Font { weight: iced::font::Weight::Bold, ..MONO } } else { MONO };
        let line = row![
            icons::icon(glyph, icons::SMALL, tint),
            text(r.name.clone()).font(font).size(12.5).color(ink)
        ]
        .spacing(6)
        .align_y(iced::Alignment::Center);
        let lit = r.highlight;
        container(line)
            .padding(iced::Padding {
                left: 4.0 + r.depth as f32 * 16.0,
                right: 6.0,
                top: 1.0,
                bottom: 1.0,
            })
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: lit.then(|| Background::Color(color(p.accent.soft))),
                border: Border { radius: 4.0.into(), ..Border::default() },
                ..container::Style::default()
            })
            .into()
    });
    column(rows).spacing(1).into()
}

fn progress_view<'a, M: Clone + 'a>(bars: &[Bar], p: &'a Palette) -> Element<'a, M> {
    let rows = bars.iter().map(|b| {
        let fraction = b.fraction() as f32;
        let full = fraction >= 1.0;
        let fill = if full { color(p.state.working) } else { color(p.accent.default) };
        let numbers = format!(
            "{} / {} · {:.0} %",
            model::short_number(b.value),
            model::short_number(b.max),
            fraction * 100.0
        );
        column![
            row![
                words(&b.label, ty::BODY, color(p.text.primary)).width(Length::Fill),
                text(numbers).size(ty::SMALL).color(color(p.text.tertiary)),
            ]
            .spacing(8),
            progress_bar(0.0..=1.0, fraction)
                .girth(6)
                .length(Length::Fill)
                .style(move |_| bar_style(p, fill)),
        ]
        .spacing(4)
        .into()
    });
    column(rows).spacing(10).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_read_only_from_a_plain_file_of_this_machine() {
        let dir = std::env::temp_dir().join(format!("hangar-picture-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch folder");
        let small = dir.join("a.png");
        std::fs::write(&small, b"png").expect("scratch file");
        assert_eq!(picture_bytes(&small).as_deref(), Some(&b"png"[..]));
        assert_eq!(picture_bytes(&dir), None, "a folder is not a picture");
        let large = dir.join("big.png");
        let file = std::fs::File::create(&large).expect("scratch file");
        file.set_len(PICTURE_BYTES + 1).expect("sparse size");
        assert_eq!(picture_bytes(&large), None, "too large");
        assert_eq!(picture_bytes(Path::new(r"\\attacker\s\a.png")), None);
        assert_eq!(picture_bytes(Path::new("//attacker/s/a.png")), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
