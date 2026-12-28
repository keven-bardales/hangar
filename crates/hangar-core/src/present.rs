//! What `hangar present` shows: a deck of slides built from the paths, addresses or deck file
//! an agent names. The command line builds it, so the window gets absolute paths it only has to
//! draw and Markdown already read, and every mistake reaches the agent as an error it can fix.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Most slides one presentation holds; past it the command refuses rather than drown the window.
pub const MAX_SLIDES: usize = 200;

/// Largest Markdown or text file a slide reads, in bytes.
pub const MAX_TEXT: u64 = 256 * 1024;

/// What a slide holds.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", content = "value", rename_all = "kebab-case")]
pub enum Body {
    Image(PathBuf),
    /// Several pictures side by side, such as a before and an after.
    Grid(Vec<PathBuf>),
    Video(PathBuf),
    Pdf(PathBuf),
    Html(PathBuf),
    /// A web address: a claude.ai page shows inside the window, any other opens in the browser.
    Url(String),
    Markdown(String),
    /// The JSON body of a ```hangar block, drawn the way the chat draws it.
    Component(String),
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Slide {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Markdown shown under the slide: what to look at and why.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub body: Body,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Deck {
    #[serde(default)]
    pub title: String,
    pub slides: Vec<Slide>,
}

/// One slide of a deck file, as an agent writes it: a title, a note and exactly one content key.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct SlideFile {
    title: Option<String>,
    note: Option<String>,
    image: Option<String>,
    images: Option<Vec<String>>,
    video: Option<String>,
    pdf: Option<String>,
    html: Option<String>,
    url: Option<String>,
    markdown: Option<String>,
    file: Option<String>,
    hangar: Option<serde_json::Value>,
    /// A source file, drawn as code; `lines` (`40-80`) picks part of it.
    code: Option<String>,
    lines: Option<String>,
    /// What `git diff` shows for these arguments in the deck's folder: `HEAD~1`, `main...`,
    /// or empty for what is not committed.
    diff: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DeckFile {
    #[serde(default)]
    title: Option<String>,
    slides: Vec<SlideFile>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Image,
    Video,
    Pdf,
    Html,
    Markdown,
    Text,
}

fn kind_of(path: &Path) -> Option<Kind> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" => Kind::Image,
        "mp4" | "m4v" | "webm" | "mov" => Kind::Video,
        "pdf" => Kind::Pdf,
        "html" | "htm" => Kind::Html,
        "md" | "markdown" => Kind::Markdown,
        "txt" | "log" | "json" | "csv" | "sql" | "diff" | "patch" => Kind::Text,
        _ => return None,
    })
}

fn is_address(arg: &str) -> bool {
    let lower = arg.to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://")
}

/// `asked` against `base`, as an existing absolute path.
fn existing(base: &Path, asked: &str) -> Result<PathBuf, String> {
    let path = base.join(asked);
    crate::platform::canonicalize(&path).map_err(|_| format!("no existe «{asked}»"))
}

fn read_text(path: &Path) -> Result<String, String> {
    let shown = path.display();
    let size = std::fs::metadata(path).map_err(|e| format!("no pude leer {shown}: {e}"))?.len();
    if size > MAX_TEXT {
        return Err(format!("{shown} pasa de {} KB; mostrá un extracto", MAX_TEXT / 1024));
    }
    std::fs::read_to_string(path).map_err(|e| format!("no pude leer {shown}: {e}"))
}

/// The slide of one file, by what its extension says it is.
fn file_slide(path: PathBuf) -> Result<Slide, String> {
    let title = path.file_name().map(|n| n.to_string_lossy().into_owned());
    let body = match kind_of(&path) {
        Some(Kind::Image) => Body::Image(path),
        Some(Kind::Video) => Body::Video(path),
        Some(Kind::Pdf) => Body::Pdf(path),
        Some(Kind::Html) => Body::Html(path),
        Some(Kind::Markdown) => Body::Markdown(read_text(&path)?),
        Some(Kind::Text) => {
            let lang = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_string();
            Body::Markdown(format!("```{lang}\n{}\n```", read_text(&path)?.trim_end()))
        }
        None => {
            return Err(format!(
                "no sé mostrar «{}»: usá imágenes, videos, PDF, HTML, Markdown o texto",
                path.display()
            ));
        }
    };
    Ok(Slide { title, note: None, body })
}

/// The files of a folder that a slide can show, by name.
fn folder_slides(folder: &Path) -> Result<Vec<Slide>, String> {
    let entries = std::fs::read_dir(folder)
        .map_err(|e| format!("no pude leer la carpeta {}: {e}", folder.display()))?;
    let mut files: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file() && kind_of(p).is_some())
        .collect();
    files.sort();
    if files.is_empty() {
        return Err(format!("la carpeta {} no tiene nada que mostrar", folder.display()));
    }
    files.into_iter().map(file_slide).collect()
}

/// Most lines a `code` slide shows; past it the agent picks a part with `lines`.
pub const MAX_CODE_LINES: usize = 400;

/// Lines `from-to` (from 1) of a source file, as a fenced block in its language.
fn code_excerpt(path: &Path, lines: Option<&str>) -> Result<String, String> {
    let text = read_text(path)?;
    let all: Vec<&str> = text.lines().collect();
    let (from, to) = match lines {
        None => (1, all.len()),
        Some(range) => {
            let bad = || format!("lines espera «desde-hasta», como 40-80, no «{range}»");
            let (a, b) = range.split_once('-').ok_or_else(bad)?;
            let a: usize = a.trim().parse().map_err(|_| bad())?;
            let b: usize = b.trim().parse().map_err(|_| bad())?;
            if a == 0 || b < a {
                return Err(bad());
            }
            (a, b.min(all.len()))
        }
    };
    if from > all.len() {
        return Err(format!("{} tiene {} líneas", path.display(), all.len()));
    }
    if to + 1 - from > MAX_CODE_LINES {
        return Err(format!("son más de {MAX_CODE_LINES} líneas: elegí una parte con lines"));
    }
    let lang = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
    Ok(format!("```{lang}\n{}\n```", all[from - 1..to].join("\n")))
}

/// `git diff` of `range` in `folder`, refused when empty so the slide is never blank.
fn git_diff(folder: &Path, range: &str) -> Result<String, String> {
    let mut command = crate::platform::command("git");
    command.arg("-C").arg(folder).args(["diff", "--no-color", "--no-ext-diff"]);
    command.args(range.split_whitespace());
    let out = command.output().map_err(|e| format!("no pude correr git: {e}"))?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr);
        return Err(format!("git diff {range} falló: {}", why.trim()));
    }
    let patch = String::from_utf8_lossy(&out.stdout).into_owned();
    if patch.trim().is_empty() {
        return Err(format!("git diff {range} no muestra cambios"));
    }
    if patch.len() as u64 > MAX_TEXT {
        return Err(format!("el diff pasa de {} KB: nombrá archivos", MAX_TEXT / 1024));
    }
    Ok(patch)
}

/// The slides of a deck file, its paths taken from the file's own folder.
fn deck_slides(file: DeckFile, base: &Path) -> Result<Vec<Slide>, String> {
    let mut slides = Vec::new();
    for (n, asked) in file.slides.into_iter().enumerate() {
        let at = |e: String| format!("diapositiva {}: {e}", n + 1);
        let SlideFile {
            title,
            note,
            image,
            images,
            video,
            pdf,
            html,
            url,
            markdown,
            file,
            hangar,
            code,
            lines,
            diff,
        } = asked;
        let given = [
            image.is_some(),
            images.is_some(),
            video.is_some(),
            pdf.is_some(),
            html.is_some(),
            url.is_some(),
            markdown.is_some(),
            file.is_some(),
            hangar.is_some(),
            code.is_some(),
            diff.is_some(),
        ]
        .iter()
        .filter(|g| **g)
        .count();
        if given != 1 {
            return Err(at(
                "necesita exactamente uno de image, images, video, pdf, html, url, markdown, \
                 file, hangar, code o diff"
                    .into(),
            ));
        }
        if lines.is_some() && code.is_none() {
            return Err(at("lines va solo con code".into()));
        }
        let path = |p: &str| existing(base, p).map_err(at);
        let mut slide = if let Some(p) = image {
            Slide { title: None, note: None, body: Body::Image(path(&p)?) }
        } else if let Some(list) = images {
            let paths = list.iter().map(|p| path(p)).collect::<Result<Vec<_>, _>>()?;
            if paths.is_empty() {
                return Err(at("images está vacío".into()));
            }
            Slide { title: None, note: None, body: Body::Grid(paths) }
        } else if let Some(p) = video {
            Slide { title: None, note: None, body: Body::Video(path(&p)?) }
        } else if let Some(p) = pdf {
            Slide { title: None, note: None, body: Body::Pdf(path(&p)?) }
        } else if let Some(p) = html {
            Slide { title: None, note: None, body: Body::Html(path(&p)?) }
        } else if let Some(u) = url {
            if !is_address(&u) {
                return Err(at(format!("«{u}» no es una dirección http o https")));
            }
            Slide { title: None, note: None, body: Body::Url(u) }
        } else if let Some(text) = markdown {
            Slide { title: None, note: None, body: Body::Markdown(text) }
        } else if let Some(p) = file {
            let mut slide = file_slide(path(&p)?).map_err(at)?;
            slide.title = None;
            slide
        } else if let Some(value) = hangar {
            if value.get("type").and_then(|t| t.as_str()).is_none() {
                return Err(at("hangar necesita un objeto con \"type\"".into()));
            }
            Slide { title: None, note: None, body: Body::Component(value.to_string()) }
        } else if let Some(p) = code {
            let text = code_excerpt(&path(&p)?, lines.as_deref()).map_err(at)?;
            Slide { title: Some(p), note: None, body: Body::Markdown(text) }
        } else if let Some(range) = diff {
            let patch = git_diff(base, &range).map_err(at)?;
            let component = serde_json::json!({ "type": "diff", "patch": patch });
            Slide { title: None, note: None, body: Body::Component(component.to_string()) }
        } else {
            return Err(at("diapositiva sin contenido".into()));
        };
        slide.title = title.filter(|t| !t.trim().is_empty()).or(slide.title.take());
        slide.note = note.filter(|t| !t.trim().is_empty());
        slides.push(slide);
    }
    Ok(slides)
}

/// Builds the deck of `hangar present`'s arguments, read from `cwd`: files, folders, web
/// addresses or a deck file (`.json` with `slides`). `title` wins over a deck file's own.
pub fn build(args: &[String], cwd: &Path, title: Option<String>) -> Result<Deck, String> {
    if args.is_empty() {
        return Err(
            "nada que mostrar: nombrá archivos, carpetas, direcciones o un deck .json".into()
        );
    }
    let mut deck = Deck::default();
    for arg in args {
        if is_address(arg) {
            deck.slides.push(Slide { title: None, note: None, body: Body::Url(arg.clone()) });
            continue;
        }
        let path = existing(cwd, arg)?;
        if path.is_dir() {
            deck.slides.extend(folder_slides(&path)?);
            continue;
        }
        let is_json = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("json"));
        if is_json && let Some(file) = deck_file(&path)? {
            let base = path.parent().map(Path::to_path_buf).unwrap_or_else(|| cwd.to_path_buf());
            if deck.title.is_empty() {
                deck.title = file.title.clone().unwrap_or_default();
            }
            deck.slides.extend(deck_slides(file, &base)?);
            continue;
        }
        deck.slides.push(file_slide(path)?);
    }
    if let Some(title) = title {
        deck.title = title;
    }
    if deck.slides.len() > MAX_SLIDES {
        return Err(format!("son {} diapositivas; el máximo es {MAX_SLIDES}", deck.slides.len()));
    }
    Ok(deck)
}

/// A `.json` that holds `slides` is a deck file; any other JSON is shown as text.
fn deck_file(path: &Path) -> Result<Option<DeckFile>, String> {
    let text = read_text(path)?;
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else { return Ok(None) };
    if value.get("slides").is_none() {
        return Ok(None);
    }
    serde_json::from_value(value)
        .map(Some)
        .map_err(|e| format!("{} no es un deck válido: {e}", path.display()))
}

/// Whether a web address may show inside the window: only claude.ai pages, as in the artifact
/// viewer, so the embedded page never becomes a browser for anything.
pub fn embeddable(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default().to_ascii_lowercase();
    host == "claude.ai" || host.ends_with(".claude.ai")
}

/// What a slide is, in a word, for the strip and the command's answer.
pub fn label(body: &Body) -> &'static str {
    match body {
        Body::Image(_) => "imagen",
        Body::Grid(_) => "imágenes",
        Body::Video(_) => "video",
        Body::Pdf(_) => "PDF",
        Body::Html(_) => "página",
        Body::Url(_) => "enlace",
        Body::Markdown(_) => "texto",
        Body::Component(_) => "componente",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let dir =
                std::env::temp_dir().join(format!("hangar-present-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }

        fn file(&self, name: &str, text: &str) -> PathBuf {
            let path = self.0.join(name);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(&path, text).unwrap();
            crate::platform::canonicalize(&path).unwrap()
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn files_become_slides_by_their_kind() {
        let s = Scratch::new("kinds");
        let png = s.file("a.png", "x");
        let mp4 = s.file("b.mp4", "x");
        s.file("c.md", "# Hola");
        s.file("d.log", "line\n");
        let deck = build(&args(&["a.png", "b.mp4", "c.md", "d.log"]), &s.0, None).unwrap();
        let bodies: Vec<Body> = deck.slides.into_iter().map(|s| s.body).collect();
        assert_eq!(
            bodies,
            vec![
                Body::Image(png),
                Body::Video(mp4),
                Body::Markdown("# Hola".into()),
                Body::Markdown("```log\nline\n```".into()),
            ]
        );
    }

    #[test]
    fn a_folder_shows_its_files_in_name_order() {
        let s = Scratch::new("folder");
        let b = s.file("ev/b.png", "x");
        let a = s.file("ev/a.png", "x");
        s.file("ev/notes.bin", "x");
        let deck = build(&args(&["ev"]), &s.0, Some("FS-810".into())).unwrap();
        assert_eq!(deck.title, "FS-810");
        let bodies: Vec<Body> = deck.slides.into_iter().map(|s| s.body).collect();
        assert_eq!(bodies, vec![Body::Image(a), Body::Image(b)]);
    }

    #[test]
    fn a_deck_file_reads_its_paths_from_its_own_folder() {
        let s = Scratch::new("deck");
        let before = s.file("ev/before.png", "x");
        let after = s.file("ev/after.png", "x");
        s.file(
            "ev/deck.json",
            r#"{"title": "Evidencia", "slides": [
                {"title": "Antes y después", "note": "La fecha cambia", "images": ["before.png", "after.png"]},
                {"markdown": "**Listo**"},
                {"hangar": {"type": "callout", "tone": "ok", "text": "pasa"}},
                {"url": "https://claude.ai/artifact/x"}
            ]}"#,
        );
        let deck = build(&args(&["ev/deck.json"]), &s.0, None).unwrap();
        assert_eq!(deck.title, "Evidencia");
        assert_eq!(deck.slides[0].title.as_deref(), Some("Antes y después"));
        assert_eq!(deck.slides[0].note.as_deref(), Some("La fecha cambia"));
        assert_eq!(deck.slides[0].body, Body::Grid(vec![before, after]));
        assert_eq!(deck.slides[1].body, Body::Markdown("**Listo**".into()));
        assert!(matches!(&deck.slides[2].body, Body::Component(json) if json.contains("callout")));
        assert_eq!(deck.slides[3].body, Body::Url("https://claude.ai/artifact/x".into()));
    }

    #[test]
    fn mistakes_name_what_to_fix() {
        let s = Scratch::new("errors");
        s.file("two.json", r#"{"slides": [{"image": "a.png", "video": "b.mp4"}]}"#);
        s.file("missing.json", r#"{"slides": [{"image": "nope.png"}]}"#);
        s.file("x.exe", "x");
        let err = |list: &[&str]| build(&args(list), &s.0, None).unwrap_err();
        assert!(err(&["two.json"]).contains("diapositiva 1: necesita exactamente uno"));
        assert!(err(&["missing.json"]).contains("no existe «nope.png»"));
        assert!(err(&["x.exe"]).contains("no sé mostrar"));
        assert!(err(&["gone.png"]).contains("no existe «gone.png»"));
        assert!(err(&[]).contains("nada que mostrar"));
    }

    #[test]
    fn a_code_slide_shows_the_lines_asked_for() {
        let s = Scratch::new("code");
        s.file("src/lib.rs", "fn a() {}\nfn b() {}\nfn c() {}\n");
        s.file(
            "deck.json",
            r#"{"slides": [{"code": "src/lib.rs", "lines": "2-3"}, {"code": "src/lib.rs", "lines": "3-1"}]}"#,
        );
        let err = build(&args(&["deck.json"]), &s.0, None).unwrap_err();
        assert!(err.contains("diapositiva 2: lines espera"), "{err}");
        s.file("deck.json", r#"{"slides": [{"code": "src/lib.rs", "lines": "2-3"}]}"#);
        let deck = build(&args(&["deck.json"]), &s.0, None).unwrap();
        assert_eq!(deck.slides[0].title.as_deref(), Some("src/lib.rs"), "named by its file");
        assert_eq!(deck.slides[0].body, Body::Markdown("```rs\nfn b() {}\nfn c() {}\n```".into()));
    }

    #[test]
    fn a_diff_slide_shows_what_git_changed() {
        let s = Scratch::new("diff");
        let git = |args: &[&str]| {
            let ok = crate::platform::command("git").arg("-C").arg(&s.0).args(args).output();
            assert!(ok.is_ok_and(|o| o.status.success()), "git {args:?}");
        };
        git(&["init", "-q"]);
        git(&["config", "user.email", "t@t"]);
        git(&["config", "user.name", "t"]);
        s.file("a.txt", "uno\n");
        git(&["add", "."]);
        git(&["commit", "-qm", "a"]);
        s.file("a.txt", "dos\n");
        s.file("deck.json", r#"{"slides": [{"title": "Lo que cambió", "diff": ""}]}"#);
        let deck = build(&args(&["deck.json"]), &s.0, None).unwrap();
        assert_eq!(deck.slides[0].title.as_deref(), Some("Lo que cambió"));
        assert!(
            matches!(&deck.slides[0].body, Body::Component(json) if json.contains("+dos")),
            "{:?}",
            deck.slides[0].body
        );
        s.file("deck.json", r#"{"slides": [{"diff": "HEAD"}]}"#);
        git(&["checkout", "-q", "a.txt"]);
        let err = build(&args(&["deck.json"]), &s.0, None).unwrap_err();
        assert!(err.contains("no muestra cambios"), "{err}");
    }

    #[test]
    fn json_without_slides_is_shown_as_text() {
        let s = Scratch::new("json");
        s.file("data.json", r#"{"a": 1}"#);
        let deck = build(&args(&["data.json"]), &s.0, None).unwrap();
        assert_eq!(deck.slides[0].body, Body::Markdown("```json\n{\"a\": 1}\n```".into()));
    }

    #[test]
    fn only_claude_pages_embed() {
        assert!(embeddable("https://claude.ai/artifact/abc"));
        assert!(embeddable("https://www.claude.ai/x"));
        assert!(!embeddable("http://claude.ai/x"));
        assert!(!embeddable("https://claude.ai.evil.com/x"));
        assert!(!embeddable("https://example.com"));
    }

    #[test]
    fn the_deck_travels_as_json() {
        let deck = Deck {
            title: "t".into(),
            slides: vec![Slide { title: None, note: None, body: Body::Url("https://x".into()) }],
        };
        let text = serde_json::to_string(&deck).unwrap();
        assert_eq!(serde_json::from_str::<Deck>(&text).unwrap(), deck);
    }
}
