//! The command line side of agent control: `hangar sessions`, `show`, `read`, `send`, `next`,
//! `new`, `link` and the rest. Each one reads the window's snapshot, keeps only the sessions of the caller's
//! Claude account, and leaves a request for the window when it has to act.

use super::{Action, Lookup, Reply, Request, Session, Snapshot, Target};
use crate::accounts::{self, Account, Resolver};
use crate::config::ViewRecord;
use crate::status::State;
use crate::view::{Grouping, Sort};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long a command waits for its turn on the screen unless `--wait` says otherwise. With
/// `REPLY_GRACE` it stays under the 120 seconds Claude Code's Bash tool allows a command.
const DEFAULT_WAIT_SECS: u64 = 100;

/// How long a command that does not touch the screen waits for the window.
const QUICK_WAIT_SECS: u64 = 15;

/// Extra time to read the window's own "timed out" answer after the deadline it was given.
const REPLY_GRACE: Duration = Duration::from_secs(3);

const POLL: Duration = Duration::from_millis(100);

/// Who runs the command, and how to tell which account any session belongs to.
struct Context {
    pane: Option<String>,
    caller: Option<Account>,
    resolver: Resolver,
}

impl Context {
    fn from_env() -> Context {
        let resolver = Resolver::system();
        // A pane's agent that is not Claude Code takes the account of the pane it runs in.
        let agent = accounts::current_agent_with(&resolver.home, |pane| {
            let folder = load_snapshot()
                .ok()
                .and_then(|s| s.sessions.into_iter().find(|s| s.id == pane).map(|s| s.folder))
                .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
            resolver.account_of(pane, &folder)
        });
        let pane = agent
            .as_ref()
            .and_then(|a| a.pane.clone())
            .or_else(|| std::env::var("HANGAR_PANE_ID").ok().filter(|p| !p.is_empty()));
        let caller = agent.map(|a| a.account);
        Context { pane, caller, resolver }
    }

    /// Whether the caller may see a folder at all, by the same rules the wrapper applies.
    fn may_use_folder(&self, folder: &Path) -> bool {
        self.may_use_folder_as(folder, None)
    }

    /// [`Context::may_use_folder`] for a session opening on `chosen`, the caller's own account
    /// from `--account`: then the folder rules no longer decide.
    fn may_use_folder_as(&self, folder: &Path, chosen: Option<&Account>) -> bool {
        match &self.caller {
            None => true,
            // A chosen account never needs the chats folder, so the config is read only without.
            Some(caller) if chosen.is_some() => {
                self.resolver.may_open_as(caller, chosen, folder, Path::new(""))
            }
            Some(caller) => {
                let base = crate::config::Config::load_or_seed().chats_dir;
                self.resolver.may_open(caller, folder, &base)
            }
        }
    }

    /// The account `--account` names, refused when unknown or, for an agent, not its own.
    fn chosen_account(&self, profile: Option<&str>) -> Result<Option<Account>, String> {
        profile
            .map(|p| {
                self.resolver.rules.chosen_account(p, self.caller.as_ref(), &self.resolver.home)
            })
            .transpose()
    }

    fn visible(&self, sessions: Vec<Session>) -> Vec<Session> {
        accounts::visible(sessions, self.caller.as_ref(), |s| {
            self.resolver.account_of(&s.id, &s.folder)
        })
    }
}

fn load_snapshot() -> Result<Snapshot, String> {
    let text = std::fs::read_to_string(super::snapshot_path())
        .map_err(|_| "Hangar no está abierto: no hay lista de sesiones".to_string())?;
    let snapshot: Snapshot =
        serde_json::from_str(&text).map_err(|e| format!("lista de sesiones ilegible: {e}"))?;
    if crate::ids::now_ms().saturating_sub(snapshot.written_ms) > super::STALE_MS {
        return Err("Hangar no está abierto: la lista de sesiones es vieja".into());
    }
    Ok(snapshot)
}

/// The sessions this caller may see, or an error already worded for the terminal.
fn visible_sessions(ctx: &Context) -> Result<(Snapshot, Vec<Session>), String> {
    let snapshot = load_snapshot()?;
    let sessions = ctx.visible(snapshot.sessions.clone());
    Ok((snapshot, sessions))
}

fn lookup(sessions: &[Session], query: &str) -> Result<Session, String> {
    match super::find(sessions, query) {
        Lookup::Found(session) => Ok(session.clone()),
        Lookup::NotFound => Err(format!("no encontré ninguna sesión que coincida con «{query}»")),
        Lookup::Ambiguous(hits) => {
            let mut message = format!("«{query}» coincide con varias sesiones; usá el id:");
            for hit in hits {
                message.push_str(&format!("\n  {}  {}", hit.id, hit.name));
            }
            Err(message)
        }
    }
}

/// Leaves a request for the window and waits for its answer.
fn submit(ctx: &Context, action: Action, wait_secs: u64) -> Result<Reply, String> {
    let id = crate::ids::new_id();
    let deadline_ms = crate::ids::now_ms() + wait_secs * 1000;
    let account = ctx.caller.as_ref().map(|a| a.dir().to_path_buf());
    let request =
        Request { id: id.clone(), caller: ctx.pane.clone(), deadline_ms, account, action };
    let requests = super::requests_dir();
    std::fs::create_dir_all(&requests)
        .and_then(|_| std::fs::create_dir_all(super::replies_dir()))
        .map_err(|e| format!("no pude preparar {}: {e}", requests.display()))?;
    let text = serde_json::to_string(&request).map_err(|e| e.to_string())?;
    // Written under a dot name and renamed, so the window never reads half a request.
    let partial = requests.join(format!(".{id}"));
    let file = requests.join(format!("{id}.json"));
    std::fs::write(&partial, text)
        .and_then(|_| std::fs::rename(&partial, &file))
        .map_err(|e| format!("no pude dejar el pedido: {e}"))?;
    let reply_path = super::replies_dir().join(format!("{id}.json"));
    let until = Instant::now() + Duration::from_secs(wait_secs) + REPLY_GRACE;
    while Instant::now() < until {
        if let Ok(text) = std::fs::read_to_string(&reply_path) {
            let _ = std::fs::remove_file(&reply_path);
            return serde_json::from_str(&text).map_err(|e| format!("respuesta ilegible: {e}"));
        }
        std::thread::sleep(POLL);
    }
    let _ = std::fs::remove_file(&file);
    Err("la ventana no contestó a tiempo. ¿Está Hangar abierto?".into())
}

/// Asks the window already open for this profile to come to the front and run `args`, waiting
/// at most `wait_secs` (plus the reply grace). `Ok` with `ok: false` when there is none.
pub fn raise_window(args: Vec<String>, wait_secs: u64) -> Result<Reply, String> {
    submit(&Context::from_env(), Action::Raise { args }, wait_secs)
}

fn finish(result: Result<Reply, String>) -> u8 {
    match result {
        Ok(reply) if reply.ok => {
            if !reply.message.is_empty() {
                println!("{}", reply.message);
            }
            0
        }
        Ok(reply) => {
            eprintln!("{}", reply.message);
            1
        }
        Err(message) => {
            eprintln!("{message}");
            1
        }
    }
}

fn fail(message: impl std::fmt::Display) -> u8 {
    eprintln!("{message}");
    1
}

/// Takes `--name value` out of `args`, leaving the rest.
fn take_value(args: &mut Vec<String>, flag: &str) -> Result<Option<String>, String> {
    let Some(at) = args.iter().position(|a| a == flag) else { return Ok(None) };
    if at + 1 >= args.len() {
        return Err(format!("{flag} necesita un valor"));
    }
    let value = args.remove(at + 1);
    args.remove(at);
    Ok(Some(value))
}

fn take_flag(args: &mut Vec<String>, flag: &str) -> bool {
    match args.iter().position(|a| a == flag) {
        Some(at) => {
            args.remove(at);
            true
        }
        None => false,
    }
}

fn take_wait(args: &mut Vec<String>, default: u64) -> Result<u64, String> {
    match take_value(args, "--wait")? {
        None => Ok(default),
        Some(secs) => secs.parse().map_err(|_| format!("--wait espera segundos, no «{secs}»")),
    }
}

/// `hangar sessions [query] [--detail]`
pub fn sessions(args: &[String]) -> u8 {
    let mut args = args.to_vec();
    let detail = take_flag(&mut args, "--detail");
    let ctx = Context::from_env();
    let (snapshot, sessions) = match visible_sessions(&ctx) {
        Ok(found) => found,
        Err(e) => return fail(e),
    };
    let query = args.join(" ");
    let shown: Vec<&Session> =
        sessions.iter().filter(|s| query.is_empty() || super::matches(s, &query)).collect();
    if shown.is_empty() {
        println!("Sin sesiones{}.", if query.is_empty() { "" } else { " que coincidan" });
        return 0;
    }
    if detail {
        let sessions = shown.iter().map(|s| s.id.clone()).collect();
        return finish(submit(&ctx, Action::Detail { sessions }, QUICK_WAIT_SECS));
    }
    for s in shown {
        let mark = if snapshot.active.as_deref() == Some(s.id.as_str()) { "▶" } else { " " };
        let waiting = s.waiting.as_deref().map(|w| format!(" ({w})")).unwrap_or_default();
        let sleep = if s.asleep { " · dormida" } else { "" };
        println!("{mark} {}  {}", s.id, s.name);
        println!("    {} · {}{waiting}{sleep}", s.project, s.state);
        println!("    {}", s.folder.display());
    }
    0
}

/// `hangar show <id|query> [--wait secs]`
pub fn show(args: &[String]) -> u8 {
    let mut args = args.to_vec();
    let wait = match take_wait(&mut args, DEFAULT_WAIT_SECS) {
        Ok(wait) => wait,
        Err(e) => return fail(e),
    };
    let query = args.join(" ");
    if query.is_empty() {
        return fail("usage: hangar show <id|búsqueda> [--wait segundos]");
    }
    let ctx = Context::from_env();
    let session = match visible_sessions(&ctx).and_then(|(_, s)| lookup(&s, &query)) {
        Ok(session) => session,
        Err(e) => return fail(e),
    };
    finish(submit(&ctx, Action::Show { session: session.id }, wait))
}

/// `hangar next [--wait secs]`
pub fn next(args: &[String]) -> u8 {
    let mut args = args.to_vec();
    let wait = match take_wait(&mut args, DEFAULT_WAIT_SECS) {
        Ok(wait) => wait,
        Err(e) => return fail(e),
    };
    let ctx = Context::from_env();
    let (snapshot, sessions) = match visible_sessions(&ctx) {
        Ok(found) => found,
        Err(e) => return fail(e),
    };
    let mut skip: Vec<&str> = Vec::new();
    if let Some(active) = snapshot.active.as_deref() {
        skip.push(active);
    }
    if let Some(own) = ctx.pane.as_deref() {
        skip.push(own);
    }
    let Some(session) = super::next(&sessions, &skip) else {
        println!("Ninguna sesión te está esperando.");
        return 0;
    };
    let reason = session.waiting.clone().unwrap_or_default();
    println!("{}  {} ({reason})", session.id, session.name);
    finish(submit(&ctx, Action::Show { session: session.id.clone() }, wait))
}

/// `hangar read <id|query> [lines] [--screen]`
pub fn read(args: &[String]) -> u8 {
    let mut args = args.to_vec();
    let screen = take_flag(&mut args, "--screen");
    let count = match args.last().map(|n| n.parse::<u32>()) {
        Some(Ok(n)) if args.len() > 1 => {
            args.pop();
            Some(n)
        }
        _ => None,
    };
    let query = args.join(" ");
    if query.is_empty() {
        return fail("usage: hangar read <id|búsqueda> [cuántos] [--screen]");
    }
    let ctx = Context::from_env();
    let session = match visible_sessions(&ctx).and_then(|(_, s)| lookup(&s, &query)) {
        Ok(session) => session,
        Err(e) => return fail(e),
    };
    if screen {
        let lines = count.unwrap_or(40);
        return finish(submit(
            &ctx,
            Action::Screen { session: session.id, lines },
            QUICK_WAIT_SECS,
        ));
    }
    let count = count.map(|n| n.to_string());
    show_chat(Some(&session.id), count.as_ref())
}

/// `hangar send <id|query> <text...> [--no-enter]`, or `--file <file> [text...]`
pub fn send(args: &[String]) -> u8 {
    let mut args = args.to_vec();
    let enter = !take_flag(&mut args, "--no-enter");
    let file = match take_value(&mut args, "--file") {
        Ok(file) => file,
        Err(e) => return fail(e),
    };
    if args.is_empty() || (file.is_none() && args.len() < 2) {
        return fail(
            "usage: hangar send <id|búsqueda> <texto...> [--no-enter] | \
             hangar send <id|búsqueda> --file <archivo> [texto...]",
        );
    }
    let query = args.remove(0);
    let text = args.join(" ");
    let ctx = Context::from_env();
    let session = match visible_sessions(&ctx).and_then(|(_, s)| lookup(&s, &query)) {
        Ok(session) => session,
        Err(e) => return fail(e),
    };
    if ctx.pane.as_deref() == Some(session.id.as_str()) {
        return fail("esa es tu propia sesión: no te escribo a vos mismo");
    }
    if let Some(file) = file {
        return send_file(&ctx, &session, &file, &text).unwrap_or_else(fail);
    }
    finish(submit(&ctx, Action::Send { session: session.id, text, enter }, QUICK_WAIT_SECS))
}

/// `hangar send <id|query> --file <file> [text...]`: the file is copied where attachments go
/// and the session is told its path, the way the window's "Adjuntar" does it.
fn send_file(ctx: &Context, session: &Session, file: &str, text: &str) -> Result<u8, String> {
    let missing = || format!("no encontré el archivo «{file}»");
    let path = crate::platform::canonicalize(file).map_err(|_| missing())?;
    let bytes = std::fs::read(&path).map_err(|_| missing())?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let saved = match crate::phone::image_kind(&bytes) {
        Some(kind) => crate::phone::save_image(&bytes, kind).map(|at| (at, true)),
        None => crate::phone::save_upload(&bytes, &name).map(|at| (at, false)),
    };
    let (at, image) = saved.map_err(|e| format!("no pude copiar el archivo: {e}"))?;
    let text = crate::phone::attached(text, &at, image, "desde otra sesión");
    let action = Action::Send { session: session.id.clone(), text, enter: true };
    Ok(finish(submit(ctx, action, QUICK_WAIT_SECS)))
}

/// `hangar link [--session <id|query>] <url|key>...`
///
/// Attaches to the caller's own session unless `--session` names another of its account.
pub fn link(args: &[String]) -> u8 {
    match link_inner(args) {
        Ok(code) => code,
        Err(e) => fail(e),
    }
}

fn link_inner(args: &[String]) -> Result<u8, String> {
    let mut args = args.to_vec();
    let other = take_value(&mut args, "--session")?;
    let links = link_args(&args)?;
    let ctx = Context::from_env();
    let session = match other {
        Some(query) => named(&ctx, &query)?.id,
        None => match ctx.pane.clone() {
            Some(pane) => pane,
            None => {
                return Err("hangar link se usa desde una sesión de Hangar: falta HANGAR_PANE_ID \
                            (o nombrá una con --session)"
                    .into());
            }
        },
    };
    load_snapshot()?;
    Ok(finish(submit(&ctx, Action::Link { session, links }, QUICK_WAIT_SECS)))
}

/// The links `hangar link` was given, each one checked to be something a session can hold.
fn link_args(args: &[String]) -> Result<Vec<String>, String> {
    if args.is_empty() {
        return Err(LINK_USAGE.into());
    }
    args.iter()
        .map(|arg| match crate::session_links::parse(arg) {
            Some(link) => Ok(link.canonical),
            None => Err(format!(
                "no reconozco «{arg}»: sirven pull requests de GitHub, tickets de Jira o Linear \
                 (el link o la clave, como FS-519) y artifacts de Claude"
            )),
        })
        .collect()
}

const LINK_USAGE: &str = "usage: hangar link [--session <id|búsqueda>] <link|clave>...";

/// `hangar projects`
pub fn projects(args: &[String]) -> u8 {
    if !args.is_empty() {
        return fail("usage: hangar projects");
    }
    let ctx = Context::from_env();
    for repo in crate::config::Config::load_or_seed().repos {
        if ctx.may_use_folder(&repo) {
            println!("{}  {}", crate::git::repo_name(&repo), repo.display());
        }
    }
    0
}

/// `hangar add-project <folder>`
pub fn add_project(args: &[String]) -> u8 {
    match add_project_inner(args) {
        Ok(code) => code,
        Err(e) => fail(e),
    }
}

fn add_project_inner(args: &[String]) -> Result<u8, String> {
    let [dir] = args else { return Err("usage: hangar add-project <carpeta>".into()) };
    let ctx = Context::from_env();
    load_snapshot()?;
    let missing = || format!("no encontré la carpeta «{dir}»");
    let repo = crate::platform::canonicalize(dir).map_err(|_| missing())?;
    if !ctx.may_use_folder(&repo) {
        return Err(missing());
    }
    Ok(finish(submit(&ctx, Action::AddProject { repo }, QUICK_WAIT_SECS)))
}

/// The one session a query names, among the ones the caller may see.
fn named(ctx: &Context, query: &str) -> Result<Session, String> {
    visible_sessions(ctx).and_then(|(_, sessions)| lookup(&sessions, query))
}

/// The project a name means, among the ones the caller may see.
fn named_project(ctx: &Context, name: &str) -> Result<PathBuf, String> {
    find_repo(ctx, &crate::config::Config::load_or_seed().repos, name)
}

/// The id of the session `query` names, among the ones the caller may see.
pub fn session_id(query: &str) -> Result<String, String> {
    named(&Context::from_env(), query).map(|s| s.id)
}

fn usage(text: &str) -> String {
    format!("usage: hangar {text}")
}

/// `hangar pause <id|query>`
pub fn pause(args: &[String]) -> u8 {
    let run = || -> Result<u8, String> {
        if args.is_empty() {
            return Err(usage("pause <id|búsqueda>"));
        }
        let ctx = Context::from_env();
        let session = named(&ctx, &args.join(" "))?.id;
        Ok(finish(submit(&ctx, Action::Pause { session, paused: true }, QUICK_WAIT_SECS)))
    };
    run().unwrap_or_else(fail)
}

/// `hangar resume <id|query>`
pub fn resume(args: &[String]) -> u8 {
    let run = || -> Result<u8, String> {
        if args.is_empty() {
            return Err(usage("resume <id|búsqueda>"));
        }
        let ctx = Context::from_env();
        let session = named(&ctx, &args.join(" "))?.id;
        Ok(finish(submit(&ctx, Action::Pause { session, paused: false }, QUICK_WAIT_SECS)))
    };
    run().unwrap_or_else(fail)
}

/// `hangar update <id|query>`
pub fn update(args: &[String]) -> u8 {
    let run = || -> Result<u8, String> {
        if args.is_empty() {
            return Err(usage("update <id|búsqueda>"));
        }
        let ctx = Context::from_env();
        let session = named(&ctx, &args.join(" "))?.id;
        Ok(finish(submit(&ctx, Action::Update { session }, DEFAULT_WAIT_SECS)))
    };
    run().unwrap_or_else(fail)
}

const MARK_USAGE: &str = "mark <id|búsqueda> read|unread|working|needs-you|done";

/// What `hangar mark` was asked: the session and the action, read or a state.
fn mark_args(args: &[String]) -> Result<(String, Action), String> {
    let Some((last, rest)) = args.split_last().filter(|(_, rest)| !rest.is_empty()) else {
        return Err(usage(MARK_USAGE));
    };
    let query = rest.join(" ");
    let action = match last.as_str() {
        "read" | "unread" => Action::Mark { session: String::new(), unread: last == "unread" },
        "working" | "needs-you" | "done" => {
            Action::SetState { session: String::new(), state: last.clone() }
        }
        _ => return Err(usage(MARK_USAGE)),
    };
    Ok((query, action))
}

/// `hangar mark <id|query> read|unread|working|needs-you|done`
pub fn mark(args: &[String]) -> u8 {
    let run = || -> Result<u8, String> {
        let (query, action) = mark_args(args)?;
        let ctx = Context::from_env();
        let id = named(&ctx, &query)?.id;
        let action = match action {
            Action::Mark { unread, .. } => Action::Mark { session: id, unread },
            Action::SetState { state, .. } => Action::SetState { session: id, state },
            other => other,
        };
        Ok(finish(submit(&ctx, action, QUICK_WAIT_SECS)))
    };
    run().unwrap_or_else(fail)
}

/// A command that names one session and asks the daemon about it: `hangar pr`, `media`,
/// `tasks`, `status-of` and `wake`.
fn about_session(args: &[String], what: &str, action: impl Fn(String) -> Action) -> u8 {
    let run = || -> Result<u8, String> {
        if args.is_empty() {
            return Err(usage(&format!("{what} <id|búsqueda>")));
        }
        let ctx = Context::from_env();
        let session = named(&ctx, &args.join(" "))?.id;
        Ok(finish(submit(&ctx, action(session), QUICK_WAIT_SECS)))
    };
    run().unwrap_or_else(fail)
}

/// `hangar status-of <id|query>`: another session's Estado, need, PR, context and servers.
pub fn status_of(args: &[String]) -> u8 {
    about_session(args, "status-of", |session| Action::Detail { sessions: vec![session] })
}

/// `hangar pr <id|query>`
pub fn pr(args: &[String]) -> u8 {
    about_session(args, "pr", |session| Action::Pr { session })
}

/// `hangar media <id|query>`
pub fn media(args: &[String]) -> u8 {
    about_session(args, "media", |session| Action::Media { session })
}

/// `hangar tasks <id|query>`
pub fn tasks(args: &[String]) -> u8 {
    about_session(args, "tasks", |session| Action::Tasks { session })
}

/// `hangar wake <id|query>`
pub fn wake(args: &[String]) -> u8 {
    about_session(args, "wake", |session| Action::Wake { session })
}

/// `hangar path <id|query>`: the folder a session works in, to `cd` into or read from.
pub fn path(args: &[String]) -> u8 {
    let run = || -> Result<u8, String> {
        if args.is_empty() {
            return Err(usage("path <id|búsqueda>"));
        }
        let session = named(&Context::from_env(), &args.join(" "))?;
        println!("{}", session.folder.display());
        Ok(0)
    };
    run().unwrap_or_else(fail)
}

const EVENTS_USAGE: &str = "events [--since 30m|2h|hh:mm] [--follow] [--wait segundos]";

/// How far back `hangar events` looks when `--since` does not say.
const EVENTS_SINCE_MS: u64 = 60 * 60 * 1000;

/// What `hangar events` asks for: since when, and how long to wait for a first one.
fn events_args(args: &[String], now: u64) -> Result<(u64, u64), String> {
    let mut args = args.to_vec();
    let follow = take_flag(&mut args, "--follow");
    let wait = take_wait(&mut args, DEFAULT_WAIT_SECS)?;
    let since = take_value(&mut args, "--since")?;
    if !args.is_empty() {
        return Err(usage(EVENTS_USAGE));
    }
    let since = match since {
        Some(text) if text.contains(':') => {
            // A clock time names the past here: today's, or yesterday's when still to come.
            let next = crate::clock::parse_until(&text, now).ok_or_else(|| usage(EVENTS_USAGE))?;
            next.saturating_sub(24 * 60 * 60 * 1000)
        }
        Some(text) => {
            now.saturating_sub(crate::clock::parse_span(&text).ok_or_else(|| usage(EVENTS_USAGE))?)
        }
        None if follow => now,
        None => now.saturating_sub(EVENTS_SINCE_MS),
    };
    Ok((since, if follow { wait * 1000 } else { 0 }))
}

/// `hangar events [--since 30m|hh:mm] [--follow] [--wait secs]`: what the daemon logged. With
/// `--follow` it waits for the next ones instead of returning at once.
pub fn events(args: &[String]) -> u8 {
    let run = || -> Result<u8, String> {
        let (since_ms, wait_ms) = events_args(args, crate::ids::now_ms())?;
        let ctx = Context::from_env();
        load_snapshot()?;
        let wait = QUICK_WAIT_SECS + wait_ms / 1000;
        Ok(finish(submit(&ctx, Action::Events { since_ms, wait_ms }, wait)))
    };
    run().unwrap_or_else(fail)
}

const REVIEW_USAGE: &str = "review <id|búsqueda> [--base session|uncommitted|branch]";

/// `hangar review <id|query> [--base session|uncommitted|branch]`
pub fn review(args: &[String]) -> u8 {
    let run = || -> Result<u8, String> {
        let mut args = args.to_vec();
        let base = take_value(&mut args, "--base")?.unwrap_or_else(|| "session".into());
        if args.is_empty() || !["session", "uncommitted", "branch"].contains(&base.as_str()) {
            return Err(usage(REVIEW_USAGE));
        }
        let ctx = Context::from_env();
        let session = named(&ctx, &args.join(" "))?.id;
        Ok(finish(submit(&ctx, Action::Review { session, base }, DEFAULT_WAIT_SECS)))
    };
    run().unwrap_or_else(fail)
}

const DEF_USAGE: &str = "def <id|búsqueda> <archivo:línea:columna>";

/// `src/app.rs:12:5`, counted from 1, as the path, the line and the character.
fn split_place(asked: &str) -> Option<(&str, u32, u32)> {
    let (rest, column) = asked.rsplit_once(':')?;
    let (path, line) = rest.rsplit_once(':')?;
    let (line, column) = (line.parse::<u32>().ok()?, column.parse::<u32>().ok()?);
    (line > 0 && column > 0 && !path.is_empty()).then_some((path, line, column))
}

/// The byte offset of character `column` (from 1) of `line`, which is what the daemon counts.
fn byte_column(line: &str, column: u32) -> u32 {
    line.chars().take(column as usize - 1).map(char::len_utf8).sum::<usize>() as u32
}

/// `hangar def <id|query> <file:line:column>`
pub fn def(args: &[String]) -> u8 {
    let run = || -> Result<u8, String> {
        let [query, place] = args else { return Err(usage(DEF_USAGE)) };
        let (file, line, column) = split_place(place).ok_or_else(|| usage(DEF_USAGE))?;
        let ctx = Context::from_env();
        let session = named(&ctx, query)?;
        let path = file_in(&session.folder, file)?;
        let text =
            std::fs::read_to_string(&path).map_err(|e| format!("no pude leer {file}: {e}"))?;
        let row = text.lines().nth(line as usize - 1).ok_or("ese archivo no tiene esa línea")?;
        let action = Action::Definition {
            session: session.id,
            path,
            line: line - 1,
            column: byte_column(row, column),
        };
        Ok(finish(submit(&ctx, action, DEFAULT_WAIT_SECS)))
    };
    run().unwrap_or_else(fail)
}

const SNOOZE_USAGE: &str = "snooze <id|búsqueda> <30m|2h|hh:mm|off>";

/// `hangar snooze <id|query> <30m|2h|hh:mm|off>`
pub fn snooze(args: &[String]) -> u8 {
    let run = || -> Result<u8, String> {
        let Some((when, rest)) = args.split_last().filter(|(_, rest)| !rest.is_empty()) else {
            return Err(usage(SNOOZE_USAGE));
        };
        let until_ms = match when.as_str() {
            "off" => 0,
            text => crate::clock::parse_until(text, crate::ids::now_ms())
                .ok_or_else(|| usage(SNOOZE_USAGE))?,
        };
        let ctx = Context::from_env();
        let session = named(&ctx, &rest.join(" "))?.id;
        Ok(finish(submit(&ctx, Action::Snooze { session, until_ms }, QUICK_WAIT_SECS)))
    };
    run().unwrap_or_else(fail)
}

/// `hangar remove-worktree <id|query> [--force]`
pub fn remove_worktree(args: &[String]) -> u8 {
    let run = || -> Result<u8, String> {
        let mut args = args.to_vec();
        let force = take_flag(&mut args, "--force");
        if args.is_empty() {
            return Err(usage("remove-worktree <id|búsqueda> [--force]"));
        }
        let ctx = Context::from_env();
        let session = named(&ctx, &args.join(" "))?.id;
        if ctx.pane.as_deref() == Some(session.as_str()) {
            return Err("esa es tu propia sesión: usá hangar close --worktree".into());
        }
        Ok(finish(submit(&ctx, Action::RemoveWorktree { session, force }, DEFAULT_WAIT_SECS)))
    };
    run().unwrap_or_else(fail)
}

/// `hangar outside <id|query> code|files|terminal`
pub fn outside(args: &[String]) -> u8 {
    let run = || -> Result<u8, String> {
        let Some((program, rest)) = args
            .split_last()
            .filter(|(p, rest)| !rest.is_empty() && super::OUTSIDE.contains(&p.as_str()))
        else {
            return Err(usage("outside <id|búsqueda> code|files|terminal"));
        };
        let ctx = Context::from_env();
        let session = named(&ctx, &rest.join(" "))?.id;
        let action = Action::Outside { session, program: program.clone() };
        Ok(finish(submit(&ctx, action, QUICK_WAIT_SECS)))
    };
    run().unwrap_or_else(fail)
}

/// `hangar views`: the saved views the caller may use, with what each one filters.
pub fn views(args: &[String]) -> u8 {
    if !args.is_empty() {
        return fail(usage("views"));
    }
    let ctx = Context::from_env();
    let config = crate::config::Config::load_or_seed();
    let mine: Vec<&ViewRecord> = config.views.iter().filter(|v| usable_view(&ctx, v)).collect();
    if mine.is_empty() {
        println!("Sin vistas guardadas.");
    }
    for view in mine {
        println!("{}  {}", view.name, view_summary(view));
    }
    0
}

/// Whether the caller may use a saved view: every project it shows is of its account.
fn usable_view(ctx: &Context, view: &ViewRecord) -> bool {
    view.chosen_projects().iter().all(|p| ctx.may_use_folder(p))
}

/// What a saved view filters, in a line.
fn view_summary(view: &ViewRecord) -> String {
    let mut parts = Vec::new();
    if !view.states.is_empty() {
        parts.push(format!("estados {}", view.states.join(",")));
    }
    let projects: Vec<String> =
        view.chosen_projects().iter().map(|p| crate::git::repo_name(p)).collect();
    match projects.len() {
        0 => {}
        1 => parts.push(format!("proyecto {}", projects[0])),
        _ => parts.push(format!("proyectos {}", projects.join(","))),
    }
    for (on, what) in [
        (view.unread, "sin leer"),
        (view.only_waiting, "las que esperan"),
        (view.hide_default_branch, "sin la rama principal"),
        (view.hide_detached, "sin worktrees sueltos"),
    ] {
        if on {
            parts.push(what.to_string());
        }
    }
    if parts.is_empty() { "todas".to_string() } else { parts.join(" · ") }
}

/// `hangar shot ... --view diff|branch|chat|files --session <id|query>`: puts that view of the
/// session on screen, after its turn, before the picture is taken. Takes both options out of
/// `args`; without them nothing is asked.
pub fn shot_view(args: &mut Vec<String>) -> Result<(), String> {
    let view = take_value(args, "--view")?;
    let session = take_value(args, "--session")?;
    let shot_usage = || usage("shot [png] [--view diff|branch|chat|files --session <id|búsqueda>]");
    let (view, query) = match (view, session) {
        (None, None) => return Ok(()),
        (Some(view), Some(query)) => (view, query),
        _ => return Err(shot_usage()),
    };
    let what = match view.as_str() {
        "diff" => Target::Changes,
        "branch" => Target::Branch,
        "chat" => Target::Chat,
        "files" => Target::Files,
        _ => return Err(shot_usage()),
    };
    let ctx = Context::from_env();
    let session = named(&ctx, &query)?.id;
    let reply = submit(&ctx, Action::Open { session, what }, DEFAULT_WAIT_SECS)?;
    if !reply.ok {
        return Err(reply.message);
    }
    // The view has to be drawn before the window photographs itself.
    std::thread::sleep(Duration::from_millis(800));
    Ok(())
}

const QUIET_USAGE: &str = "quiet on [--until hh:mm|30m] | off";

/// `hangar quiet on [--until hh:mm|30m] | off`: "No molestar". Kept out of the usage agents
/// read, since it mutes the user's alerts.
pub fn quiet(args: &[String]) -> u8 {
    let run = || -> Result<u8, String> {
        let mut args = args.to_vec();
        let until = take_value(&mut args, "--until")?;
        let (on, until_ms) = match (args.as_slice(), until) {
            ([word], None) if word == "off" => (false, None),
            ([word], until) if word == "on" => {
                let until = until
                    .map(|text| crate::clock::parse_until(&text, crate::ids::now_ms()))
                    .map(|at| at.ok_or_else(|| usage(QUIET_USAGE)))
                    .transpose()?;
                (true, until)
            }
            _ => return Err(usage(QUIET_USAGE)),
        };
        let ctx = Context::from_env();
        load_snapshot()?;
        Ok(finish(submit(&ctx, Action::Quiet { on, until_ms }, QUICK_WAIT_SECS)))
    };
    run().unwrap_or_else(fail)
}

/// `hangar rename-session <id|query> <name...>`
pub fn rename_session(args: &[String]) -> u8 {
    let run = || -> Result<u8, String> {
        let [query, name @ ..] = args else {
            return Err(usage("rename-session <id|búsqueda> <nombre...>"));
        };
        let name = name.join(" ").trim().to_string();
        if name.is_empty() {
            return Err(usage("rename-session <id|búsqueda> <nombre...>"));
        }
        let ctx = Context::from_env();
        let session = named(&ctx, query)?.id;
        Ok(finish(submit(&ctx, Action::Rename { session, name }, QUICK_WAIT_SECS)))
    };
    run().unwrap_or_else(fail)
}

/// `hangar close-session <id|query> [--wait secs]`
pub fn close_session(args: &[String]) -> u8 {
    let run = || -> Result<u8, String> {
        let mut args = args.to_vec();
        let wait = take_wait(&mut args, DEFAULT_WAIT_SECS)?;
        if args.is_empty() {
            return Err(usage("close-session <id|búsqueda> [--wait segundos]"));
        }
        let ctx = Context::from_env();
        let session = named(&ctx, &args.join(" "))?.id;
        if ctx.pane.as_deref() == Some(session.as_str()) {
            return Err("esa es tu propia sesión: usá hangar close".into());
        }
        Ok(finish(submit(&ctx, Action::Close { session }, wait)))
    };
    run().unwrap_or_else(fail)
}

/// A file of a session's folder, or an error for one that is missing or outside it.
fn file_in(folder: &Path, asked: &str) -> Result<PathBuf, String> {
    let missing = || format!("no encontré «{asked}» en esa sesión");
    let root = crate::platform::canonicalize(folder).map_err(|_| missing())?;
    let path = crate::platform::canonicalize(root.join(asked)).map_err(|_| missing())?;
    match path.is_file() && path.starts_with(&root) {
        true => Ok(path),
        false => Err(missing()),
    }
}

/// Splits `src/app.rs:12` into the path and the line.
fn split_line(asked: &str) -> (&str, Option<i32>) {
    match asked.rsplit_once(':').map(|(path, line)| (path, line.parse())) {
        Some((path, Ok(line))) => (path, Some(line)),
        _ => (asked, None),
    }
}

/// `hangar open <id|query> <file[:line]> [--wait secs]`
pub fn open(args: &[String]) -> u8 {
    let run = || -> Result<u8, String> {
        let mut args = args.to_vec();
        let wait = take_wait(&mut args, DEFAULT_WAIT_SECS)?;
        let [query, file] = args.as_slice() else {
            return Err(usage("open <id|búsqueda> <archivo[:línea]> [--wait segundos]"));
        };
        let ctx = Context::from_env();
        let session = named(&ctx, query)?;
        let (file, line) = split_line(file);
        let what = Target::File { path: file_in(&session.folder, file)?, line };
        Ok(finish(submit(&ctx, Action::Open { session: session.id, what }, wait)))
    };
    run().unwrap_or_else(fail)
}

/// `hangar present <file|folder|url|deck.json>... [--title t] [--add] [--at n] [--wait secs]`
pub fn present(args: &[String]) -> u8 {
    let run = || -> Result<u8, String> {
        let mut args = args.to_vec();
        let wait = take_wait(&mut args, DEFAULT_WAIT_SECS)?;
        let title = take_value(&mut args, "--title")?;
        let add = take_flag(&mut args, "--add");
        let at = match take_value(&mut args, "--at")? {
            None => None,
            Some(n) => match n.parse::<usize>() {
                Ok(n) if n > 0 => Some(n - 1),
                _ => {
                    return Err(format!(
                        "--at espera el número de una diapositiva, desde 1, no «{n}»"
                    ));
                }
            },
        };
        if args.is_empty() && at.is_none() {
            return Err(usage(
                "present <archivo|carpeta|url|deck.json>... [--title t] [--add] [--at n]",
            ));
        }
        let deck = match args.is_empty() {
            // `--at` alone moves the presentation on screen.
            true => crate::present::Deck::default(),
            false => {
                let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
                crate::present::build(&args, &cwd, title)?
            }
        };
        let add = add || args.is_empty();
        let ctx = Context::from_env();
        Ok(finish(submit(&ctx, Action::Present { deck, add, at }, wait)))
    };
    run().unwrap_or_else(fail)
}

/// `hangar diff <id|query> [file] [--branch] [--wait secs]`
pub fn diff(args: &[String]) -> u8 {
    let run = || -> Result<u8, String> {
        let mut args = args.to_vec();
        let wait = take_wait(&mut args, DEFAULT_WAIT_SECS)?;
        let branch = take_flag(&mut args, "--branch");
        let (query, file) = match (args.as_slice(), branch) {
            ([query], _) => (query, None),
            ([query, file], false) => (query, Some(file)),
            _ => return Err(usage("diff <id|búsqueda> [archivo] [--branch] [--wait segundos]")),
        };
        let ctx = Context::from_env();
        let session = named(&ctx, query)?;
        let what = match file {
            Some(file) => Target::Diff { path: file_in(&session.folder, file)? },
            None if branch => Target::Branch,
            None => Target::Changes,
        };
        Ok(finish(submit(&ctx, Action::Open { session: session.id, what }, wait)))
    };
    run().unwrap_or_else(fail)
}

const FILTER_USAGE: &str = "filter [--state working,needs-you,done,paused] [--unread] [--waiting] \
[--project <proyecto>] [--sort attention|state|project|title|started] \
[--group none|state|pr|project] [--pr open|draft|merged|closed|none] [--hide-default] \
[--hide-detached] [--wait segundos]";

/// The pull request states `hangar filter --pr` takes; `none` keeps sessions with no PR.
const PR_FILTERS: [&str; 5] = ["open", "draft", "merged", "closed", "none"];

/// The filters the options of `hangar filter` name, and the project still to be looked up.
fn filter_record(args: &mut Vec<String>) -> Result<(ViewRecord, Option<String>), String> {
    let mut record = ViewRecord::default();
    if let Some(list) = take_value(args, "--state")? {
        for text in list.split(',') {
            let state = State::from_slug(text).ok_or_else(|| usage(FILTER_USAGE))?;
            record.states.push(state.slug().to_string());
        }
    }
    if let Some(sort) = take_value(args, "--sort")? {
        record.sort = Sort::from_slug(&sort).ok_or_else(|| usage(FILTER_USAGE))?.slug().into();
    }
    if let Some(group) = take_value(args, "--group")? {
        record.group =
            Grouping::from_slug(&group).ok_or_else(|| usage(FILTER_USAGE))?.slug().into();
    }
    if let Some(pr) = take_value(args, "--pr")? {
        if !PR_FILTERS.contains(&pr.as_str()) {
            return Err(usage(FILTER_USAGE));
        }
        record.pr = pr;
    }
    record.unread = take_flag(args, "--unread");
    record.only_waiting = take_flag(args, "--waiting");
    record.hide_default_branch = take_flag(args, "--hide-default");
    record.hide_detached = take_flag(args, "--hide-detached");
    let project = take_value(args, "--project")?;
    match args.is_empty() {
        true => Ok((record, project)),
        false => Err(usage(FILTER_USAGE)),
    }
}

/// `hangar filter [options]`
pub fn filter(args: &[String]) -> u8 {
    let run = || -> Result<u8, String> {
        let mut args = args.to_vec();
        let wait = take_wait(&mut args, DEFAULT_WAIT_SECS)?;
        let (mut record, project) = filter_record(&mut args)?;
        let ctx = Context::from_env();
        load_snapshot()?;
        record.project = project.map(|name| named_project(&ctx, &name)).transpose()?;
        Ok(finish(submit(&ctx, Action::Filter { record }, wait)))
    };
    run().unwrap_or_else(fail)
}

/// `hangar view <name> [--save|--delete] [--wait secs]`
pub fn view(args: &[String]) -> u8 {
    let run = || -> Result<u8, String> {
        let mut args = args.to_vec();
        let wait = take_wait(&mut args, DEFAULT_WAIT_SECS)?;
        let save = take_flag(&mut args, "--save");
        let delete = take_flag(&mut args, "--delete");
        let name = args.join(" ").trim().to_string();
        if name.is_empty() || (save && delete) {
            return Err(usage("view <nombre> [--save|--delete] [--wait segundos]"));
        }
        let ctx = Context::from_env();
        load_snapshot()?;
        let config = crate::config::Config::load_or_seed();
        let found = config.views.iter().find(|v| v.name == name && usable_view(&ctx, v));
        if save {
            if found.is_some() {
                return Err(format!("ya hay una vista «{name}»"));
            }
            let mut record = ViewRecord { name, ..config.filters };
            // What the window shows may hold projects of the other account: the view keeps
            // the caller's.
            let mut own = record.chosen_projects();
            own.retain(|p| ctx.may_use_folder(p));
            record.choose_projects(&own);
            return Ok(finish(submit(&ctx, Action::SaveView { record }, QUICK_WAIT_SECS)));
        }
        let record = found.cloned().ok_or_else(|| format!("no encontré la vista «{name}»"))?;
        if delete {
            let action = Action::DeleteView {
                name,
                project: record.project,
                more_projects: record.more_projects,
            };
            return Ok(finish(submit(&ctx, action, QUICK_WAIT_SECS)));
        }
        Ok(finish(submit(&ctx, Action::Filter { record }, wait)))
    };
    run().unwrap_or_else(fail)
}

/// `hangar lid on|off`
pub fn lid(args: &[String]) -> u8 {
    let run = || -> Result<u8, String> {
        let on = match args {
            [word] if word == "on" => true,
            [word] if word == "off" => false,
            _ => return Err(usage("lid on|off")),
        };
        let ctx = Context::from_env();
        load_snapshot()?;
        Ok(finish(submit(&ctx, Action::Lid { on }, QUICK_WAIT_SECS)))
    };
    run().unwrap_or_else(fail)
}

const ICON_USAGE: &str = "icon <proyecto> [emoji|letras | --image <archivo>]";

/// What `hangar icon` was asked: the project, the emoji or letters, and the picture.
fn icon_args(args: &[String]) -> Result<(String, String, Option<String>), String> {
    let mut args = args.to_vec();
    let image = take_value(&mut args, "--image")?;
    match (args.as_slice(), &image) {
        ([project], _) => Ok((project.clone(), String::new(), image)),
        ([project, icon], None) => Ok((project.clone(), icon.trim().to_string(), None)),
        _ => Err(usage(ICON_USAGE)),
    }
}

/// `hangar icon <project> [emoji|letters | --image <file>]`
pub fn icon(args: &[String]) -> u8 {
    let run = || -> Result<u8, String> {
        let (project, icon, image) = icon_args(args)?;
        let image = image
            .map(|file| {
                crate::platform::canonicalize(&file)
                    .ok()
                    .filter(|path| path.is_file())
                    .ok_or_else(|| format!("no encontré el archivo «{file}»"))
            })
            .transpose()?;
        let ctx = Context::from_env();
        load_snapshot()?;
        let repo = named_project(&ctx, &project)?;
        Ok(finish(submit(&ctx, Action::Icon { repo, icon, image }, QUICK_WAIT_SECS)))
    };
    run().unwrap_or_else(fail)
}

/// `hangar remove-project <project>`
pub fn remove_project(args: &[String]) -> u8 {
    let run = || -> Result<u8, String> {
        let [project] = args else { return Err(usage("remove-project <proyecto>")) };
        let ctx = Context::from_env();
        load_snapshot()?;
        let repo = named_project(&ctx, project)?;
        Ok(finish(submit(&ctx, Action::RemoveProject { repo }, QUICK_WAIT_SECS)))
    };
    run().unwrap_or_else(fail)
}

/// Which repository `--project` names, among the ones the caller may see.
fn find_repo(ctx: &Context, repos: &[PathBuf], name: &str) -> Result<PathBuf, String> {
    find_repo_as(ctx, repos, name, None)
}

/// [`find_repo`] for a session opening on `chosen`, the caller's own account from `--account`.
fn find_repo_as(
    ctx: &Context,
    repos: &[PathBuf],
    name: &str,
    chosen: Option<&Account>,
) -> Result<PathBuf, String> {
    let wanted = name.to_lowercase();
    let mine: Vec<&PathBuf> = repos.iter().filter(|r| ctx.may_use_folder_as(r, chosen)).collect();
    let by_path = mine.iter().find(|r| r.as_path() == Path::new(name));
    let by_name = mine.iter().find(|r| {
        r.file_name().map(|n| n.to_string_lossy().to_lowercase()) == Some(wanted.clone())
    });
    match by_path.or(by_name) {
        Some(repo) => Ok((*repo).clone()),
        None => {
            let names: Vec<String> = mine
                .iter()
                .filter_map(|r| r.file_name().map(|n| n.to_string_lossy().into_owned()))
                .collect();
            Err(format!("no encontré el proyecto «{name}». Proyectos: {}", names.join(", ")))
        }
    }
}

/// `hangar new (--project <p> --branch <b> | --dir <folder> | --chat <name>)
/// [--account <profile>] [--prompt <text>] [--name <name>] [--background] [--wait secs]`
pub fn new(args: &[String]) -> u8 {
    match new_inner(args) {
        Ok(code) => code,
        Err(e) => fail(e),
    }
}

fn new_inner(args: &[String]) -> Result<u8, String> {
    let mut args = args.to_vec();
    let project = take_value(&mut args, "--project")?;
    let branch = take_value(&mut args, "--branch")?;
    let dir = take_value(&mut args, "--dir")?;
    let chat = take_value(&mut args, "--chat")?;
    let account = take_value(&mut args, "--account")?;
    let prompt = take_value(&mut args, "--prompt")?;
    let name = take_value(&mut args, "--name")?;
    let background = take_flag(&mut args, "--background");
    let run = run_choice(take_flag(&mut args, "--terminal"), take_value(&mut args, "--agent")?)?;
    let wait = take_wait(&mut args, DEFAULT_WAIT_SECS)?;
    if let Some(extra) = args.first() {
        return Err(format!("no entiendo «{extra}»\n{}", NEW_USAGE));
    }
    let ctx = Context::from_env();
    // Fails early, and before anything is created, when the window is closed.
    load_snapshot()?;
    let chosen = ctx.chosen_account(account.as_deref())?;
    let home = ctx.resolver.home.clone();
    let id = crate::ids::new_id();
    // Where it opens, the account it runs as, and whether Hangar has to remember that account
    // because the folder rules alone would say otherwise.
    let (folder, worktree, account, record, name, in_chat) = match (project, dir, chat) {
        (Some(project), None, None) => {
            let Some(branch) = branch else { return Err("--project necesita --branch".into()) };
            let repos = crate::config::Config::load_or_seed().repos;
            let repo = find_repo_as(&ctx, &repos, &project, chosen.as_ref())?;
            // Recorded because the new worktree's folder may fall under other rules than the
            // repository's.
            let account = chosen.clone().unwrap_or_else(|| ctx.resolver.for_folder(&repo));
            (None, Some((repo, branch)), account, true, name, false)
        }
        (None, Some(dir), None) => {
            let folder = crate::platform::canonicalize(&dir)
                .map_err(|_| format!("no encontré la carpeta «{dir}»"))?;
            if !folder.is_dir() || !ctx.may_use_folder_as(&folder, chosen.as_ref()) {
                return Err(format!("no encontré la carpeta «{dir}»"));
            }
            // A chosen account is recorded, so the session wakes on it whatever the folder
            // rules say.
            let record = chosen.is_some();
            let account = chosen.clone().unwrap_or_else(|| ctx.resolver.for_folder(&folder));
            (Some(folder), None, account, record, name, false)
        }
        (None, None, Some(chat)) => {
            // A free chat belongs to whoever opens it, the user's to the personal account, and
            // lives in that account's own chats folder.
            let account = chosen.clone().or_else(|| ctx.caller.clone());
            let account = account.unwrap_or_else(|| Account::from_config_dir(None, &home));
            let base = crate::config::Config::load_or_seed().chats_dir;
            let chats_dir = ctx.resolver.chats_dir(&base, &account);
            let folder = super::chat_folder(&chats_dir, &chat)
                .ok_or_else(|| format!("«{chat}» no sirve como nombre de chat"))?;
            std::fs::create_dir_all(&folder)
                .map_err(|e| format!("no pude crear {}: {e}", folder.display()))?;
            (Some(folder), None, account, true, name.or(Some(chat)), true)
        }
        _ => return Err(NEW_USAGE.into()),
    };
    let profile = ctx.resolver.rules.profile_of(&account, &home).unwrap_or_default();
    if run.is_some() && (folder.is_none() || in_chat) {
        return Err("--terminal y --agent abren en una carpeta: usá --dir".into());
    }
    if run.as_deref() == Some(crate::pane::SHELL) && prompt.is_some() {
        return Err("una terminal vacía no recibe --prompt".into());
    }
    if record {
        let what = if in_chat { "el chat" } else { "la sesión" };
        accounts::record(&id, &account).map_err(|e| format!("no pude abrir {what}: {e}"))?;
    }
    let (repo, branch) = match worktree {
        Some((repo, branch)) => (Some(repo), Some(branch)),
        None => (None, None),
    };
    let action =
        Action::New { id, folder, repo, branch, name, prompt, background, account: profile, run };
    Ok(finish(submit(&ctx, action, wait)))
}

const NEW_USAGE: &str =
    "usage: hangar new (--project <proyecto> --branch <rama> | --dir <carpeta> | \
--chat <nombre>) [--prompt <texto>] [--name <nombre>] [--background] [--wait segundos]
       hangar new --dir <carpeta> (--terminal | --agent claude|codex|gemini|opencode)";

/// What `--terminal` and `--agent` ask a new session to run, checked against what Hangar knows.
fn run_choice(terminal: bool, agent: Option<String>) -> Result<Option<String>, String> {
    match (terminal, agent) {
        (true, Some(_)) => Err("--terminal o --agent, no los dos".into()),
        (true, None) => Ok(Some(crate::pane::SHELL.into())),
        (false, Some(agent)) if agent != crate::pane::SHELL => {
            crate::config::Config::load_or_seed().registry().check_run(&agent).map(|_| Some(agent))
        }
        (false, Some(agent)) => Err(format!("«{agent}» no es un agente: usá --terminal")),
        (false, None) => Ok(None),
    }
}

/// Whether the caller may see a session, for commands that read the saved config rather than
/// the snapshot, such as `hangar chat`.
pub fn sees() -> impl Fn(&str, &Path) -> bool {
    let ctx = Context::from_env();
    move |pane, folder| match &ctx.caller {
        None => true,
        Some(caller) => &ctx.resolver.account_of(pane, folder) == caller,
    }
}

/// The first line of a thought or of a tool's answer, for a terminal that has one line.
fn one_line(text: &str) -> String {
    let first = text.lines().next().unwrap_or_default().trim();
    let short: String = first.chars().take(100).collect();
    if first.chars().count() > 100 || text.lines().count() > 1 {
        format!("{short}…")
    } else {
        short
    }
}

/// Prints a session's conversation, the way a phone client will read it.
///
/// This is the join a client needs, in one command: a pane holds the id of the Claude Code
/// session running in it, and that session's transcript holds what the two of them said.
pub fn show_chat(id: Option<&String>, count: Option<&String>) -> u8 {
    let config = crate::config::Config::load_or_seed();
    // An agent only reads the sessions of its own account (see docs/agent-control.md).
    let sees = sees();
    let panes: Vec<&crate::config::PaneRecord> =
        config.panes.iter().filter(|p| sees(&p.id, &p.cwd)).collect();
    let Some(id) = id else {
        println!("Sesiones con conversación guardada:");
        for pane in &panes {
            let name = pane.name.clone().unwrap_or_else(|| "sin nombre".into());
            let found = pane
                .claude_session
                .as_deref()
                .and_then(|session| crate::chat::transcript(session, &pane.cwd))
                .is_some();
            println!(
                "  {:<18} {:<34} {}",
                pane.id,
                name,
                match found {
                    true => "✓",
                    false if super::awaits_first_prompt(&pane.id, crate::ids::now_ms()) => {
                        super::WAITING_FOR_CLAUDE
                    }
                    false => "sin transcripción",
                }
            );
        }
        return 0;
    };
    let Some(pane) = panes.iter().find(|p| &p.id == id) else {
        eprintln!("no hay una sesión con id {id}; corré `hangar chat` para verlas");
        return 1;
    };
    let Some(session) = pane.claude_session.as_deref() else {
        eprintln!("esa sesión todavía no reportó su id de Claude Code");
        return 1;
    };
    let Some(path) = crate::chat::transcript(session, &pane.cwd) else {
        // A new session has its id before Claude Code writes the file at the first prompt.
        if super::awaits_first_prompt(&pane.id, crate::ids::now_ms()) {
            println!("{}", super::WAITING_FOR_CLAUDE);
            return 0;
        }
        eprintln!("no encontré la transcripción de {session}");
        return 1;
    };
    let keep = count.and_then(|n| n.parse().ok()).unwrap_or(10);
    let turns = match crate::chat::read(&path, keep) {
        Ok(turns) => turns,
        Err(e) => {
            eprintln!("no pude leer {}: {e}", path.display());
            return 1;
        }
    };
    for turn in turns {
        let who = match turn.speaker {
            crate::chat::Speaker::User => "vos",
            crate::chat::Speaker::Agent => "el agente",
        };
        println!("\n— {who} · {}", turn.at);
        if !turn.text.is_empty() {
            println!("{}", turn.text);
        }
        for step in turn.steps {
            match step {
                crate::chat::Step::Thinking(thought) => println!("  ~ {}", one_line(&thought)),
                crate::chat::Step::Tool(tool) => {
                    let mark = if tool.failed { " ✗" } else { "" };
                    println!("  · {}{mark}", tool.summary);
                    if !tool.result.is_empty() {
                        println!("      {}", one_line(&tool.result));
                    }
                }
            }
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Claude Code's Bash tool kills a command after 120 seconds; a command killed while waiting
    /// cannot withdraw its request, so the default wait ends well before that.
    #[test]
    fn the_default_wait_ends_before_the_bash_tool_gives_up() {
        let longest = Duration::from_secs(DEFAULT_WAIT_SECS) + REPLY_GRACE;
        assert!(longest < Duration::from_secs(110), "{longest:?}");
    }

    #[test]
    fn a_file_outside_the_session_is_not_found() {
        let root = std::env::temp_dir().join(format!("hangar-file-in-{}", std::process::id()));
        std::fs::create_dir_all(root.join("s")).unwrap();
        std::fs::write(root.join("s/a.rs"), "").unwrap();
        std::fs::write(root.join("b.rs"), "").unwrap();
        assert!(file_in(&root.join("s"), "a.rs").is_ok());
        assert!(file_in(&root.join("s"), "../b.rs").is_err());
        assert!(file_in(&root.join("s"), "gone.rs").is_err());
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(split_line("a.rs:12"), ("a.rs", Some(12)));
        assert_eq!(split_line("a.rs"), ("a.rs", None));
    }

    #[test]
    fn filter_options_become_a_view_and_unknown_ones_are_refused() {
        let parse = |text: &str| {
            let mut args: Vec<String> = text.split_whitespace().map(str::to_string).collect();
            filter_record(&mut args)
        };
        assert_eq!(parse(""), Ok((ViewRecord::default(), None)));
        let (record, project) =
            parse("--state working,done --waiting --sort title --project hangar").unwrap();
        assert_eq!(record.states, ["working", "done"]);
        assert!(record.only_waiting && !record.unread);
        assert_eq!((record.sort.as_str(), project.as_deref()), ("title", Some("hangar")));
        assert!(parse("--state dormida").is_err());
        assert!(parse("--wat").is_err());
        assert_eq!(parse("--pr merged").unwrap().0.pr, "merged");
        assert_eq!(parse("--pr none").unwrap().0.pr, "none", "sessions with no pull request");
        assert!(parse("--pr abierto").is_err());
    }

    #[test]
    fn icon_takes_an_emoji_or_an_image_but_not_both() {
        let parse = |text: &str| {
            let args: Vec<String> = text.split_whitespace().map(str::to_string).collect();
            icon_args(&args)
        };
        assert_eq!(parse("hangar"), Ok(("hangar".into(), String::new(), None)));
        assert_eq!(parse("hangar 🚀"), Ok(("hangar".into(), "🚀".into(), None)));
        assert_eq!(
            parse("hangar --image logo.svg"),
            Ok(("hangar".into(), String::new(), Some("logo.svg".into())))
        );
        assert!(parse("hangar 🚀 --image logo.svg").unwrap_err().starts_with("usage"));
        assert!(parse("hangar --image").is_err());
        assert!(parse("").is_err());
    }

    #[test]
    fn a_new_session_runs_a_known_agent_or_an_empty_terminal() {
        assert_eq!(run_choice(false, None), Ok(None));
        assert_eq!(run_choice(true, None), Ok(Some("shell".into())));
        assert_eq!(run_choice(false, Some("codex".into())), Ok(Some("codex".into())));
        assert!(run_choice(false, Some("vim".into())).is_err());
        assert!(run_choice(false, Some("shell".into())).is_err());
        assert!(run_choice(true, Some("codex".into())).is_err());
    }

    #[test]
    fn mark_takes_read_marks_and_states_and_refuses_the_rest() {
        let args = |text: &str| -> Vec<String> { text.split(' ').map(str::to_string).collect() };
        assert!(matches!(
            mark_args(&args("kev 130 unread")),
            Ok((q, Action::Mark { unread: true, .. })) if q == "kev 130"
        ));
        assert!(matches!(
            mark_args(&args("a1 needs-you")),
            Ok((_, Action::SetState { state, .. })) if state == "needs-you"
        ));
        assert!(mark_args(&args("a1 paused")).is_err(), "pausing is hangar pause");
        assert!(mark_args(&args("done")).is_err());
    }

    #[test]
    fn events_look_back_an_hour_or_from_now_when_following() {
        let now = 10 * 60 * 60 * 1000;
        let args =
            |text: &str| -> Vec<String> { text.split_whitespace().map(str::to_string).collect() };
        assert_eq!(events_args(&args(""), now), Ok((now - EVENTS_SINCE_MS, 0)));
        assert_eq!(events_args(&args("--since 10m"), now), Ok((now - 600_000, 0)));
        assert_eq!(events_args(&args("--follow --wait 5"), now), Ok((now, 5_000)));
        assert_eq!(
            events_args(&args("--follow --since 2h"), now),
            Ok((now - 7_200_000, DEFAULT_WAIT_SECS * 1000))
        );
        assert!(events_args(&args("--since ayer"), now).is_err());
        assert!(events_args(&args("extra"), now).is_err());
    }

    #[test]
    fn a_place_is_counted_from_one_and_its_column_becomes_bytes() {
        assert_eq!(split_place("src/a.rs:12:5"), Some(("src/a.rs", 12, 5)));
        assert_eq!(split_place("C:/w/a.rs:3:1"), Some(("C:/w/a.rs", 3, 1)));
        assert_eq!(split_place("a.rs:12"), None);
        assert_eq!(split_place("a.rs:0:1"), None);
        assert_eq!(byte_column("let ñandú = 1;", 5), 4);
        assert_eq!(byte_column("let ñandú = 1;", 11), 12, "ñ and ú are two bytes each");
    }

    #[test]
    fn a_view_reads_as_what_it_filters() {
        let view = ViewRecord {
            name: "mías".into(),
            states: vec!["needs-you".into()],
            only_waiting: true,
            ..Default::default()
        };
        assert_eq!(view_summary(&view), "estados needs-you · las que esperan");
        let mut one = ViewRecord::default();
        one.choose_projects(&["/w/hangar".into()]);
        assert_eq!(view_summary(&one), "proyecto hangar");
        one.choose_projects(&["/w/hangar".into(), "/w/runway".into()]);
        assert_eq!(view_summary(&one), "proyectos hangar,runway");
        assert_eq!(view_summary(&ViewRecord::default()), "todas");
    }

    #[test]
    fn link_takes_known_links_in_their_canonical_form() {
        let args = ["https://github.com/o/r/pull/7/files".to_string(), "fs-519".to_string()];
        assert_eq!(link_args(&args).unwrap(), ["https://github.com/o/r/pull/7", "FS-519"]);
    }

    #[test]
    fn link_refuses_what_a_session_cannot_hold() {
        assert!(link_args(&[]).unwrap_err().starts_with("usage"));
        let refused = link_args(&["https://example.com".to_string()]).unwrap_err();
        assert!(refused.contains("https://example.com"), "{refused}");
    }
}
