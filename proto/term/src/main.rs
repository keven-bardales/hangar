mod bench;
mod keys;
mod load;
mod palette;
#[cfg(unix)]
mod selftest;
mod session;
mod view;

use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::subclass::prelude::*;
use gtk4::{self as gtk, glib};

use view::TermView;

const USAGE: &str = "hangar-term [--panes N] [--command CMD] [--font NAME]
            [--bench [--seconds N] [--vte]]
  --command  run in every pane; without it, a shell
  --bench    run the built-in load in every pane, print the measurements and exit
  --vte      draw with VTE instead (Unix, built with --features vte)
  --shot PATH   after three seconds, write the panes as a PNG and exit
  --self-test   drive one pane's keys, paste, selection and scrolling, and exit (Unix)";

#[cfg(windows)]
const FONT: &str = "Cascadia Mono";
#[cfg(not(windows))]
const FONT: &str = "Monospace";

struct Args {
    panes: usize,
    command: Option<String>,
    font: String,
    bench: bool,
    seconds: u64,
    vte: bool,
    shot: Option<String>,
    self_test: bool,
}

fn parse() -> Result<Args, String> {
    let mut args = Args {
        panes: 1,
        command: None,
        font: FONT.to_string(),
        bench: false,
        seconds: 20,
        vte: false,
        shot: None,
        self_test: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut value = || it.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--panes" => {
                args.panes = value()?.parse().ok().filter(|n| *n > 0).ok_or("bad --panes")?
            }
            "--command" => args.command = Some(value()?),
            "--font" => args.font = value()?,
            "--seconds" => args.seconds = value()?.parse().map_err(|_| "bad --seconds")?,
            "--shot" => args.shot = Some(value()?),
            "--self-test" => args.self_test = true,
            "--bench" => args.bench = true,
            "--vte" => args.vte = true,
            _ => return Err(format!("unknown argument {arg}")),
        }
    }
    if args.vte && !cfg!(all(unix, feature = "vte")) {
        return Err("built without VTE: use --features vte on Unix".to_string());
    }
    Ok(args)
}

/// What one pane runs.
fn program(args: &Args) -> (String, Vec<String>) {
    #[cfg(unix)]
    if args.self_test {
        return ("/bin/bash".to_string(), vec!["-c".to_string(), selftest::CHILD.to_string()]);
    }
    if args.bench && args.command.is_none() {
        let exe = std::env::current_exe().expect("own path");
        return (exe.to_string_lossy().into_owned(), vec!["--load".to_string()]);
    }
    #[cfg(windows)]
    let (shell, run) = ("cmd.exe", ["/C"].as_slice());
    #[cfg(not(windows))]
    let (shell, run) = ("/bin/bash", ["-i", "-c"].as_slice());
    let run = match &args.command {
        Some(command) => run.iter().map(|s| s.to_string()).chain([command.clone()]).collect(),
        None => Vec::new(),
    };
    (shell.to_string(), run)
}

fn main() -> glib::ExitCode {
    if std::env::args().nth(1).as_deref() == Some("--load") {
        load::run();
        return glib::ExitCode::SUCCESS;
    }
    let args = match parse() {
        Ok(args) => Rc::new(args),
        Err(error) => {
            eprintln!("{error}\n{USAGE}");
            return glib::ExitCode::FAILURE;
        }
    };
    let app = gtk::Application::builder()
        .application_id("dev.hangar.term")
        .flags(gtk::gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.connect_activate(move |app| build(app, &args));
    app.run_with_args::<&str>(&[])
}

type Send = Box<dyn Fn(&str)>;
type Extra = Box<dyn Fn() -> String>;

fn build(app: &gtk::Application, args: &Rc<Args>) {
    let grid = gtk::Grid::builder().row_spacing(2).column_spacing(2).build();
    grid.set_row_homogeneous(true);
    grid.set_column_homogeneous(true);
    let columns = (args.panes as f64).sqrt().ceil() as usize;
    let bench = Rc::new(bench::Bench::default());
    let (first, send, extra) = if args.vte {
        vte_panes(args, &grid, columns, &bench)
    } else {
        own_panes(args, &grid, columns, &bench)
    };
    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title("hangar-term")
        .default_width(1600)
        .default_height(900)
        .child(&grid)
        .build();
    window.present();
    first.grab_focus();
    if let Some(path) = args.shot.clone() {
        let grid = grid.clone();
        glib::timeout_add_seconds_local_once(3, move || {
            let saved = shot(&grid, &path);
            std::process::exit(if saved { 0 } else { 1 });
        });
    }
    #[cfg(unix)]
    if args.self_test {
        selftest::run(first.downcast_ref::<TermView>().expect("own pane"));
    }
    if args.bench {
        let renderer = window.renderer().map(|r| r.type_().name().to_string());
        let label = format!(
            "{} with {} panes, renderer {}",
            if args.vte { "VTE" } else { "hangar-term" },
            args.panes,
            renderer.unwrap_or_default()
        );
        bench.run(window.upcast_ref(), args.seconds, label, send, extra);
    }
}

fn shot(widget: &gtk::Grid, path: &str) -> bool {
    let snapshot = gtk::Snapshot::new();
    let (w, h) = (widget.width() as f64, widget.height() as f64);
    gtk::WidgetPaintable::new(Some(widget)).snapshot(&snapshot, w, h);
    let renderer = widget.native().and_then(|n| n.renderer());
    let (Some(node), Some(renderer)) = (snapshot.to_node(), renderer) else { return false };
    renderer.render_texture(&node, None).save_to_png(path).is_ok()
}

fn own_panes(
    args: &Args,
    grid: &gtk::Grid,
    columns: usize,
    bench: &Rc<bench::Bench>,
) -> (gtk::Widget, Send, Extra) {
    let (program, argv) = program(args);
    let views: Vec<TermView> = (0..args.panes)
        .map(|i| {
            let view = TermView::new(&args.font, program.clone(), argv.clone(), None);
            grid.attach(&view, (i % columns) as i32, (i / columns) as i32, 1, 1);
            view
        })
        .collect();
    let first = views[0].clone();
    let seen = bench.clone();
    first.connect_title(move |title| seen.title(title));
    let target = first.clone();
    let send = Box::new(move |text: &str| target.feed_child(text.as_bytes()));
    let extra = Box::new(move || {
        let sum = |f: fn(&view::TermViewImp) -> u64| views.iter().map(|v| f(v.imp())).sum::<u64>();
        let (built, reused) = (sum(|v| v.rows_built.get()), sum(|v| v.rows_reused.get()));
        format!("rows built {built}, moved or unchanged {reused}")
    });
    (first.upcast(), send, extra)
}

#[cfg(all(unix, feature = "vte"))]
#[allow(deprecated)]
fn vte_panes(
    args: &Args,
    grid: &gtk::Grid,
    columns: usize,
    bench: &Rc<bench::Bench>,
) -> (gtk::Widget, Send, Extra) {
    use vte4::prelude::*;
    // The title callbacks are deprecated, and the same ones Hangar relies on today.
    let (program, argv) = program(args);
    let argv: Vec<&str> =
        std::iter::once(program.as_str()).chain(argv.iter().map(String::as_str)).collect();
    let panes: Vec<vte4::Terminal> = (0..args.panes)
        .map(|i| {
            // The settings Hangar uses for speed, in `src/pane.rs`.
            let t = vte4::Terminal::new();
            t.set_font(Some(&gtk::pango::FontDescription::from_string(&format!(
                "{} 11",
                args.font
            ))));
            t.set_scrollback_lines(5_000);
            t.set_cursor_blink_mode(vte4::CursorBlinkMode::Off);
            t.set_text_blink_mode(vte4::TextBlinkMode::Never);
            t.set_audible_bell(false);
            t.set_enable_bidi(false);
            t.set_enable_shaping(false);
            t.set_scroll_unit_is_pixels(true);
            t.set_hexpand(true);
            t.set_vexpand(true);
            t.spawn_async(
                vte4::PtyFlags::DEFAULT,
                None,
                &argv,
                &["TERM=xterm-256color", "COLORTERM=truecolor"],
                glib::SpawnFlags::DEFAULT,
                || {},
                -1,
                None::<&gtk::gio::Cancellable>,
                |result| {
                    if let Err(error) = result {
                        eprintln!("hangar-term: {error}");
                    }
                },
            );
            grid.attach(&t, (i % columns) as i32, (i / columns) as i32, 1, 1);
            t
        })
        .collect();
    let first = panes[0].clone();
    let seen = bench.clone();
    first.connect_window_title_changed(move |t| {
        seen.title(&t.window_title().unwrap_or_default());
    });
    let target = first.clone();
    let send = Box::new(move |text: &str| target.feed_child(text.as_bytes()));
    (first.upcast(), send, Box::new(String::new))
}

#[cfg(not(all(unix, feature = "vte")))]
fn vte_panes(
    args: &Args,
    grid: &gtk::Grid,
    columns: usize,
    bench: &Rc<bench::Bench>,
) -> (gtk::Widget, Send, Extra) {
    own_panes(args, grid, columns, bench)
}
