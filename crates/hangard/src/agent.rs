//! The `hangar` commands that let an agent do what the window does: read another session's
//! details, its pull request, media and background work, the events log, a review and a
//! definition; and set a state, snooze, wake, remove a worktree, open a folder outside,
//! forget a view or turn "No molestar" on.
//!
//! Each one arrives as a control request (`files::take_control_requests`), so the caller's
//! account was already checked against the session it names. Answers are the text the
//! command prints, in Spanish like every other answer.

use crate::daemon::Daemon;
use hangar_core::accounts::Pin;
use hangar_core::clock;
use hangar_core::control::{self, Session};
use hangar_core::ids::now_ms;
use hangar_proto::code::{Cursor, Point, ReviewBase, ReviewFrom};
use hangar_proto::{CodeAnswer, CodeRequest, LogEvent, PrStatus, SessionDetail, What};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// How often a waiting `hangar events` looks at the log again.
const EVENTS_POLL: Duration = Duration::from_millis(250);

/// Which sessions the caller may see; `None` is the user, who sees them all.
pub type Visible = Option<HashSet<String>>;

fn sees(visible: &Visible, session: &str) -> bool {
    visible.as_ref().is_none_or(|ids| ids.contains(session))
}

/// `hangar sessions --detail` and `hangar status-of`: each session the caller may see, with
/// what the daemon knows beyond its state.
pub fn detail(daemon: &Daemon, asked: &[String], visible: &Visible) -> Result<String, String> {
    let snapshot = daemon.snapshot();
    let details = daemon.details();
    let now = now_ms();
    let offset = clock::local_offset_secs();
    let mut blocks = Vec::new();
    for id in asked.iter().filter(|id| sees(visible, id)) {
        let Some(session) = snapshot.sessions.iter().find(|s| &s.id == id) else { continue };
        let detail = details.iter().find(|d| &d.session == id).cloned().unwrap_or_default();
        blocks.push(describe(session, &detail, now, offset));
    }
    match (blocks.is_empty(), asked.len()) {
        (true, 1) => Err(control::NOT_FOUND_SESSION.into()),
        (true, _) => Ok("Sin sesiones.".into()),
        (false, _) => Ok(blocks.join("\n")),
    }
}

fn describe(session: &Session, detail: &SessionDetail, now: u64, offset: i64) -> String {
    let mut lines = vec![format!("{}  {}", session.id, session.name)];
    let waiting = session.waiting.as_deref().map(|w| format!(" ({w})")).unwrap_or_default();
    let asleep = if session.asleep { " · dormida" } else { "" };
    let branch = match session.branch.is_empty() {
        true => String::new(),
        false => format!(" · {}", session.branch),
    };
    lines.push(format!("    {} · {}{waiting}{asleep}{branch}", session.project, session.state));
    lines.push(format!("    carpeta: {}", session.folder.display()));
    if let Some(estado) = &detail.estado {
        lines.push(format!("    estado: {estado}"));
    }
    if let Some(need) = &detail.need {
        lines.push(format!("    {need}"));
    }
    if let Some(pr) = &detail.pr {
        lines.push(format!("    {}", pr_line(pr)));
    }
    if let Some(usage) = &detail.usage {
        let mut parts = Vec::new();
        if let Some(percent) = usage.context_percent {
            parts.push(format!("contexto {percent}%"));
        } else if let Some(tokens) = usage.context_tokens {
            parts.push(format!("contexto {} mil tokens", tokens / 1000));
        }
        if let Some(model) = &usage.model {
            parts.push(model.clone());
        }
        if let Some(cents) = usage.cost_cents {
            parts.push(format!("US$ {}.{:02}", cents / 100, cents % 100));
        }
        if !parts.is_empty() {
            lines.push(format!("    {}", parts.join(" · ")));
        }
    }
    for server in &detail.servers {
        let alive = if server.alive { "responde" } else { "no responde" };
        lines.push(format!("    servidor: {} ({alive})", server.url));
    }
    if let Some(until) = detail.snoozed_until.filter(|until| *until > now) {
        lines.push(format!("    pospuesta hasta las {}", clock::hhmm(until, offset)));
    }
    lines.join("\n")
}

fn pr_state(state: &str) -> &str {
    match state {
        "open" => "abierto",
        "draft" => "borrador",
        "merged" => "integrado",
        "closed" => "cerrado",
        other => other,
    }
}

fn pr_line(pr: &PrStatus) -> String {
    let checks = &pr.checks;
    let mut line = format!("PR #{} {}", pr.number, pr_state(&pr.state));
    if checks.passing + checks.failing + checks.running > 0 {
        line.push_str(&format!(
            " · checks: {} bien, {} fallando, {} corriendo",
            checks.passing, checks.failing, checks.running
        ));
    }
    if let Some(review) = &pr.review {
        line.push_str(&format!(" · revisión: {}", review_word(review)));
    }
    line
}

fn review_word(review: &str) -> &str {
    match review {
        "approved" => "aprobado",
        "changes-requested" => "piden cambios",
        "review-required" => "falta revisión",
        other => other,
    }
}

/// `hangar pr`: the session's pull request in full.
pub fn pr(daemon: &Daemon, session: &str) -> Result<String, String> {
    let detail = daemon.details().into_iter().find(|d| d.session == session);
    let Some(detail) = detail else { return Err(control::NOT_FOUND_SESSION.into()) };
    let Some(pr) = detail.pr else {
        return Ok("esa sesión no tiene pull request (o todavía no lo busqué)".into());
    };
    let mut lines = vec![pr_line(&pr)];
    if !pr.title.is_empty() {
        lines.push(format!("  {}", pr.title));
    }
    if !pr.url.is_empty() {
        lines.push(format!("  {}", pr.url));
    }
    for failed in &pr.checks.failed {
        lines.push(format!("  falla: {failed}"));
    }
    Ok(lines.join("\n"))
}

/// One logged event as a line: when, which session, and what happened.
pub fn event_line(event: &LogEvent, offset: i64) -> String {
    let what = match &event.what {
        What::Asked { need: Some(need) } => format!("te necesita: {need}"),
        What::Asked { need: None } => "te necesita".into(),
        What::Finished { estado: Some(estado) } => format!("terminó: {estado}"),
        What::Finished { estado: None } => "terminó".into(),
        What::Estado { text } => format!("estado: {text}"),
        What::Pr { before: None, now } => format!("apareció {}", pr_line(now)),
        What::Pr { now, .. } => format!("cambió {}", pr_line(now)),
        What::Other => "otro cambio".into(),
    };
    let held = if event.held { " (retenido por No molestar)" } else { "" };
    let title = if event.title.is_empty() { &event.project } else { &event.title };
    format!("{}  {}  {title} · {what}{held}", clock::hhmm(event.at_ms, offset), event.session)
}

/// `hangar events`: the events after `since`, waiting up to `wait_ms` (and never past
/// `deadline_ms`) for a first one.
pub fn events(
    daemon: &Daemon,
    since: u64,
    wait_ms: u64,
    deadline_ms: u64,
    visible: &Visible,
) -> String {
    let until = (now_ms() + wait_ms).min(deadline_ms.saturating_sub(1_000));
    loop {
        let found: Vec<LogEvent> =
            daemon.events_since(since).into_iter().filter(|e| sees(visible, &e.session)).collect();
        if !found.is_empty() || now_ms() >= until {
            if found.is_empty() {
                return "Sin eventos.".into();
            }
            let offset = clock::local_offset_secs();
            return found.iter().map(|e| event_line(e, offset)).collect::<Vec<_>>().join("\n");
        }
        std::thread::sleep(EVENTS_POLL);
    }
}

/// A session's folder and its conversation's transcript, when it has one.
fn transcript_of(daemon: &Daemon, session: &str) -> Result<(PathBuf, Option<PathBuf>), String> {
    let inner = daemon.lock();
    let entry = inner.entry(session).ok_or(control::NOT_FOUND_SESSION)?;
    let cwd = entry.record.cwd.clone();
    let claude = entry.record.claude_session.clone();
    drop(inner);
    let transcript = claude.and_then(|id| hangar_core::chat::transcript(&id, &cwd));
    Ok((cwd, transcript))
}

fn conversation(transcript: &Path) -> Result<hangar_chat::Conversation, String> {
    let text = std::fs::read_to_string(transcript)
        .map_err(|e| format!("no pude leer {}: {e}", transcript.display()))?;
    Ok(hangar_chat::Conversation::parse(&text))
}

/// Files a conversation names that are pictures, videos or documents.
const MEDIA: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "svg", "pdf", "mp4", "mov", "webm", "docx", "xlsx",
    "pptx", "csv", "html",
];

/// The media files a piece of text names, as they exist on disk: absolute, or inside `cwd`.
fn media_paths(text: &str, cwd: &Path) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for word in text.split(|c: char| c.is_whitespace() || "`'\"()[]<>,".contains(c)) {
        let word = word.trim_end_matches(['.', ':', ';', '!', '?']);
        let extension = Path::new(word).extension().map(|e| e.to_string_lossy().to_lowercase());
        if !extension.is_some_and(|e| MEDIA.contains(&e.as_str())) {
            continue;
        }
        let path = match Path::new(word).is_absolute() {
            true => PathBuf::from(word),
            false => cwd.join(word),
        };
        if path.is_file() && !paths.contains(&path) {
            paths.push(path);
        }
    }
    paths
}

/// `hangar media`: every image a conversation carries and every media file it names.
pub fn media(daemon: &Daemon, session: &str) -> Result<String, String> {
    let (cwd, transcript) = transcript_of(daemon, session)?;
    match transcript {
        Some(transcript) => media_in(&transcript, &cwd),
        None => Ok(NO_CONVERSATION.into()),
    }
}

/// What a session without a conversation yet answers to `hangar media` and `hangar tasks`.
const NO_CONVERSATION: &str = "esa sesión todavía no tiene conversación";

fn media_in(transcript: &Path, cwd: &Path) -> Result<String, String> {
    let conversation = conversation(transcript)?;
    let mut lines = Vec::new();
    let mut named: Vec<PathBuf> = Vec::new();
    for entry in conversation.entries() {
        let turn = &entry.turn;
        let who = match turn.speaker {
            hangar_core::chat::Speaker::User => "vos",
            hangar_core::chat::Speaker::Agent => "el agente",
        };
        let at = when(&turn.at);
        for image in &entry.images {
            let kb = (image.encoded_len * 3 / 4).div_ceil(1024);
            lines.push(format!("{at}  {who}  imagen {} de {kb} KB en el turno", image.media_type));
        }
        let mut texts = vec![turn.text.as_str()];
        for step in &turn.steps {
            if let hangar_core::chat::Step::Tool(tool) = step {
                texts.push(&tool.summary);
                texts.push(&tool.result);
                texts.push(&tool.input);
            }
        }
        for text in texts {
            for path in media_paths(text, cwd) {
                if !named.contains(&path) {
                    lines.push(format!("{at}  {who}  {}", path.display()));
                    named.push(path);
                }
            }
        }
    }
    match lines.is_empty() {
        true => Ok("Esa conversación no compartió imágenes ni documentos.".into()),
        false => Ok(lines.join("\n")),
    }
}

/// A transcript's timestamp, `2026-11-28T13:00:05.123Z`, as `2026-11-28 13:00 UTC`.
fn when(at: &str) -> String {
    match at.get(..16) {
        Some(short) if at.len() > 16 => format!("{} UTC", short.replace('T', " ")),
        _ => at.to_string(),
    }
}

/// `hangar tasks`: the session's subagents and the commands it left in the background.
pub fn tasks(daemon: &Daemon, session: &str) -> Result<String, String> {
    match transcript_of(daemon, session)?.1 {
        Some(transcript) => tasks_in(&transcript),
        None => Ok(NO_CONVERSATION.into()),
    }
}

fn tasks_in(transcript: &Path) -> Result<String, String> {
    let mut lines = Vec::new();
    let subagents = hangar_chat::subagents_of(transcript)
        .map_err(|e| format!("no pude leer sus subagentes: {e}"))?;
    for agent in subagents {
        let kind = agent.agent_type.as_deref().unwrap_or("subagente");
        let what = agent.description.as_deref().unwrap_or("");
        let done = if agent.finished { "terminado" } else { "corriendo" };
        let background = if agent.background { " · en segundo plano" } else { "" };
        lines.push(format!("subagente {kind} · {what} · {done}{background} · {}", agent.agent_id));
    }
    for entry in conversation(transcript)?.entries() {
        for step in &entry.turn.steps {
            let hangar_core::chat::Step::Tool(tool) = step else { continue };
            let Some(background) = hangar_chat::background_in(&tool.result) else { continue };
            let size = std::fs::metadata(&background.output).map(|m| m.len()).ok();
            let size =
                size.map(|s| format!(" ({s} bytes)")).unwrap_or_else(|| " (ya no está)".into());
            lines.push(format!(
                "comando {} · {} · salida: {}{size}",
                background.id,
                tool.summary,
                background.output.display()
            ));
        }
    }
    match lines.is_empty() {
        true => Ok("Esa sesión no tiene subagentes ni comandos en segundo plano.".into()),
        false => Ok(lines.join("\n")),
    }
}

/// The review base a `--base` word names.
pub fn review_base(word: &str) -> Option<ReviewBase> {
    match word {
        "session" | "sesion" | "sesión" => Some(ReviewBase::Session),
        "uncommitted" | "sin-commitear" => Some(ReviewBase::Uncommitted),
        "branch" | "rama" => Some(ReviewBase::Branch),
        _ => None,
    }
}

/// `hangar review`: what the session changed, as the "Revisión" view lists it.
pub fn review(daemon: &Arc<Daemon>, session: &str, base: &str) -> Result<String, String> {
    let base = review_base(base).ok_or_else(|| format!("no conozco la base «{base}»"))?;
    let request = CodeRequest::Review { session: session.to_string(), base };
    let answer = daemon.code.handle(request, &daemon.code_sessions())?;
    let CodeAnswer::Review { base, from, files, viewed } = answer else {
        return Err("el daemon contestó otra cosa a la revisión".into());
    };
    if files.is_empty() {
        return Ok("Sin cambios para revisar.".into());
    }
    let since = match from {
        ReviewFrom::SessionStart => "desde que empezó la sesión",
        ReviewFrom::BranchBase => "desde que la rama salió de la principal",
        ReviewFrom::Requested => "desde la base pedida",
    };
    let commit = base.map(|b| format!(" ({})", &b[..b.len().min(8)])).unwrap_or_default();
    let mut lines =
        vec![format!("{} archivos cambiados {since}{commit}, {viewed} vistos", files.len())];
    for file in files {
        let diff = &file.diff;
        let seen = if file.viewed { "  visto" } else { "" };
        let binary = if diff.binary { " binario" } else { "" };
        lines.push(format!(
            "{} {}  +{} -{}{binary}{seen}",
            diff.status.mark(),
            diff.path,
            diff.added,
            diff.removed
        ));
    }
    Ok(lines.join("\n"))
}

/// `hangar def`: where the name at a place of a session's file is defined.
pub fn definition(
    daemon: &Arc<Daemon>,
    session: &str,
    path: &Path,
    line: u32,
    column: u32,
) -> Result<String, String> {
    let cwd = daemon.lock().entry(session).map(|e| e.record.cwd.clone());
    let cwd = cwd.ok_or(control::NOT_FOUND_SESSION)?;
    let cursor =
        Cursor { worktree: cwd, path: path.to_path_buf(), at: Point { line, column }, text: None };
    match daemon.code.handle(CodeRequest::Definition { cursor }, &daemon.code_sessions())? {
        CodeAnswer::Places { places } if places.is_empty() => {
            Ok("el servidor de lenguaje no encontró dónde se define".into())
        }
        CodeAnswer::Places { places } => Ok(places
            .iter()
            .map(|p| {
                let at = p.span.start;
                format!("{}:{}:{}", p.path.display(), at.line + 1, at.column + 1)
            })
            .collect::<Vec<_>>()
            .join("\n")),
        CodeAnswer::Unavailable { install: Some(install), message, .. } => {
            Err(format!("{message}. Se instala con: {install}"))
        }
        CodeAnswer::Unavailable { message, .. } => Err(message),
        _ => Err("el daemon contestó otra cosa a la definición".into()),
    }
}

/// `hangar mark <id> working|needs-you|done`; pausing has its own command.
pub fn set_state(daemon: &Daemon, session: &str, state: &str) -> Result<String, String> {
    if !["working", "needs-you", "done"].contains(&state) {
        return Err(format!("no conozco el estado {state}: working, needs-you o done"));
    }
    daemon.mark(session, state).map(|_| String::new())
}

/// `hangar snooze`: off when `until` is 0 or past.
pub fn snooze(daemon: &Daemon, session: &str, until: u64) -> Result<String, String> {
    daemon.snooze(session, until)?;
    Ok(match until > now_ms() {
        true => format!("pospuesta hasta las {}", clock::hhmm(until, clock::local_offset_secs())),
        false => "ya no está pospuesta".into(),
    })
}

/// `hangar wake`: an agent's wake starts on the folder's account, never on a question.
pub fn wake(daemon: &Arc<Daemon>, session: &str) -> Result<String, String> {
    let asleep = daemon.lock().entry(session).map(|e| e.live.is_none());
    match asleep {
        None => Err(control::NOT_FOUND_SESSION.into()),
        Some(false) => Ok("esa sesión ya estaba despierta".into()),
        Some(true) => daemon.wake(session, None, Pin::Folder).map(|_| "la desperté".into()),
    }
}

/// `hangar view <nombre> --delete`: the view of that name that shows exactly `projects`.
pub fn delete_view(daemon: &Daemon, name: &str, projects: &[PathBuf]) -> Result<String, String> {
    let mut inner = daemon.lock();
    let before = inner.config.views.len();
    inner.config.views.retain(|v| !v.is_view(name, projects));
    if inner.config.views.len() == before {
        return Err(format!("no encontré la vista «{name}»"));
    }
    inner.config.save();
    Ok(format!("borré la vista «{name}»"))
}

/// `hangar outside`: the session's folder in VS Code, the file manager or a terminal.
pub fn outside(daemon: &Daemon, session: &str, program: &str) -> Result<String, String> {
    let cwd = daemon.lock().entry(session).map(|e| e.record.cwd.clone());
    let cwd = cwd.ok_or(control::NOT_FOUND_SESSION)?;
    let at = control::OUTSIDE
        .iter()
        .position(|p| *p == program)
        .ok_or_else(|| format!("no conozco «{program}»: code, files o terminal"))?;
    let programs = hangar_core::platform::outside_programs(hangar_core::platform::Os::CURRENT);
    let (label, command, args) = programs[at];
    hangar_core::platform::command(command)
        .args(args)
        .arg(&cwd)
        .spawn()
        .map(|_| format!("abrí {} en {label}", cwd.display()))
        .map_err(|e| format!("no pude abrir {command}: {e}"))
}

/// `hangar quiet`.
pub fn quiet(daemon: &Daemon, on: bool, until: Option<u64>) -> String {
    daemon.set_quiet(on, until);
    match (on, until) {
        (false, _) => "No molestar apagado".into(),
        (true, None) => "No molestar encendido hasta que lo apagues".into(),
        (true, Some(until)) => format!(
            "No molestar encendido hasta las {}",
            clock::hhmm(until, clock::local_offset_secs())
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conversation_s_media_are_the_files_it_names_that_exist() {
        let dir = std::env::temp_dir().join(format!("hangard-media-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("shots")).unwrap();
        std::fs::write(dir.join("shots/a.png"), b"x").unwrap();
        std::fs::write(dir.join("notes.txt"), b"x").unwrap();
        let text =
            "Guardé `shots/a.png`. También shots/gone.png y notes.txt, y shots/a.png otra vez.";
        assert_eq!(media_paths(text, &dir), vec![dir.join("shots/a.png")]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A transcript of two turns: the user pastes a screenshot, the agent names a file it saved
    /// and leaves a command running in the background; and one subagent beside it.
    fn transcript_in(dir: &Path) -> PathBuf {
        let image =
            r#"{"type":"image","source":{"type":"base64","media_type":"image/png","data":"AAAA"}}"#;
        let user = format!(
            r#"{{"type":"user","timestamp":"2026-11-28T13:00:05.000Z","message":{{"role":"user","content":[{{"type":"text","text":"mirá"}},{image}]}}}}"#
        );
        let agent = r#"{"type":"assistant","timestamp":"2026-11-28T13:01:00.000Z","message":{"role":"assistant","content":[{"type":"text","text":"Guardé shots/a.png"},{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"npm run dev"}}]}}"#;
        let result = r#"{"type":"user","timestamp":"2026-11-28T13:01:01.000Z","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"Command running in background with ID: b7. Output is being written to: /tmp/b7.output"}]}}"#;
        let transcript = dir.join("s1.jsonl");
        std::fs::write(
            &transcript,
            format!(
                "{user}
{agent}
{result}
"
            ),
        )
        .unwrap();
        let subagents = dir.join("s1/subagents");
        std::fs::create_dir_all(&subagents).unwrap();
        std::fs::write(subagents.join("agent-a1.jsonl"), "").unwrap();
        std::fs::write(
            subagents.join("agent-a1.meta.json"),
            r#"{"agentType":"Explore","description":"Mapear","finished":true}"#,
        )
        .unwrap();
        transcript
    }

    #[test]
    fn media_and_tasks_list_what_a_conversation_shared_and_started() {
        let dir = std::env::temp_dir().join(format!("hangard-tasks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("shots")).unwrap();
        std::fs::write(dir.join("shots/a.png"), b"x").unwrap();
        let transcript = transcript_in(&dir);
        let media = media_in(&transcript, &dir).unwrap();
        assert!(media.contains("2026-11-28 13:00 UTC  vos  imagen image/png"), "{media}");
        assert!(media.contains(&dir.join("shots/a.png").display().to_string()), "{media}");
        let tasks = tasks_in(&transcript).unwrap();
        assert!(tasks.contains("subagente Explore · Mapear · terminado · a1"), "{tasks}");
        assert!(tasks.contains("comando b7"), "{tasks}");
        assert!(tasks.contains("salida: /tmp/b7.output"), "{tasks}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_event_line_says_when_who_and_what() {
        let event = LogEvent {
            seq: 1,
            at_ms: 1_795_870_800_000,
            session: "s1".into(),
            title: "KEV-1 login".into(),
            project: "hangar".into(),
            what: What::Asked { need: Some("elegir el color".into()) },
            notify: false,
            held: true,
        };
        assert_eq!(
            event_line(&event, 0),
            "13:00  s1  KEV-1 login · te necesita: elegir el color (retenido por No molestar)"
        );
        assert_eq!(review_base("rama"), Some(ReviewBase::Branch));
        assert_eq!(review_base("x"), None);
        assert_eq!(when("2026-11-28T13:00:05.123Z"), "2026-11-28 13:00 UTC");
    }
}
