//! The terminal widget. It draws the grid as GSK nodes, which GTK composites on the GPU.

use std::cell::{Cell as StdCell, OnceCell, RefCell};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::time::Instant;

use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{TermDamage, TermMode, viewport_to_point};
use alacritty_terminal::vte::ansi::CursorShape;
use gtk4::prelude::*;
use gtk4::subclass::prelude::*;
use gtk4::{self as gtk, gdk, gio, glib, graphene, gsk, pango};

use crate::keys::{self, Key, Mods, MouseKind};
use crate::palette;
use crate::session::{Notice, Session, Size};

#[derive(Clone, PartialEq, Eq, Hash)]
struct Glyph {
    c: char,
    zero: Option<Vec<char>>,
    fg: u32,
    bg: u32,
    wide: bool,
    spacer: bool,
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
}

type Row = Vec<Glyph>;
type Launch = (String, Vec<String>, Option<PathBuf>);
type TitleHandler = Box<dyn Fn(&str)>;

/// A character resolved to one glyph of one font, so drawing it again costs no text shaping.
type Shaped = Option<(pango::Font, pango::GlyphInfo)>;

struct Fonts {
    layouts: [pango::Layout; 4],
    cell_w: f32,
    cell_h: f32,
    baseline: f32,
    cache: HashMap<(char, u8), Shaped>,
}

impl Fonts {
    fn new(widget: &impl IsA<gtk::Widget>, family: &str, size: f64) -> Fonts {
        let layouts = std::array::from_fn(|style| {
            let mut desc = pango::FontDescription::from_string(family);
            desc.set_size((size * pango::SCALE as f64) as i32);
            if style & 1 != 0 {
                desc.set_weight(pango::Weight::Bold);
            }
            if style & 2 != 0 {
                desc.set_style(pango::Style::Italic);
            }
            let layout = widget.create_pango_layout(None);
            layout.set_font_description(Some(&desc));
            layout
        });
        let regular: &pango::Layout = &layouts[0];
        regular.set_text("MMMMMMMMMM");
        let (width, height) = regular.size();
        let scale = pango::SCALE as f32;
        // Whole pixels keep box drawing joined and text sharp.
        let cell_w = (width as f32 / scale / 10.0).round().max(1.0);
        let cell_h = (height as f32 / scale).ceil().max(1.0);
        let baseline = (regular.baseline() as f32 / scale).round();
        Fonts { layouts, cell_w, cell_h, baseline, cache: HashMap::new() }
    }

    fn shape(&mut self, c: char, style: u8) -> Shaped {
        if let Some(hit) = self.cache.get(&(c, style)) {
            return hit.clone();
        }
        let layout = &self.layouts[style as usize];
        layout.set_text(c.encode_utf8(&mut [0; 4]));
        let shaped = layout.line_readonly(0).and_then(|line| {
            let runs = line.runs();
            let [run] = runs.as_slice() else { return None };
            let glyphs = run.glyph_string();
            let [info] = glyphs.glyph_info() else { return None };
            Some((run.item().analysis().font(), *info))
        });
        self.cache.insert((c, style), shaped.clone());
        shaped
    }
}

#[derive(Default)]
pub struct TermViewImp {
    session: RefCell<Option<Session>>,
    launch: RefCell<Option<Launch>>,
    fonts: RefCell<Option<Fonts>>,
    family: RefCell<String>,
    zoom: StdCell<f64>,
    size: StdCell<Option<Size>>,
    rows: RefCell<Vec<(u64, Option<gsk::RenderNode>)>>,
    /// Scroll position and selection of the last frame: either one changing redraws every row.
    last_view: RefCell<Option<(usize, String)>>,
    im: OnceCell<gtk::IMMulticontext>,
    preedit: RefCell<String>,
    focused: StdCell<bool>,
    selecting: StdCell<bool>,
    button: StdCell<Option<u8>>,
    last_cell: StdCell<(usize, usize)>,
    last_click: StdCell<Option<(Instant, u32, u32)>>,
    scroll_rest: StdCell<f64>,
    on_title: RefCell<Option<TitleHandler>>,
    pub rows_built: StdCell<u64>,
    pub rows_reused: StdCell<u64>,
}

#[glib::object_subclass]
impl ObjectSubclass for TermViewImp {
    const NAME: &'static str = "HangarTermView";
    type Type = TermView;
    type ParentType = gtk::Widget;
}

impl ObjectImpl for TermViewImp {
    fn constructed(&self) {
        self.parent_constructed();
        self.zoom.set(1.0);
        let obj = self.obj();
        obj.set_focusable(true);
        obj.set_hexpand(true);
        obj.set_vexpand(true);
        obj.set_overflow(gtk::Overflow::Hidden);
        obj.set_cursor_from_name(Some("text"));
        obj.install_input();
    }
}

impl WidgetImpl for TermViewImp {
    fn measure(&self, _: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
        (40, 200, -1, -1)
    }

    fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
        self.parent_size_allocate(width, height, baseline);
        self.fit(width, height);
    }

    fn unrealize(&self) {
        self.im().set_client_widget(None::<&gtk::Widget>);
        self.parent_unrealize();
    }

    fn realize(&self) {
        self.parent_realize();
        self.im().set_client_widget(Some(&*self.obj()));
    }

    fn snapshot(&self, snapshot: &gtk::Snapshot) {
        self.draw(snapshot);
    }
}

fn rgba(rgb: u32) -> gdk::RGBA {
    let part = |shift: u32| (rgb >> shift & 0xff) as f32 / 255.0;
    gdk::RGBA::new(part(16), part(8), part(0), 1.0)
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> graphene::Rect {
    graphene::Rect::new(x, y, w, h)
}

impl TermViewImp {
    fn im(&self) -> &gtk::IMMulticontext {
        self.im.get_or_init(gtk::IMMulticontext::new)
    }

    fn with_fonts<R>(&self, f: impl FnOnce(&mut Fonts) -> R) -> R {
        let mut fonts = self.fonts.borrow_mut();
        let family = self.family.borrow();
        let fonts =
            fonts.get_or_insert_with(|| Fonts::new(&*self.obj(), &family, 11.0 * self.zoom.get()));
        f(fonts)
    }

    fn fit(&self, width: i32, height: i32) {
        let (cell_w, cell_h) = self.with_fonts(|f| (f.cell_w, f.cell_h));
        let size = Size {
            cols: ((width as f32 / cell_w) as usize).max(2),
            rows: ((height as f32 / cell_h) as usize).max(1),
            cell_w: cell_w as u16,
            cell_h: cell_h as u16,
        };
        if self.size.replace(Some(size)) == Some(size) {
            return;
        }
        self.rows.borrow_mut().clear();
        if let Some(session) = &*self.session.borrow() {
            session.resize(size);
            return;
        }
        // The child starts at the real size, so it never has to redraw for a first resize.
        let Some((program, args, cwd)) = self.launch.take() else { return };
        let weak: glib::SendWeakRef<TermView> = self.obj().downgrade().into();
        let notify = Box::new(move |notice| {
            let weak = weak.clone();
            glib::MainContext::default().invoke(move || {
                if let Some(view) = weak.upgrade() {
                    view.imp().notice(notice);
                }
            });
        });
        match Session::spawn(program, args, cwd, size, notify) {
            Ok(session) => *self.session.borrow_mut() = Some(session),
            Err(error) => eprintln!("hangar-term: could not start the command: {error}"),
        }
    }

    fn notice(&self, notice: Notice) {
        match notice {
            Notice::Redraw => self.obj().queue_draw(),
            Notice::Title(title) => {
                if let Some(handler) = &*self.on_title.borrow() {
                    handler(&title);
                }
            }
            Notice::Copy(text) => self.obj().clipboard().set_text(&text),
            Notice::Bell => {}
            Notice::Exited => self.obj().queue_draw(),
        }
    }

    fn draw(&self, snapshot: &gtk::Snapshot) {
        let obj = self.obj();
        let (width, height) = (obj.width() as f32, obj.height() as f32);
        snapshot.append_color(&rgba(palette::BACKGROUND), &rect(0.0, 0.0, width, height));
        let session = self.session.borrow();
        let Some(session) = &*session else { return };
        session.frame_started();

        // Only the changed cells are copied while the reader thread is locked out.
        let mut changed: Vec<(usize, Row)> = Vec::new();
        let cursor;
        let total;
        {
            let mut term = session.term.lock();
            total = term.screen_lines();
            let offset = term.grid().display_offset();
            let range = term.selection.as_ref().and_then(|s| s.to_range(&*term));
            let view = (offset, format!("{range:?}"));
            let moved = self.last_view.borrow().as_ref() != Some(&view);
            *self.last_view.borrow_mut() = Some(view);
            let all = moved || self.rows.borrow().len() != total;
            let mut lines: Vec<usize> = match term.damage() {
                TermDamage::Full => (0..total).collect(),
                TermDamage::Partial(_) if all => (0..total).collect(),
                TermDamage::Partial(damage) => damage.map(|d| d.line).collect(),
            };
            lines.dedup();
            let cols = term.columns();
            for line in lines.into_iter().filter(|l| *l < total) {
                let grid_line = Line(line as i32 - offset as i32);
                let mut row = Vec::with_capacity(cols);
                for col in 0..cols {
                    let point = Point::new(grid_line, Column(col));
                    let cell = &term.grid()[point];
                    let flags = cell.flags;
                    let bold = flags.contains(Flags::BOLD);
                    let mut fg = palette::resolve(cell.fg, term.colors(), bold);
                    let mut bg = palette::resolve(cell.bg, term.colors(), false);
                    if flags.contains(Flags::DIM) {
                        fg = palette::dim(fg);
                    }
                    if flags.contains(Flags::INVERSE) {
                        std::mem::swap(&mut fg, &mut bg);
                    }
                    if range.is_some_and(|r| r.contains(point)) {
                        bg = palette::SELECTION;
                    }
                    row.push(Glyph {
                        c: if flags.contains(Flags::HIDDEN) { ' ' } else { cell.c },
                        zero: cell.zerowidth().map(<[char]>::to_vec),
                        fg,
                        bg,
                        wide: flags.contains(Flags::WIDE_CHAR),
                        spacer: flags.contains(Flags::WIDE_CHAR_SPACER),
                        bold,
                        italic: flags.contains(Flags::ITALIC),
                        underline: flags.intersects(Flags::ALL_UNDERLINES),
                        strike: flags.contains(Flags::STRIKEOUT),
                    });
                }
                changed.push((line, row));
            }
            let at = term.grid().cursor.point;
            let line = at.line.0 + offset as i32;
            let shape = term.cursor_style().shape;
            let visible = term.mode().contains(TermMode::SHOW_CURSOR)
                && shape != CursorShape::Hidden
                && (0..total as i32).contains(&line);
            let cell = &term.grid()[at];
            let width = if cell.flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 };
            cursor = visible.then_some((line as usize, at.column.0, shape, cell.c, width));
            term.reset_damage();
        }

        let mut rows = self.rows.borrow_mut();
        // Scrolled text is the same row at another height, so its node is moved, not rebuilt.
        let known: HashMap<u64, Option<gsk::RenderNode>> = rows.iter().cloned().collect();
        rows.resize(total, (0, None));
        self.with_fonts(|fonts| {
            for (line, row) in changed {
                let mut hasher = DefaultHasher::new();
                row.hash(&mut hasher);
                let key = hasher.finish();
                let node = match known.get(&key) {
                    Some(node) => {
                        self.rows_reused.set(self.rows_reused.get() + 1);
                        node.clone()
                    }
                    None => {
                        self.rows_built.set(self.rows_built.get() + 1);
                        build_row(&row, fonts)
                    }
                };
                rows[line] = (key, node);
            }
            for (line, (_, node)) in rows.iter().enumerate() {
                if let Some(node) = node {
                    snapshot.save();
                    snapshot.translate(&graphene::Point::new(0.0, line as f32 * fonts.cell_h));
                    snapshot.append_node(node);
                    snapshot.restore();
                }
            }
            if let Some(cursor) = cursor {
                self.draw_cursor(snapshot, fonts, cursor);
            }
        });
    }

    fn draw_cursor(
        &self,
        snapshot: &gtk::Snapshot,
        fonts: &mut Fonts,
        (line, col, shape, c, cells): (usize, usize, CursorShape, char, usize),
    ) {
        let (x, y) = (col as f32 * fonts.cell_w, line as f32 * fonts.cell_h);
        let (w, h) = (fonts.cell_w * cells as f32, fonts.cell_h);
        self.im().set_cursor_location(&gdk::Rectangle::new(x as i32, y as i32, w as i32, h as i32));
        let color = rgba(palette::FOREGROUND);
        let preedit = self.preedit.borrow();
        if !preedit.is_empty() {
            let layout = &fonts.layouts[0];
            layout.set_text(&preedit);
            let w = layout.pixel_size().0 as f32;
            snapshot.append_color(&rgba(palette::SELECTION), &rect(x, y, w, h));
            snapshot.save();
            snapshot.translate(&graphene::Point::new(x, y));
            snapshot.append_layout(layout, &color);
            snapshot.restore();
            return;
        }
        if !self.focused.get() || shape == CursorShape::HollowBlock {
            let outline = gsk::RoundedRect::from_rect(rect(x, y, w, h), 0.0);
            snapshot.append_border(&outline, &[1.0; 4], &[color; 4]);
            return;
        }
        match shape {
            CursorShape::Beam => snapshot.append_color(&color, &rect(x, y, 2.0, h)),
            CursorShape::Underline => snapshot.append_color(&color, &rect(x, y + h - 2.0, w, 2.0)),
            _ => {
                snapshot.append_color(&color, &rect(x, y, w, h));
                if c != ' ' {
                    let layout = &fonts.layouts[0];
                    layout.set_text(c.encode_utf8(&mut [0; 4]));
                    snapshot.save();
                    snapshot.translate(&graphene::Point::new(x, y));
                    snapshot.append_layout(layout, &rgba(palette::BACKGROUND));
                    snapshot.restore();
                }
            }
        }
    }

    fn cell_at(&self, x: f64, y: f64) -> (usize, usize, Side) {
        let (w, h) = self.with_fonts(|f| (f.cell_w as f64, f.cell_h as f64));
        let Some(size) = self.size.get() else { return (0, 0, Side::Left) };
        let col = ((x.max(0.0) / w) as usize).min(size.cols - 1);
        let row = ((y.max(0.0) / h) as usize).min(size.rows - 1);
        let side = if x.max(0.0) % w < w / 2.0 { Side::Left } else { Side::Right };
        (col, row, side)
    }
}

fn build_row(row: &[Glyph], fonts: &mut Fonts) -> Option<gsk::RenderNode> {
    let snapshot = gtk::Snapshot::new();
    let (w, h) = (fonts.cell_w, fonts.cell_h);
    let mut start = 0;
    while start < row.len() {
        let bg = row[start].bg;
        let len = row[start..].iter().take_while(|g| g.bg == bg).count();
        if bg != palette::BACKGROUND {
            let area = rect(start as f32 * w, 0.0, len as f32 * w, h);
            snapshot.append_color(&rgba(bg), &area);
        }
        start += len;
    }

    let mut run: Option<(pango::Font, u32, usize, Vec<pango::GlyphInfo>)> = None;
    let flush = |run: &mut Option<(pango::Font, u32, usize, Vec<pango::GlyphInfo>)>,
                 baseline: f32| {
        let Some((font, color, start, infos)) = run.take() else { return };
        let mut glyphs = pango::GlyphString::new();
        glyphs.set_size(infos.len() as i32);
        glyphs.glyph_info_mut().copy_from_slice(&infos);
        for (i, cluster) in glyphs.log_clusters_mut().iter_mut().enumerate() {
            *cluster = i as i32;
        }
        let at = graphene::Point::new(start as f32 * w, baseline);
        if let Some(node) = gsk::TextNode::new(&font, &glyphs, &rgba(color), &at) {
            snapshot.append_node(&node);
        }
    };
    for (col, g) in row.iter().enumerate() {
        if g.spacer || g.c == '\t' {
            continue;
        }
        if g.c == ' ' && g.zero.is_none() {
            flush(&mut run, fonts.baseline);
            continue;
        }
        let style = g.bold as u8 | (g.italic as u8) << 1;
        let shaped = if g.zero.is_none() { fonts.shape(g.c, style) } else { None };
        match shaped {
            Some((font, mut info)) => {
                let cells = if g.wide { 2.0 } else { 1.0 };
                info.geometry_mut().set_width((cells * w) as i32 * pango::SCALE);
                let joins = run.as_ref().is_some_and(|(f, color, start, infos)| {
                    *f == font && *color == g.fg && start + infos.len() == col
                });
                if !joins {
                    flush(&mut run, fonts.baseline);
                    run = Some((font, g.fg, col, Vec::new()));
                }
                if let Some((.., infos)) = &mut run {
                    infos.push(info);
                }
            }
            None => {
                flush(&mut run, fonts.baseline);
                let text: String =
                    std::iter::once(g.c).chain(g.zero.iter().flatten().copied()).collect();
                let layout = &fonts.layouts[style as usize];
                layout.set_text(&text);
                snapshot.save();
                snapshot.translate(&graphene::Point::new(col as f32 * w, 0.0));
                snapshot.append_layout(layout, &rgba(g.fg));
                snapshot.restore();
            }
        }
    }
    flush(&mut run, fonts.baseline);
    for (col, g) in row.iter().enumerate() {
        let x = col as f32 * w;
        if g.underline {
            snapshot.append_color(&rgba(g.fg), &rect(x, fonts.baseline + 2.0, w, 1.0));
        }
        if g.strike {
            snapshot.append_color(&rgba(g.fg), &rect(x, (h / 2.0).round(), w, 1.0));
        }
    }
    snapshot.to_node()
}

glib::wrapper! {
    pub struct TermView(ObjectSubclass<TermViewImp>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl TermView {
    /// The command starts when the widget gets its first size.
    pub fn new(font: &str, program: String, args: Vec<String>, cwd: Option<PathBuf>) -> TermView {
        let view: TermView = glib::Object::new();
        *view.imp().family.borrow_mut() = font.to_string();
        *view.imp().launch.borrow_mut() = Some((program, args, cwd));
        view
    }

    pub fn connect_title(&self, handler: impl Fn(&str) + 'static) {
        *self.imp().on_title.borrow_mut() = Some(Box::new(handler));
    }

    /// Writes to the child as typed input does: the view goes back to the bottom.
    pub fn feed_child(&self, bytes: &[u8]) {
        if let Some(session) = &*self.imp().session.borrow() {
            session.term.lock().scroll_display(Scroll::Bottom);
            session.write(bytes.to_vec());
        }
    }

    pub fn zoom(&self, change: impl Fn(f64) -> f64) {
        let imp = self.imp();
        imp.zoom.set(change(imp.zoom.get()).clamp(0.5, 4.0));
        imp.fonts.take();
        imp.rows.borrow_mut().clear();
        imp.fit(self.width(), self.height());
        self.queue_draw();
    }

    pub fn copy(&self) {
        let imp = self.imp();
        let text = imp.session.borrow().as_ref().and_then(|s| s.term.lock().selection_to_string());
        if let Some(text) = text.filter(|t| !t.is_empty()) {
            self.clipboard().set_text(&text);
        }
    }

    /// Claude Code reads an image given as a path, so an image is saved and its path typed.
    pub fn paste(&self) {
        let view = self.clone();
        let clipboard = self.clipboard();
        let text_of = clipboard.clone();
        clipboard.read_texture_async(None::<&gio::Cancellable>, move |result| {
            if let Ok(Some(texture)) = result
                && let Some(path) = save_image(&texture)
            {
                view.feed_child(format!("{} ", path.display()).as_bytes());
                return;
            }
            text_of.read_text_async(None::<&gio::Cancellable>, move |text| {
                if let Ok(Some(text)) = text {
                    let bracketed = view.mode().contains(TermMode::BRACKETED_PASTE);
                    view.feed_child(&keys::paste(&text, bracketed));
                }
            });
        });
    }

    /// The text on screen, for the self test.
    pub fn text(&self) -> String {
        let session = self.imp().session.borrow();
        session.as_ref().map_or(String::new(), |s| {
            let term = s.term.lock();
            let top = Line(-(term.grid().display_offset() as i32));
            let end = Point::new(top + term.screen_lines() - 1, term.last_column());
            term.bounds_to_string(Point::new(top, Column(0)), end)
        })
    }

    pub fn select_all(&self) {
        if let Some(session) = &*self.imp().session.borrow() {
            let mut term = session.term.lock();
            let point = Point::new(Line(0), Column(0));
            let mut all = Selection::new(SelectionType::Lines, point, Side::Left);
            all.update(term.grid().cursor.point, Side::Right);
            term.selection = Some(all);
        }
    }

    fn mode(&self) -> TermMode {
        let session = self.imp().session.borrow();
        session.as_ref().map_or(TermMode::NONE, |s| *s.term.lock().mode())
    }

    fn install_input(&self) {
        let im = self.imp().im();
        let weak = self.downgrade();
        im.connect_commit(move |_, text| {
            if let Some(view) = weak.upgrade() {
                view.feed_child(text.as_bytes());
            }
        });
        let weak = self.downgrade();
        im.connect_preedit_changed(move |im| {
            if let Some(view) = weak.upgrade() {
                *view.imp().preedit.borrow_mut() = im.preedit_string().0.to_string();
                view.queue_draw();
            }
        });

        let keys = gtk::EventControllerKey::new();
        let weak = self.downgrade();
        keys.connect_key_pressed(move |controller, key, _, state| {
            let Some(view) = weak.upgrade() else { return glib::Propagation::Proceed };
            let event = controller.current_event();
            if view.key_pressed(key, state, event.as_ref()) {
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        let weak = self.downgrade();
        keys.connect_key_released(move |controller, _, _, _| {
            if let (Some(view), Some(event)) = (weak.upgrade(), controller.current_event()) {
                view.imp().im().filter_keypress(&event);
            }
        });
        self.add_controller(keys);

        let focus = gtk::EventControllerFocus::new();
        let weak = self.downgrade();
        focus.connect_enter(move |_| {
            if let Some(view) = weak.upgrade() {
                view.set_focus_state(true);
            }
        });
        let weak = self.downgrade();
        focus.connect_leave(move |_| {
            if let Some(view) = weak.upgrade() {
                view.set_focus_state(false);
            }
        });
        self.add_controller(focus);

        let mouse = gtk::EventControllerLegacy::new();
        let weak = self.downgrade();
        mouse.connect_event(move |_, event| {
            match weak.upgrade().is_some_and(|view| view.pointer(event)) {
                true => glib::Propagation::Stop,
                false => glib::Propagation::Proceed,
            }
        });
        self.add_controller(mouse);

        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        let weak = self.downgrade();
        scroll.connect_scroll(move |controller, _, dy| {
            if let Some(view) = weak.upgrade() {
                let lines = match controller.unit() {
                    gdk::ScrollUnit::Wheel => dy * 3.0,
                    _ => dy / view.imp().with_fonts(|f| f.cell_h as f64),
                };
                view.scroll(lines, controller.current_event_state());
            }
            glib::Propagation::Stop
        });
        self.add_controller(scroll);
    }

    pub fn set_focus_state(&self, focused: bool) {
        let imp = self.imp();
        imp.focused.set(focused);
        if focused {
            imp.im().focus_in();
        } else {
            imp.im().focus_out();
        }
        if self.mode().contains(TermMode::FOCUS_IN_OUT)
            && let Some(session) = &*imp.session.borrow()
        {
            session.write(if focused { &b"\x1b[I"[..] } else { &b"\x1b[O"[..] });
        }
        self.queue_draw();
    }

    pub fn key_pressed(
        &self,
        key: gdk::Key,
        state: gdk::ModifierType,
        event: Option<&gdk::Event>,
    ) -> bool {
        let mods = mods(state);
        if mods.ctrl && mods.shift && !mods.alt {
            match key.to_lower() {
                gdk::Key::c => {
                    self.copy();
                    return true;
                }
                gdk::Key::v => {
                    self.paste();
                    return true;
                }
                _ => {}
            }
        }
        if mods.ctrl && !mods.shift && !mods.alt {
            match key {
                gdk::Key::equal | gdk::Key::plus | gdk::Key::KP_Add => self.zoom(|z| z + 0.1),
                gdk::Key::minus | gdk::Key::KP_Subtract => self.zoom(|z| z - 0.1),
                gdk::Key::_0 => self.zoom(|_| 1.0),
                _ => return self.send_key(key, mods, event),
            }
            return true;
        }
        if mods.shift && !mods.ctrl && matches!(key, gdk::Key::Page_Up | gdk::Key::Page_Down) {
            let page = if key == gdk::Key::Page_Up { Scroll::PageUp } else { Scroll::PageDown };
            if let Some(session) = &*self.imp().session.borrow() {
                session.term.lock().scroll_display(page);
            }
            self.queue_draw();
            return true;
        }
        self.send_key(key, mods, event)
    }

    fn send_key(&self, key: gdk::Key, mods: Mods, event: Option<&gdk::Event>) -> bool {
        let imp = self.imp();
        let composing = !imp.preedit.borrow().is_empty();
        let named = named_key(key);
        // Dead keys and input methods see plain text first; a chord or a named key is never
        // theirs unless a composition is open.
        let text = named.is_none() && !mods.ctrl && !mods.alt;
        if (composing || text) && event.is_some_and(|e| imp.im().filter_keypress(e)) {
            return true;
        }
        let Some(key) = named.or_else(|| key.to_unicode().map(Key::Char)) else { return false };
        let app_cursor = self.mode().contains(TermMode::APP_CURSOR);
        match keys::encode(key, mods, app_cursor) {
            Some(bytes) => {
                self.clear_selection();
                self.feed_child(&bytes);
                true
            }
            None => false,
        }
    }

    fn clear_selection(&self) {
        if let Some(session) = &*self.imp().session.borrow() {
            session.term.lock().selection = None;
        }
        self.queue_draw();
    }

    pub fn scroll(&self, lines: f64, state: gdk::ModifierType) {
        let imp = self.imp();
        let total = imp.scroll_rest.get() + lines;
        let whole = total.trunc();
        imp.scroll_rest.set(total - whole);
        if whole == 0.0 {
            return;
        }
        let (up, count) = (whole < 0.0, whole.abs() as usize);
        let mode = self.mode();
        let mods = mods(state);
        let session = imp.session.borrow();
        let Some(session) = &*session else { return };
        if mode.intersects(TermMode::MOUSE_MODE) && !mods.shift {
            let (col, row) = imp.last_cell.get();
            let button = if up { 64 } else { 65 };
            let sgr = mode.contains(TermMode::SGR_MOUSE);
            if let Some(bytes) = keys::mouse(MouseKind::Press, button, mods, col, row, sgr) {
                session.write(bytes.repeat(count));
            }
        } else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
            let key = if up { Key::Up } else { Key::Down };
            let app = mode.contains(TermMode::APP_CURSOR);
            if let Some(bytes) = keys::encode(key, Mods::default(), app) {
                session.write(bytes.repeat(count));
            }
        } else {
            session.term.lock().scroll_display(Scroll::Delta(-whole as i32));
            self.queue_draw();
        }
    }

    fn pointer(&self, event: &gdk::Event) -> bool {
        use gdk::EventType as E;
        let kind = match event.event_type() {
            E::ButtonPress => MouseKind::Press,
            E::ButtonRelease => MouseKind::Release,
            E::MotionNotify => MouseKind::Motion,
            _ => return false,
        };
        let Some((x, y)) = self.local(event) else { return false };
        let imp = self.imp();
        let (col, row, side) = imp.cell_at(x, y);
        let moved = imp.last_cell.replace((col, row)) != (col, row);
        let button = event.downcast_ref::<gdk::ButtonEvent>().map(|e| e.button());
        if kind == MouseKind::Press {
            self.grab_focus();
        }
        let mods = mods(event.modifier_state());
        let mode = self.mode();
        if mode.intersects(TermMode::MOUSE_MODE) && !mods.shift && !imp.selecting.get() {
            return self.report(kind, button, mods, mode, (col, row), moved);
        }
        let Some(size) = imp.size.get() else { return false };
        let session = imp.session.borrow();
        let Some(session) = &*session else { return false };
        match (kind, button) {
            (MouseKind::Press, Some(1)) => {
                let now = Instant::now();
                let cell = (row * size.cols + col) as u32;
                let clicks = match imp.last_click.get() {
                    Some((at, n, c)) if at.elapsed().as_millis() < 400 && c == cell => n % 3 + 1,
                    _ => 1,
                };
                imp.last_click.set(Some((now, clicks, cell)));
                let ty = match clicks {
                    1 => SelectionType::Simple,
                    2 => SelectionType::Semantic,
                    _ => SelectionType::Lines,
                };
                let mut term = session.term.lock();
                let point =
                    viewport_to_point(term.grid().display_offset(), Point::new(row, Column(col)));
                term.selection = Some(Selection::new(ty, point, side));
                imp.selecting.set(true);
            }
            (MouseKind::Motion, _) if imp.selecting.get() => {
                let mut term = session.term.lock();
                // Dragging past an edge keeps selecting into the scrollback.
                if y < 0.0 {
                    term.scroll_display(Scroll::Delta(1));
                } else if y > self.height() as f64 {
                    term.scroll_display(Scroll::Delta(-1));
                }
                let point =
                    viewport_to_point(term.grid().display_offset(), Point::new(row, Column(col)));
                if let Some(selection) = &mut term.selection {
                    selection.update(point, side);
                }
            }
            (MouseKind::Release, Some(1)) if imp.selecting.replace(false) => {
                let text = session.term.lock().selection_to_string();
                if let Some(text) = text.filter(|t| !t.is_empty()) {
                    self.primary_clipboard().set_text(&text);
                }
            }
            (MouseKind::Press, Some(2)) => {
                let view = self.clone();
                self.primary_clipboard().read_text_async(None::<&gio::Cancellable>, move |text| {
                    if let Ok(Some(text)) = text {
                        let bracketed = view.mode().contains(TermMode::BRACKETED_PASTE);
                        view.feed_child(&keys::paste(&text, bracketed));
                    }
                });
            }
            _ => return false,
        }
        self.queue_draw();
        true
    }

    fn report(
        &self,
        kind: MouseKind,
        button: Option<u32>,
        mods: Mods,
        mode: TermMode,
        (col, row): (usize, usize),
        moved: bool,
    ) -> bool {
        let imp = self.imp();
        let code = match (kind, button) {
            (MouseKind::Motion, _) => {
                let held = imp.button.get();
                let wanted = mode.contains(TermMode::MOUSE_MOTION)
                    || (held.is_some() && mode.contains(TermMode::MOUSE_DRAG));
                if !moved || !wanted {
                    return false;
                }
                held.unwrap_or(3)
            }
            (_, Some(b @ 1..=3)) => {
                let code = b as u8 - 1;
                imp.button.set((kind == MouseKind::Press).then_some(code));
                code
            }
            _ => return false,
        };
        let sgr = mode.contains(TermMode::SGR_MOUSE);
        if let Some(bytes) = keys::mouse(kind, code, mods, col, row, sgr)
            && let Some(session) = &*imp.session.borrow()
        {
            session.write(bytes);
        }
        true
    }

    /// Where the event happened inside this widget: events carry surface coordinates.
    fn local(&self, event: &gdk::Event) -> Option<(f64, f64)> {
        let (x, y) = event.position()?;
        let native = self.native()?;
        let (dx, dy) = native.surface_transform();
        let at = graphene::Point::new((x - dx) as f32, (y - dy) as f32);
        let p = native.compute_point(self, &at)?;
        Some((p.x() as f64, p.y() as f64))
    }
}

fn mods(state: gdk::ModifierType) -> Mods {
    Mods {
        shift: state.contains(gdk::ModifierType::SHIFT_MASK),
        alt: state.contains(gdk::ModifierType::ALT_MASK),
        ctrl: state.contains(gdk::ModifierType::CONTROL_MASK),
    }
}

fn named_key(key: gdk::Key) -> Option<Key> {
    use gdk::Key as K;
    Some(match key {
        K::Return | K::KP_Enter | K::ISO_Enter => Key::Enter,
        K::Tab | K::ISO_Left_Tab | K::KP_Tab => Key::Tab,
        K::BackSpace => Key::Backspace,
        K::Escape => Key::Escape,
        K::Up | K::KP_Up => Key::Up,
        K::Down | K::KP_Down => Key::Down,
        K::Left | K::KP_Left => Key::Left,
        K::Right | K::KP_Right => Key::Right,
        K::Home | K::KP_Home => Key::Home,
        K::End | K::KP_End => Key::End,
        K::Page_Up | K::KP_Page_Up => Key::PageUp,
        K::Page_Down | K::KP_Page_Down => Key::PageDown,
        K::Insert | K::KP_Insert => Key::Insert,
        K::Delete | K::KP_Delete => Key::Delete,
        K::F1 => Key::F(1),
        K::F2 => Key::F(2),
        K::F3 => Key::F(3),
        K::F4 => Key::F(4),
        K::F5 => Key::F(5),
        K::F6 => Key::F(6),
        K::F7 => Key::F(7),
        K::F8 => Key::F(8),
        K::F9 => Key::F(9),
        K::F10 => Key::F(10),
        K::F11 => Key::F(11),
        K::F12 => Key::F(12),
        _ => return None,
    })
}

fn save_image(texture: &gdk::Texture) -> Option<PathBuf> {
    let dir = glib::user_data_dir().join("hangar-term").join("clips");
    std::fs::create_dir_all(&dir).ok()?;
    let stamp = glib::real_time() / 1000;
    let path = dir.join(format!("{stamp}.png"));
    std::fs::write(&path, texture.save_to_png_bytes()).ok()?;
    Some(path)
}
