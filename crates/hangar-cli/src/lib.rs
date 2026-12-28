//! The `hangar` command line: every command an agent or the user runs from a session's shell.
//!
//! GTK-free, so the same commands ship in two programs: the GTK window's `hangar`, which opens
//! the window when run with no command, and `hangar-cli`, installed beside `hangard` as `hangar`
//! so a daemon's sessions always run the CLI built with it.

pub mod hooks;
mod runs;
pub mod settings;

use hangar_core::{accounts, config, control, phone, pr, status};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const USAGE: &str = "usage:
  hangar                 open the app
  hangar rename <name>   rename the pane this shell runs in (needs HANGAR_PANE_ID)
  hangar status <state>  report this pane's state: working, needs-you or done
                         (needs HANGAR_PANE_ID; see docs/hooks.md)
  hangar session-id <id> record Claude Code's session id for this pane, so reopening
                         Hangar resumes this conversation (needs HANGAR_PANE_ID)
  hangar close [--worktree [--force]]
                         close the pane this shell runs in at once, and with --worktree delete
                         its worktree too, and its branch when it is merged or pushed. Refuses
                         --worktree while it has uncommitted or untracked files or unpushed
                         commits, unless --force. The Claude transcript is kept
                         (needs HANGAR_PANE_ID and the window running)
  hangar chat [id] [n]   print the last n turns of a session's conversation, read from
                         Claude Code's own transcript. With no id, lists the sessions
  hangar shot [png] [--view diff|branch|chat|files --session <id|query>]
                         ask the running Hangar to photograph its own window and write it
                         there, then print the path. With no path it writes one under the
                         state folder. With --view it first puts that view of the session on
                         screen. An agent uses it to show its work in the conversation
  hangar present <file|folder|url|deck.json>... [--title t] [--add] [--at n] [--wait secs]
                         show a presentation over the whole window: one slide per picture,
                         video, PDF, HTML page, Markdown or text file, folder of them or web
                         address (claude.ai pages show inside; others get a button to the
                         browser). A deck .json gives each slide a title, a note and one of
                         image, images, video, pdf, html, url, markdown, file, hangar (a
                         component), code (with lines 40-80) or diff (git diff arguments). --add appends to the presentation on screen, --at moves
                         it to slide n (from 1). It waits its turn on the screen like show
  hangar sessions [query] [--detail]
                         list the sessions, or the ones a search matches: id, name, project,
                         state and folder; --detail adds each one's Estado line, what it
                         needs, its pull request, context and local servers
  hangar status-of <id|query>
                         the same detail for one session
  hangar path <id|query> print the folder a session works in
  hangar pr <id|query>   print a session's pull request, its checks and its failing ones
  hangar events [--since 30m|hh:mm] [--follow] [--wait secs]
                         print what sessions asked, finished and changed, the last hour by
                         default; --follow waits for the next ones instead
  hangar media <id|query>
                         list the images and documents a session's conversation shared
  hangar runs [--json]   list the tests, builds and installs agents run through the
                         machine's queue: running, waiting, the last finished, how long
                         each took and the memory it takes, and the machine's memory
  hangar tasks <id|query>
                         list a session's subagents and background commands
  hangar review <id|query> [--base session|uncommitted|branch]
                         list what a session changed, file by file, and which are viewed
  hangar def <id|query> <file:line:column>
                         print where the name at that place is defined, from the language
                         server
  hangar show <id|query> [--wait secs]
                         put a session on screen, waiting its turn behind other agents
  hangar next [--wait secs]
                         put on screen the session that most needs you now
  hangar read <id|query> [n] [--screen]
                         print a session's last n turns, or with --screen its terminal
  hangar send <id|query> <text...> [--no-enter]
                         type into a session and submit it; --no-enter only types
  hangar send <id|query> --file <file> [text...]
                         send a file or an image to a session, with a message
  hangar new (--project <p> --branch <b> | --dir <folder> | --chat <name>)
             [--prompt <text>] [--name <name>] [--background] [--wait secs]
                         open a new session in a new worktree, a folder or a free chat,
                         type --prompt once Claude is ready, and print its id
  hangar config path|list|get|set|unset|edit|agents
                         read and change Hangar's settings by name (appearance.theme,
                         agents.default...), as the settings screen does; `hangar config
                         help` says how, and docs/config.md lists every key
  hangar voice on|off [<id|query>]
                         read each agent's finished turn aloud, for every session or, with
                         one named, turn it off or back on for that session alone
  hangar projects        list the projects Hangar knows: name and folder
  hangar add-project <folder>
                         add a git repository to those projects, for `hangar new --project`
  hangar remove-project <project>
                         take a project off that list; nothing on disk is touched
  hangar icon <project> [emoji|letters | --image <file>]
                         change a project's icon, or with --image make a PNG, JPEG, WebP or
                         SVG of up to 1 MB its logo; with neither, go back to its own
  hangar pause|resume <id|query>
                         pause a session, or take it out of pause
  hangar mark <id|query> read|unread|working|needs-you|done
                         mark a session and its notices read, the session unread, or give it
                         a state until its agent reports another
  hangar snooze <id|query> <30m|2h|hh:mm|off>
                         put a session off until then, or bring it back
  hangar wake <id|query> start a sleeping session; its conversation resumes
  hangar remove-worktree <id|query> [--force]
                         close the sessions of another session's worktree and delete it,
                         with the checks of `hangar close --worktree`
  hangar outside <id|query> code|files|terminal
                         open a session's folder in VS Code, the file manager or a terminal
  hangar rename-session <id|query> <name...>
                         rename another session
  hangar close-session <id|query> [--wait secs]
                         close another session, finished or asleep; its worktree and its
                         conversation are kept
  hangar update <id|query>
                         fast-forward a session's worktree onto the default branch
  hangar open <id|query> <file[:line]> [--wait secs]
                         put a session on screen with one of its files open
  hangar diff <id|query> [file] [--branch] [--wait secs]
                         put a session on screen with its uncommitted changes, one file's, or
                         with --branch everything its branch changed
  hangar filter [--state a,b] [--unread] [--waiting] [--project <p>] [--sort <s>]
                [--group <g>] [--hide-default] [--hide-detached] [--wait secs]
                         filter the session list; with no option, clear the filters
  hangar views           list the saved views and what each one filters
  hangar view <name> [--save|--delete] [--wait secs]
                         apply a saved view, with --save keep the filters in use as one, or
                         with --delete forget it
  hangar lid on|off      keep the machine awake with the lid closed, or stop
  hangar link [--session <id|query>] <url|key>...
                         attach pull requests, Jira or Linear tickets or Claude artifacts to
                         the session this shell runs in, or with --session to another, so
                         Ctrl+K finds it by them. Links in its Claude transcript are collected
                         on their own
  hangar --screenshot <png> [seconds] [main|files|panel|editor|open|palette|worktree|chat|hover|
                                      session|rename|diff|commits|branch|search|newfile|
                                      doc|closeall]
                         open the window, save a picture of it and quit. A development aid:
                         it is the only way to look at the interface from a script";

/// Commands only the user runs, left out of the usage an agent sees.
pub const USER_USAGE: &str =
    "  hangar accounts        list the GitHub accounts used for pull request badges
  hangar new ... --account <profile>
                         run the new session on that profile of ~/.claude-accounts.json
                         whatever the folder's rules say; it wakes on it later too
  hangar phone           print the link and the token the phone client needs, and the
                         Tailscale command that publishes it (see docs/phone.md)
  hangar phone on|off    start or stop the phone server now, without restarting hangard
  hangar phone pair      show a QR and a code that connect a phone, and wait until one
                         uses it or it expires in 10 minutes
  hangar phone devices   list the connected phones
  hangar phone revoke <id>
                         disconnect a phone: its token stops working at once
  hangar phone serve     publish the phone server in your Tailscale network
                         (tailscale serve --bg 4477), or say what is missing first
  hangar quiet on [--until hh:mm|30m] | off
                         turn \"No molestar\" on, until then or until turned off, or off
  hangar hooks install|remove [--settings <settings.json>]
                         add the Claude Code hooks that report each session's state to
                         Claude Code's settings, or take them out; the old file is kept beside
                         it. Without --settings, the one of CLAUDE_CONFIG_DIR or ~/.claude";

/// Whether an agent runs this command, found from the process tree like every agent command.
fn run_by_agent() -> bool {
    accounts::current_agent(&config::home()).is_some()
}

pub fn usage() -> String {
    match run_by_agent() {
        true => USAGE.to_string(),
        false => format!("{USAGE}\n{USER_USAGE}"),
    }
}

/// Runs the command `args` names and returns its exit code, or `None` when `args` names no
/// command: no arguments, or `--screenshot`, which only the window can do.
pub fn run(args: &[String]) -> Option<u8> {
    let code = match args.first().map(String::as_str) {
        None | Some("--screenshot") => return None,
        Some("rename") => rename(&args[1..]),
        Some("status") => report_status(args.get(1).map(String::as_str)),
        Some("session-id") => record_session_id(args.get(1).map(String::as_str)),
        // An agent gets these two answered like any command that does not exist.
        Some("accounts") if !run_by_agent() => list_accounts(),
        Some("chat") => control::cli::show_chat(args.get(1), args.get(2)),
        Some("close") => close_from_pane(&args[1..]),
        Some("shot") => shot(&args[1..]),
        Some("sessions") => control::cli::sessions(&args[1..]),
        Some("status-of") => control::cli::status_of(&args[1..]),
        Some("path") => control::cli::path(&args[1..]),
        Some("pr") => control::cli::pr(&args[1..]),
        Some("events") => control::cli::events(&args[1..]),
        Some("media") => control::cli::media(&args[1..]),
        Some("tasks") => control::cli::tasks(&args[1..]),
        Some("runs") => runs::run(&args[1..]),
        Some("review") => control::cli::review(&args[1..]),
        Some("def") => control::cli::def(&args[1..]),
        Some("snooze") => control::cli::snooze(&args[1..]),
        Some("wake") => control::cli::wake(&args[1..]),
        Some("remove-worktree") => control::cli::remove_worktree(&args[1..]),
        Some("outside") => control::cli::outside(&args[1..]),
        Some("views") => control::cli::views(&args[1..]),
        Some("quiet") if !run_by_agent() => control::cli::quiet(&args[1..]),
        Some("show") => control::cli::show(&args[1..]),
        Some("next") => control::cli::next(&args[1..]),
        Some("read") => control::cli::read(&args[1..]),
        Some("send") => control::cli::send(&args[1..]),
        Some("new") => control::cli::new(&args[1..]),
        Some("config") => settings::run(&args[1..]),
        Some("voice") => settings::voice(&args[1..]),
        Some("projects") => control::cli::projects(&args[1..]),
        Some("add-project") => control::cli::add_project(&args[1..]),
        Some("pause") => control::cli::pause(&args[1..]),
        Some("resume") => control::cli::resume(&args[1..]),
        Some("mark") => control::cli::mark(&args[1..]),
        Some("rename-session") => control::cli::rename_session(&args[1..]),
        Some("close-session") => control::cli::close_session(&args[1..]),
        Some("update") => control::cli::update(&args[1..]),
        Some("open") => control::cli::open(&args[1..]),
        Some("present") => control::cli::present(&args[1..]),
        Some("diff") => control::cli::diff(&args[1..]),
        Some("filter") => control::cli::filter(&args[1..]),
        Some("view") => control::cli::view(&args[1..]),
        Some("lid") => control::cli::lid(&args[1..]),
        Some("icon") => control::cli::icon(&args[1..]),
        Some("remove-project") => control::cli::remove_project(&args[1..]),
        Some("link") => control::cli::link(&args[1..]),
        Some("phone") if !run_by_agent() => phone_command(&args[1..]),
        // Left out of the usage an agent sees: it is the installer's, not a session's.
        Some("hooks") => hooks::run(&args[1..]),
        Some("-h" | "--help" | "help") => {
            println!("{}", usage());
            0
        }
        Some(other) => {
            eprintln!("unknown command: {other}\n{}", usage());
            2
        }
    };
    Some(code)
}

/// How long `hangar close` waits for the window: one tick, plus the git checks of `--worktree`.
const CLOSE_WAIT: Duration = Duration::from_secs(30);
const CLOSE_POLL: Duration = Duration::from_millis(100);

/// Asks the running window to close this pane, and with `--worktree` delete its worktree, and
/// waits for its answer.
///
/// The window acts at once and refuses a worktree with pending work, so the agent learns from
/// the exit code whether anything happened. A closed pane ends this process too, so a success
/// may never get to print.
fn close_from_pane(args: &[String]) -> u8 {
    let id = match pane_id(std::env::var("HANGAR_PANE_ID").ok()) {
        Ok(id) => id,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let request = match config::CloseRequest::from_args(args) {
        Ok(request) => request,
        Err(e) => {
            eprintln!("{e}\nusage: hangar close [--worktree [--force]]");
            return 2;
        }
    };
    let (dir, replies) = (config::close_dir(), config::close_reply_dir());
    let reply = replies.join(&id);
    // An answer left from an earlier request would be taken for this one.
    let _ = std::fs::remove_file(&reply);
    if let Err(e) = std::fs::create_dir_all(&dir)
        .and_then(|_| std::fs::create_dir_all(&replies))
        .and_then(|_| std::fs::write(dir.join(&id), request.encode()))
    {
        eprintln!("could not ask Hangar to close the pane: {e}");
        return 1;
    }
    let until = std::time::Instant::now() + CLOSE_WAIT;
    while std::time::Instant::now() < until {
        let answer = std::fs::read_to_string(&reply).ok();
        if let Some((done, message)) = answer.as_deref().and_then(config::decode_close_reply) {
            let _ = std::fs::remove_file(&reply);
            if done {
                println!("{message}");
                return 0;
            }
            eprintln!("hangar close refused: {message}");
            return 1;
        }
        std::thread::sleep(CLOSE_POLL);
    }
    let _ = std::fs::remove_file(dir.join(&id));
    eprintln!(
        "Hangar did not answer, so nothing was closed. Is the window running? If not, close the \
         pane by hand and remove the worktree with `git worktree remove <path>`."
    );
    1
}

/// The pane this shell runs in, refused when it is missing or could name a file outside the
/// folders it is joined to.
fn pane_id(value: Option<String>) -> Result<String, &'static str> {
    match value {
        None => Err("HANGAR_PANE_ID is not set: run this inside a Hangar pane"),
        Some(id) if control::is_safe_id(&id) => Ok(id),
        Some(_) => Err("HANGAR_PANE_ID is not a pane id"),
    }
}

/// Claude Code hooks call this so a reopened pane resumes the same conversation.
fn record_session_id(id: Option<&str>) -> u8 {
    let pane = match pane_id(std::env::var("HANGAR_PANE_ID").ok()) {
        Ok(id) => id,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let Some(id) = id.map(str::trim).filter(|id| !id.is_empty()) else {
        eprintln!("usage: hangar session-id <claude session id>");
        return 2;
    };
    // The daemon puts this id on the command line that resumes the session.
    if !hangar_core::pane::is_safe_conversation_id(id) {
        eprintln!("not a session id: {id}");
        return 2;
    }
    let dir = config::session_id_dir();
    if let Err(e) = std::fs::create_dir_all(dir).and_then(|_| std::fs::write(dir.join(pane), id)) {
        eprintln!("could not record the session id: {e}");
        return 1;
    }
    0
}

/// Shows which GitHub accounts Hangar will try when it looks up a pull request.
fn list_accounts() -> u8 {
    let accounts = pr::accounts();
    if accounts.is_empty() {
        println!("No gh credentials found. Run: gh auth login");
        return 0;
    }
    println!("Hangar tries these accounts, in order, until one can see the repository:");
    for account in &accounts {
        let name = pr::account_name(account).unwrap_or_else(|| "unreachable".into());
        println!("  {name:<24} GH_CONFIG_DIR={}", account.display());
    }
    if accounts.len() == 1 {
        println!();
        println!("Only one account. To add a second one:");
        println!("  GH_CONFIG_DIR=~/.config/gh-<name> gh auth login");
    }
    0
}

/// `hangar shot [png] [--view <v> --session <id>]`: the view first, then the picture.
fn shot(args: &[String]) -> u8 {
    let mut args = args.to_vec();
    if let Err(e) = control::cli::shot_view(&mut args) {
        eprintln!("hangar: {e}");
        return 1;
    }
    if args.len() > 1 {
        eprintln!("usage: hangar shot [png] [--view diff|branch|chat|files --session <id>]");
        return 2;
    }
    ask_for_shot(args.first())
}

/// A picture's path as the user wrote it, made absolute from this command's folder.
fn shot_target(asked: &Path) -> PathBuf {
    std::path::absolute(asked).unwrap_or_else(|_| asked.to_path_buf())
}

/// How long `hangar shot` waits for the window to answer, and how often it looks.
const SHOT_WAIT: Duration = Duration::from_secs(12);
const SHOT_POLL: Duration = Duration::from_millis(100);

/// Asks the running Hangar to photograph its window, and waits until it has.
///
/// The window is the only thing on this machine that can photograph itself: GNOME answers
/// `AccessDenied` to everything else, and `gnome-screenshot` opens a dialog. So an agent that
/// wants to show what its change looks like asks the window, waits for the file and then names
/// it in its next message, which is what makes it appear in the conversation.
fn ask_for_shot(asked: Option<&String>) -> u8 {
    let dir = config::shot_dir();
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("hangar: no pude preparar {}: {e}", dir.display());
        return 1;
    }
    let stamp =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let target = match asked {
        // The window writes it from its own folder, and refuses a path that is not absolute.
        Some(path) => shot_target(Path::new(path)),
        None => config::state_dir().join(format!("shots/{}.png", stamp.as_millis())),
    };
    if let Some(parent) = target.parent()
        && let Err(e) = std::fs::create_dir_all(parent)
    {
        eprintln!("hangar: no pude preparar {}: {e}", parent.display());
        return 1;
    }
    // A picture already there would be mistaken for the new one.
    let _ = std::fs::remove_file(&target);
    let request = dir.join(format!("{}", stamp.as_nanos()));
    if let Err(e) = std::fs::write(&request, target.display().to_string()) {
        eprintln!("hangar: no pude pedir la captura: {e}");
        return 1;
    }
    // hangard leaves its reason here when it refuses the place.
    let refused = request.with_extension("refused");
    let until = std::time::Instant::now() + SHOT_WAIT;
    while std::time::Instant::now() < until {
        if target.is_file() {
            println!("{}", target.display());
            return 0;
        }
        if let Ok(why) = std::fs::read_to_string(&refused) {
            let _ = std::fs::remove_file(&refused);
            eprintln!("hangar: {why}");
            return 1;
        }
        std::thread::sleep(SHOT_POLL);
    }
    let _ = std::fs::remove_file(&request);
    eprintln!("hangar: la ventana no contestó. ¿Está Hangar abierto?");
    1
}

/// The token line of `hangar phone`, which says why the phone is off when there is no token.
fn token_line(token: &str) -> String {
    match token.trim().is_empty() {
        true => "  token    sin token: el sistema no dio números aleatorios para crearlo, así que \
                 el teléfono queda apagado"
            .to_string(),
        false => format!("  token    {token}"),
    }
}

/// Prints how to reach the phone client: its link, its token and what publishes it.
///
/// While `hangard` runs, it owns `config.json` and the token, so it is asked for them: a token
/// written here would be lost on the daemon's next save. Otherwise the token is written on
/// first use, by this command or by the app, whichever runs first, so the two agree on it.
fn show_phone() -> u8 {
    let (enabled, port, token, by_daemon) = match hangar_client::phone(&hangar_client::endpoint()) {
        Ok(settings) => {
            (settings.enabled, settings.listening.unwrap_or(settings.port), settings.token, true)
        }
        Err(_) => {
            let mut config = config::Config::load_or_seed();
            if config.phone.token.trim().is_empty() {
                config.phone.token = phone::new_token();
                config.save();
            }
            (config.phone.enabled, config.phone.port, config.phone.token.clone(), false)
        }
    };
    println!("Cliente de teléfono");
    println!(
        "  estado   {}",
        match enabled {
            true => "encendido",
            false => "apagado: hangar phone on lo enciende",
        }
    );
    println!("  escucha  127.0.0.1:{port} (nunca en otra interfaz)");
    if by_daemon {
        println!("  servidor hangard, el daemon de sesiones");
    }
    println!("{}", token_line(&token));
    println!("  config   {}", config::Config::path().display());
    println!();
    match tailnet_host() {
        Some(host) => {
            println!("Desde el teléfono, con Tailscale encendido en los dos lados:");
            println!("  https://{host}/?t={token}");
            println!();
            println!("Si todavía no publicaste el puerto en el tailnet, acá:");
            println!("  tailscale serve --bg {port}");
            println!("  tailscale serve status     # para ver qué quedó publicado");
        }
        None => {
            println!("Tailscale todavía no responde en esta máquina. Los pasos son:");
            println!("  1. instalarlo:  curl -fsSL https://tailscale.com/install.sh | sh");
            println!("  2. entrar:      sudo tailscale up");
            println!("  3. publicar:    tailscale serve --bg {port}");
            println!("  4. en el teléfono, la app de Tailscale con la misma cuenta");
            println!("Después `hangar phone` te imprime el link con el nombre de la máquina.");
        }
    }
    println!();
    println!("Para probarlo acá mismo: http://127.0.0.1:{port}/?t={token}");
    0
}

/// `hangar phone` and its subcommands.
fn phone_command(args: &[String]) -> u8 {
    match args.first().map(String::as_str) {
        None => show_phone(),
        Some("on") => phone_switch(true),
        Some("off") => phone_switch(false),
        Some("pair") => phone_pair(),
        Some("devices") => phone_devices(),
        Some("revoke") => match args.get(1) {
            Some(device) => phone_revoke(device),
            None => {
                eprintln!(
                    "uso: hangar phone revoke <id>   (los ids salen en hangar phone devices)"
                );
                2
            }
        },
        Some("serve") => phone_serve(),
        Some(other) => {
            eprintln!(
                "hangar phone: no conozco «{other}». Opciones: on, off, pair, devices, revoke, serve"
            );
            2
        }
    }
}

/// One request to the running daemon about the phone, with its error printed.
fn phone_ask(action: hangar_proto::PhoneAction) -> Result<hangar_proto::PhoneState, u8> {
    match hangar_client::phone_control(&hangar_client::endpoint(), action) {
        Ok((state, None)) => Ok(state),
        Ok((_, Some(error))) => {
            eprintln!("hangar phone: {error}");
            Err(1)
        }
        Err(e) => {
            eprintln!("hangar phone: hangard no contestó ({e}). ¿Está Hangar abierto?");
            Err(1)
        }
    }
}

/// `hangar phone on|off`. Without a daemon the config is changed for its next start.
fn phone_switch(on: bool) -> u8 {
    let action = hangar_proto::PhoneAction::Enable { on };
    match hangar_client::phone_control(&hangar_client::endpoint(), action) {
        Ok((state, error)) => {
            if let Some(error) = error {
                eprintln!("hangar phone: {error}");
                return 1;
            }
            match state.listening {
                Some(port) => println!("Servidor del teléfono encendido en 127.0.0.1:{port}."),
                None => println!("Servidor del teléfono apagado."),
            }
            if on {
                println!("Siguiente paso: hangar phone pair");
            }
            0
        }
        Err(_) => {
            let mut config = config::Config::load_or_seed();
            config.phone.enabled = on;
            if on && config.phone.token.trim().is_empty() {
                config.phone.token = phone::new_token();
            }
            config.save();
            let word = if on { "encendido" } else { "apagado" };
            println!("Queda {word} en el config; hangard lo aplica cuando arranque.");
            0
        }
    }
}

/// How often `hangar phone pair` asks whether the code was used.
const PAIR_POLL: std::time::Duration = std::time::Duration::from_secs(1);

/// `hangar phone pair`: the QR, the link and the code, then waits for a phone to use it.
fn phone_pair() -> u8 {
    let state = match phone_ask(hangar_proto::PhoneAction::Pair) {
        Ok(state) => state,
        Err(code) => {
            eprintln!("Encendé el servidor con: hangar phone on");
            return code;
        }
    };
    let Some(code) = state.pairings.last().cloned() else {
        eprintln!("hangar phone: el daemon no devolvió un código");
        return 1;
    };
    let link = hangar_core::pairing::link(&state.base, &code.code);
    match hangar_core::pairing::Qr::of(&link) {
        Some(qr) => print!("{}", qr.terminal()),
        None => println!("(el link no entra en un QR)"),
    }
    println!();
    println!("Escaneá el QR con la cámara del teléfono, o abrí:");
    println!("  {link}");
    println!("Código: {}   (vence en 10 minutos, sirve una vez)", spaced(&code.code));
    if !state.tailscale.published {
        println!();
        println!("Ojo: el puerto todavía no está publicado en Tailscale, así que el link solo");
        println!("anda en esta máquina. Para el teléfono: hangar phone serve");
    }
    println!();
    println!("Esperando a que un teléfono lo use… (Ctrl+C para salir)");
    loop {
        std::thread::sleep(PAIR_POLL);
        let now = hangar_core::ids::now_ms();
        let Ok((state, _)) = hangar_client::phone_control(
            &hangar_client::endpoint(),
            hangar_proto::PhoneAction::Status,
        ) else {
            eprintln!("hangar phone: se perdió la conexión con hangard");
            return 1;
        };
        let found = state.pairings.iter().find(|c| c.code == code.code);
        if let Some(paired) = found.and_then(|c| c.paired.as_ref()) {
            println!("Conectado: {} ({})", paired.name, paired.device);
            return 0;
        }
        if found.is_none() || now >= code.expires_ms {
            println!("El código venció. Pedí otro con: hangar phone pair");
            return 1;
        }
    }
}

/// A code as two groups of four, which is easier to read out.
fn spaced(code: &str) -> String {
    match code.len() {
        8 => format!("{} {}", &code[..4], &code[4..]),
        _ => code.to_string(),
    }
}

/// How long ago `then_ms` was, for the device list.
fn ago(now_ms: u64, then_ms: u64) -> String {
    if then_ms == 0 {
        return "nunca".into();
    }
    let minutes = now_ms.saturating_sub(then_ms) / 60_000;
    match minutes {
        0 => "recién".into(),
        1..=59 => format!("hace {minutes} min"),
        60..=1439 => format!("hace {} h", minutes / 60),
        _ => format!("hace {} días", minutes / 1440),
    }
}

/// `hangar phone devices`.
fn phone_devices() -> u8 {
    let state = match phone_ask(hangar_proto::PhoneAction::Status) {
        Ok(state) => state,
        Err(code) => return code,
    };
    if state.devices.is_empty() {
        println!("No hay teléfonos conectados. Conectá uno con: hangar phone pair");
        return 0;
    }
    let now = hangar_core::ids::now_ms();
    println!("{:<15} {:<24} {:<14} conectado", "id", "nombre", "última vez");
    for device in &state.devices {
        println!(
            "{:<15} {:<24} {:<14} {}",
            device.id,
            device.name,
            ago(now, device.last_seen),
            ago(now, device.created)
        );
    }
    println!();
    println!("Para desconectar uno: hangar phone revoke <id>");
    0
}

/// `hangar phone revoke <id>`.
fn phone_revoke(device: &str) -> u8 {
    match phone_ask(hangar_proto::PhoneAction::Revoke { device: device.to_string() }) {
        Ok(_) => {
            println!("Desconectado: {device}. Su token ya no sirve.");
            0
        }
        Err(code) => code,
    }
}

/// `hangar phone serve`: publishes the port when Tailscale is ready, or says what is missing.
fn phone_serve() -> u8 {
    let state = match phone_ask(hangar_proto::PhoneAction::Status) {
        Ok(state) => state,
        Err(code) => return code,
    };
    let tailscale = &state.tailscale;
    if !tailscale.installed {
        println!("Tailscale no está instalado en esta máquina:");
        println!("  1. instalalo desde https://tailscale.com/download");
        println!("  2. iniciá sesión con la cuenta que va a usar el teléfono");
        println!("  3. volvé a correr: hangar phone serve");
        return 1;
    }
    if !tailscale.logged_in {
        println!(
            "Tailscale está instalado pero sin sesión. Iniciala (en Linux: sudo tailscale up)"
        );
        println!("y volvé a correr: hangar phone serve");
        return 1;
    }
    if tailscale.published {
        println!("Ya está publicado: {}", tailscale.url.as_deref().unwrap_or_default());
        return 0;
    }
    match phone_ask(hangar_proto::PhoneAction::Serve) {
        Ok(state) if state.tailscale.published => {
            println!("Publicado en {}", state.tailscale.url.as_deref().unwrap_or_default());
            println!("Siguiente paso: hangar phone pair");
            0
        }
        Ok(_) => {
            println!("tailscale serve corrió pero el puerto no aparece publicado todavía.");
            println!("Revisalo con: tailscale serve status");
            1
        }
        Err(code) => {
            println!("Si Tailscale pide permisos, corré vos: tailscale serve --bg {}", state.port);
            code
        }
    }
}

/// This machine's name inside the tailnet, from `tailscale status --json`.
fn tailnet_host() -> Option<String> {
    let output =
        hangar_core::platform::command("tailscale").args(["status", "--json"]).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let status: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
    let name = status["Self"]["DNSName"].as_str()?.trim_end_matches('.').to_string();
    (!name.is_empty()).then_some(name)
}

/// Claude Code hooks call this to report what the agent is doing; see `docs/hooks.md`.
fn report_status(state: Option<&str>) -> u8 {
    let id = match pane_id(std::env::var("HANGAR_PANE_ID").ok()) {
        Ok(id) => id,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let Some(state) = state.and_then(status::State::from_slug) else {
        eprintln!("usage: hangar status working|needs-you|done");
        return 2;
    };
    // Pausing is the user's decision, so a hook cannot set it.
    if state == status::State::Paused {
        eprintln!("paused is set from the app, not by an agent");
        return 2;
    }
    if let Err(e) = status::report(&id, state) {
        eprintln!("could not report status: {e}");
        return 1;
    }
    0
}

fn rename(args: &[String]) -> u8 {
    let id = match pane_id(std::env::var("HANGAR_PANE_ID").ok()) {
        Ok(id) => id,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let name = args.join(" ");
    let dir = config::rename_dir();
    if let Err(e) = std::fs::create_dir_all(dir).and_then(|_| std::fs::write(dir.join(id), name)) {
        eprintln!("could not rename pane: {e}");
        return 1;
    }
    0
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_missing_phone_token_says_why_the_phone_is_off() {
        assert!(super::token_line("").contains("sin token"), "{}", super::token_line(""));
        assert_eq!(super::token_line("abc"), "  token    abc");
    }

    use super::*;

    #[test]
    fn the_phone_list_says_how_long_ago_in_words() {
        assert_eq!(ago(10, 0), "nunca");
        assert_eq!(ago(30_000, 1), "recién");
        assert_eq!(ago(5 * 60_000 + 1, 1), "hace 5 min");
        assert_eq!(ago(3 * 3_600_000 + 1, 1), "hace 3 h");
        assert_eq!(ago(2 * 86_400_000 + 1, 1), "hace 2 días");
        assert_eq!(spaced("ABCD2345"), "ABCD 2345");
    }

    #[test]
    fn an_unknown_phone_subcommand_is_refused() {
        assert_eq!(phone_command(&["nope".to_string()]), 2);
        assert_eq!(phone_command(&["revoke".to_string()]), 2);
    }

    #[test]
    fn a_pane_id_that_could_leave_its_folder_is_refused() {
        assert_eq!(pane_id(Some("18f3a2b9c".into())).as_deref(), Ok("18f3a2b9c"));
        assert!(pane_id(None).is_err());
        for bad in ["../../x", "a/b", "", "a b"] {
            assert!(pane_id(Some(bad.into())).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_relative_picture_path_is_sent_from_the_commands_folder() {
        let here = std::env::current_dir().expect("the test's folder");
        assert_eq!(shot_target(Path::new("shot.png")), here.join("shot.png"));
        let absolute = here.join("x").join("shot.png");
        assert_eq!(shot_target(&absolute), absolute, "an absolute path stays");
    }

    #[test]
    fn the_usage_an_agent_sees_never_mentions_accounts() {
        let lower = USAGE.to_lowercase();
        for word in ["account", "cuenta", "organi", "hidden", "agent-control", "phone"] {
            assert!(!lower.contains(word), "usage mentions {word}");
        }
        assert!(USER_USAGE.contains("hangar accounts") && USER_USAGE.contains("hangar phone"));
        assert!(USER_USAGE.contains("--account <profile>"), "the user learns of --account");
    }

    #[test]
    fn every_agent_command_is_in_the_usage_and_quiet_only_in_the_user_s() {
        for command in [
            "status-of",
            "path",
            "pr",
            "events",
            "media",
            "tasks",
            "review",
            "def",
            "snooze",
            "wake",
            "remove-worktree",
            "outside",
            "views",
            "--detail",
            "--file",
            "--session",
            "--view",
            "--delete",
            "needs-you",
        ] {
            assert!(USAGE.contains(command), "the usage lists {command}");
        }
        assert!(!USAGE.contains("hangar quiet"), "quiet mutes the user's alerts");
        assert!(USER_USAGE.contains("hangar quiet"));
    }
}
