//! A window with one editor or one review, for screenshots and timing; not shipped.
//!
//! cargo run --release -p hangar-editor --example demo -- <scene> [out.png]
//!   scenes: rust, tsx-peek, find, multi, refs, diff-split, diff-inline, tree
//! cargo run --release -p hangar-editor --example demo -- bench
//!
//! With `out.png` the window photographs itself after a moment and closes.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use hangar_editor::buffer::Selection;
use hangar_editor::diff::{DiffMessage, DiffView};
use hangar_editor::editor::{Editor, Message, Outcome};
use hangar_editor::glue::{
    self, Diagnostic, FileEdits, LanguageHost, Place, Point, Reply, Request, Severity, Span, Symbol,
};
use hangar_editor::keymap::Command;
use hangar_editor::{Theme, diff_view, view};
use iced::{Element, Task};

const FONTS: [&[u8]; 6] = [
    include_bytes!("../../hangar-next/assets/fonts/Inter-Regular.ttf"),
    include_bytes!("../../hangar-next/assets/fonts/Inter-Medium.ttf"),
    include_bytes!("../../hangar-next/assets/fonts/Inter-SemiBold.ttf"),
    include_bytes!("../../hangar-next/assets/fonts/JetBrainsMono-Regular.ttf"),
    include_bytes!("../../hangar-next/assets/fonts/JetBrainsMono-Bold.ttf"),
    include_bytes!("../../hangar-next/assets/fonts/NotoSansSymbols2-Regular.ttf"),
];

/// Answers every language request from fixed places in the scratch files.
struct FakeHost {
    places: Vec<Place>,
}

impl LanguageHost for FakeHost {
    fn definition(&self, _: &Request) -> Reply<Vec<Place>> {
        glue::ready(Ok(self.places.iter().take(1).cloned().collect()))
    }
    fn implementations(&self, _: &Request) -> Reply<Vec<Place>> {
        glue::ready(Ok(self.places.clone()))
    }
    fn references(&self, _: &Request) -> Reply<Vec<Place>> {
        glue::ready(Ok(self.places.clone()))
    }
    fn hover(&self, _: &Request) -> Reply<Option<String>> {
        glue::ready(Ok(Some("fn total(items: &[CartItem]) -> Money".into())))
    }
    fn symbols(&self, _: &Request) -> Reply<Vec<Symbol>> {
        glue::ready(Ok(Vec::new()))
    }
    fn rename(&self, _: &Request, _: &str) -> Reply<Vec<FileEdits>> {
        glue::ready(Ok(Vec::new()))
    }
}

enum Body {
    Editor(Box<Editor>),
    Review(Box<DiffView>),
}

struct Demo {
    body: Body,
    host: FakeHost,
    out: Option<PathBuf>,
}

#[derive(Debug, Clone)]
enum Msg {
    Editor(Message),
    Diff(DiffMessage),
    Shoot,
    Shot(iced::window::Screenshot),
}

fn scratch() -> PathBuf {
    let dir = std::env::temp_dir().join("hangar-editor-demo");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn place(path: &Path, line: u32) -> Place {
    Place {
        path: path.to_path_buf(),
        span: Span { start: Point { line, column: 0 }, end: Point { line, column: 4 } },
    }
}

const TSX: &str = r#"import { useMemo } from "react";
import type { CartItem, Money } from "./types";
import { formatMoney } from "../lib/format";

interface CartProps {
  items: CartItem[];
  currency: string;
  onCheckout?: () => void;
}

export function Cart({ items, currency, onCheckout }: CartProps) {
  const total = useMemo(() => totalOf(items), [items]);
  const empty = items.length === 0;

  if (empty) {
    return <p className="cart-empty">Tu carrito está vacío</p>;
  }

  return (
    <section className="cart">
      {items.map((item) => (
        <CartRow key={item.id} item={item} currency={currency} />
      ))}
      <footer>
        <strong>{formatMoney(total, currency)}</strong>
        <button disabled={!onCheckout} onClick={onCheckout}>
          Pagar
        </button>
      </footer>
    </section>
  );
}
"#;

const TYPES: &str = r#"// Shared cart types.
export type Money = { cents: number; currency: string };

export function totalOf(items: CartItem[]): Money {
  const cents = items.reduce((sum, item) => sum + item.price.cents * item.quantity, 0);
  return { cents, currency: items[0]?.price.currency ?? "USD" };
}

export interface CartItem {
  id: string;
  quantity: number;
  price: Money;
}
"#;

const PATCH: &str = r#"diff --git a/crates/hangar-core/src/client.rs b/crates/hangar-core/src/client.rs
--- a/crates/hangar-core/src/client.rs
+++ b/crates/hangar-core/src/client.rs
@@ -1,5 +1,8 @@
 use std::path::Path;
+use std::time::Duration;

+/// How many times the client retries before it reports hangard as down.
+pub const RETRY_LIMIT: u32 = 5;

 pub struct Client {
     stream: LocalSocket,
@@ -37,8 +40,11 @@ impl Client {
 impl Client {
     pub fn connect(path: &Path) -> anyhow::Result<Client> {
-        let stream = LocalSocket::connect(path)?;
+        let stream = connect_with_retry(path, RETRY_LIMIT)
+            .context("hangard is not running")?;
         Ok(Client::new(stream))
     }

-    pub fn close(self) {}
+    pub fn close(self) -> anyhow::Result<()> {
+        self.stream.shutdown()
+    }
 }
diff --git a/crates/hangar-core/src/retry.rs b/crates/hangar-core/src/retry.rs
new file mode 100644
--- /dev/null
+++ b/crates/hangar-core/src/retry.rs
@@ -0,0 +1,8 @@
+//! Backoff used by every client that talks to hangard.
+use std::time::Duration;
+
+pub fn backoff(attempt: u32) -> Duration {
+    Duration::from_millis(50 << attempt.min(6))
+}
+
+pub const MAX_WAIT: Duration = Duration::from_secs(5);
diff --git a/docs/daemon.md b/docs/daemon.md
--- a/docs/daemon.md
+++ b/docs/daemon.md
@@ -12,4 +12,4 @@ ## Reconnecting

-The client gives up after the first failed connection.
+The client retries five times, doubling the wait each time, before it reports hangard as down.

 Nothing else changes.
diff --git a/web/src/Cart.tsx b/web/src/Cart.tsx
--- a/web/src/Cart.tsx
+++ b/web/src/Cart.tsx
@@ -10,7 +10,7 @@ interface CartProps {

 export function Cart({ items, currency, onCheckout }: CartProps) {
-  const total = items.reduce((s, i) => s + i.price, 0);
+  const total = useMemo(() => totalOf(items), [items]);
   const empty = items.length === 0;

   if (empty) {
diff --git a/assets/logo.png b/assets/logo.png
Binary files a/assets/logo.png and b/assets/logo.png differ
diff --git a/src/old_name.rs b/src/new_name.rs
similarity index 100%
rename from src/old_name.rs
rename to src/new_name.rs
"#;

fn client_text() -> String {
    let mut lines = vec![
        "use std::path::Path;".to_string(),
        "use std::time::Duration;".into(),
        "".into(),
        "/// How many times the client retries before it reports hangard as down.".into(),
        "pub const RETRY_LIMIT: u32 = 5;".into(),
        "".into(),
        "pub struct Client {".into(),
        "    stream: LocalSocket,".into(),
    ];
    for n in 9..40 {
        lines.push(format!("    // field {n} of the client state"));
    }
    lines.extend(
        [
            "impl Client {",
            "    pub fn connect(path: &Path) -> anyhow::Result<Client> {",
            "        let stream = connect_with_retry(path, RETRY_LIMIT)",
            "            .context(\"hangard is not running\")?;",
            "        Ok(Client::new(stream))",
            "    }",
            "",
            "    pub fn close(self) -> anyhow::Result<()> {",
            "        self.stream.shutdown()",
            "    }",
            "}",
        ]
        .map(String::from),
    );
    lines.join("\n")
}

fn open(path: &Path, theme: Theme) -> Editor {
    match Editor::open(path, theme, None) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("demo: {}: {e}", path.display());
            std::process::exit(1);
        }
    }
}

fn boot(scene: &str, out: Option<PathBuf>) -> (Demo, Task<Msg>) {
    let theme = Theme::bundled("dark");
    let dir = scratch();
    let cart = dir.join("Cart.tsx");
    let types = dir.join("types.ts");
    let _ = std::fs::write(&cart, TSX);
    let _ = std::fs::write(&types, TYPES);
    let host = FakeHost { places: vec![place(&types, 3), place(&cart, 11), place(&types, 8)] };
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let body = match scene {
        "rust" => {
            let mut e = open(&crate_dir.join("src/ops.rs"), theme);
            e.minimap = true;
            e.go_to(108, 8);
            e.set_diagnostics(vec![Diagnostic {
                span: Span {
                    start: Point { line: 112, column: 12 },
                    end: Point { line: 112, column: 21 },
                },
                severity: Severity::Warning,
                message: "unused variable".into(),
            }]);
            Body::Editor(Box::new(e))
        }
        "tsx-peek" => {
            let mut e = open(&cart, theme);
            e.go_to(11, 24);
            e.show_peek(place(&types, 3));
            Body::Editor(Box::new(e))
        }
        "find" => {
            let mut e = open(&crate_dir.join("src/highlight.rs"), theme);
            e.go_to(95, 0);
            for m in [
                Message::FindQuery("styles".into()),
                Message::ToggleReplace,
                Message::ReplaceText("colours".into()),
            ] {
                let _ = e.update(m, &host);
            }
            Body::Editor(Box::new(e))
        }
        "multi" => {
            let mut e = open(&cart, theme);
            e.go_to(10, 0);
            e.set_selections(vec![Selection::cursor(e.buffer().offset(10, 32))]);
            for _ in 0..5 {
                let _ = e.update(Message::Command(Command::NextOccurrence), &host);
            }
            Body::Editor(Box::new(e))
        }
        "refs" => {
            let mut e = open(&cart, theme);
            e.go_to(11, 24);
            let _ = e.update(Message::Command(Command::References), &host);
            let _ = e.poll();
            e.show_hover(
                "fn totalOf(items: CartItem[]): Money\n\nSums the price of every item, in cents."
                    .into(),
            );
            Body::Editor(Box::new(e))
        }
        "diff-split" | "diff-inline" | "tree" => {
            let files = hangar_files::diff::parse(PATCH);
            let mut v = DiffView::new("Revisión · Esta sesión", files, Default::default(), theme);
            v.set_text(0, &client_text());
            v.set_mode(1, "100644", "100755");
            if scene == "diff-inline" {
                let _ = v.update(DiffMessage::SetSplit(false));
            }
            if scene == "tree" {
                let _ = v.update(DiffMessage::ToggleViewed(2));
                let _ = v.update(DiffMessage::Reveal(3));
            } else {
                let _ = v.update(DiffMessage::Press { row: 1, x: 40.0, clicks: 1 });
            }
            Body::Review(Box::new(v))
        }
        other => {
            eprintln!("demo: unknown scene {other}");
            std::process::exit(2);
        }
    };
    let mut demo = Demo { body, host, out };
    if let Body::Editor(e) = &mut demo.body {
        e.wait_for_highlights();
    }
    let task = if demo.out.is_some() {
        Task::perform(async { std::thread::sleep(Duration::from_millis(1500)) }, |_| Msg::Shoot)
    } else {
        Task::none()
    };
    (demo, task)
}

impl Demo {
    fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Editor(m) => {
                let Body::Editor(e) = &mut self.body else { return Task::none() };
                let (task, outcomes) = e.update(m, &self.host);
                for o in outcomes {
                    if let Outcome::Navigate { to, .. } = o {
                        eprintln!("demo: open {}:{}", to.path.display(), to.line + 1);
                    }
                }
                task.map(Msg::Editor)
            }
            Msg::Diff(m) => {
                let Body::Review(v) = &mut self.body else { return Task::none() };
                v.update(m).0.map(Msg::Diff)
            }
            Msg::Shoot => iced::window::latest().and_then(iced::window::screenshot).map(Msg::Shot),
            Msg::Shot(shot) => {
                if let Some(path) = &self.out {
                    match save_png(path, shot.size.width, shot.size.height, &shot.rgba) {
                        Ok(()) => println!("{}", path.display()),
                        Err(e) => eprintln!("demo: {e}"),
                    }
                }
                iced::exit()
            }
        }
    }

    fn view(&self) -> Element<'_, Msg> {
        match &self.body {
            Body::Editor(e) => view(e, true).map(Msg::Editor),
            Body::Review(v) => diff_view::view(v, true).map(Msg::Diff),
        }
    }

    fn subscription(&self) -> iced::Subscription<Msg> {
        match &self.body {
            Body::Editor(e) if e.busy() => {
                iced::window::frames().map(|_| Msg::Editor(Message::Poll))
            }
            _ => iced::Subscription::none(),
        }
    }
}

fn save_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(rgba).map_err(|e| e.to_string())
}

/// Opens, scrolls and types in a generated 100k-line file and prints how long each took.
fn bench() {
    let path = scratch().join("big.rs");
    let mut text = String::new();
    for i in 0..100_000 {
        match i % 10 {
            0 => text.push_str(&format!("pub fn function_{i}(value: u32) -> u32 {{\n")),
            9 => text.push_str("}\n"),
            _ => text.push_str(&format!(
                "    let item_{i} = value.wrapping_mul({i}) + \"text\".len() as u32; // note\n"
            )),
        }
    }
    if let Err(e) = std::fs::write(&path, &text) {
        eprintln!("bench: {e}");
        return;
    }
    let theme = Theme::bundled("dark");
    let t = Instant::now();
    let _ = std::fs::read(&path);
    println!("  read the bytes: {:.1?}", t.elapsed());
    let t = Instant::now();
    let _ = hangar_editor::buffer::Buffer::new(&text);
    println!("  build the rope: {:.1?}", t.elapsed());
    let t = Instant::now();
    let _ = hangar_editor::highlight::Grammar::of(hangar_editor::language::Lang::Rust);
    println!("  compile the Rust query (once per process): {:.1?}", t.elapsed());
    let t = Instant::now();
    let mut e = open(&path, theme);
    let opened = t.elapsed();
    e.wait_for_highlights();
    let coloured = t.elapsed();
    let (rows, _) = e.grid();
    let t = Instant::now();
    let screen = e.screen();
    let layout = t.elapsed();
    let t = Instant::now();
    e.scroll_rows(rows as isize);
    let _ = e.screen();
    let scrolled = t.elapsed();
    e.wait_for_highlights();
    let scrolled_coloured = t.elapsed();
    e.go_to(50_000, 4);
    e.wait_for_highlights();
    let t = Instant::now();
    e.type_text("x");
    let _ = e.screen();
    let typed = t.elapsed();
    e.wait_for_highlights();
    let typed_coloured = t.elapsed();
    let correct = e.highlights().version == e.buffer().version();
    println!("file: 100000 lines, {} bytes", text.len());
    println!("open (read + rope): {opened:.1?}");
    println!("first colours of the screen (full parse on the worker): {coloured:.1?}");
    println!("lay out one screen ({} rows): {layout:.2?}", screen.len());
    println!(
        "scroll a page: {scrolled:.2?} on the UI thread, colours there after {scrolled_coloured:.1?}"
    );
    println!(
        "type a char at line 50001: {typed:.2?} on the UI thread, re-coloured after {typed_coloured:.1?} (current version: {correct})"
    );
    let _ = std::fs::remove_file(&path);
}

fn main() -> iced::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let scene = args.first().cloned().unwrap_or_else(|| "rust".into());
    if scene == "bench" {
        bench();
        return Ok(());
    }
    let out = args.get(1).map(PathBuf::from);
    let mut app = iced::application(move || boot(&scene, out.clone()), Demo::update, Demo::view)
        .title("hangar-editor demo")
        .subscription(Demo::subscription)
        .default_font(hangar_editor::view::UI)
        .window(iced::window::Settings {
            size: iced::Size::new(1440.0, 900.0),
            ..Default::default()
        })
        .antialiasing(true);
    for bytes in FONTS {
        app = app.font(bytes);
    }
    app.run()
}
