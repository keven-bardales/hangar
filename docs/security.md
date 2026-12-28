# Security

What Hangar trusts, what it does not, and what each defense covers. Read it before changing the
phone server, the daemon's socket, the artifact viewer or anything that types into a terminal.

## Who can reach what

**The daemon (`hangard`)** listens on a local socket and nowhere else: `<state>/hangard.sock` on
Linux and macOS, or `/tmp/hangar-<uid>/<hash>.sock` when that path is longer than a socket
address holds (103 bytes on macOS, 107 on Linux). The daemon creates that folder as `0700`, and
both the daemon and every client refuse it when it is a symbolic link, belongs to another user
or others can open it, so a folder another user made first in `/tmp` cannot hold a socket that
reads what a client sends. On Windows it is the named pipe `\\.\pipe\hangard-<sid>`, named after the
user's security identifier (see `hangar-proto`). Until older builds are gone it also serves the old
name `hangard-<username>`, with the same descriptor, so older windows and `hangar` commands still
reach it (see `docs/decisions.md`).
Whoever can open it can do anything Hangar can. The windows (`hangar-next`, the GTK window), the
`hangar` command and the agents inside sessions are its clients; which client is allowed to do
what is the subject of the caller-identity work, not of this page.

**The phone server** is an HTTP server on `127.0.0.1` only. It is off until it is turned on with
`hangar phone on`, the "Conectar teléfono" screen or `phone.enabled` in `config.json`. The phone
reaches it through Tailscale (`tailscale serve`), never through an open port. Every `/api` route
except `POST /api/pair` needs a token in the `X-Hangar-Token` header or, for picture addresses
and the first link, as `?t=`: either the 64-character master token from `config.json` or the
token of one paired phone. A phone gets its own token by sending a pairing code shown as a QR
code; codes are single use, expire after 10 minutes, and after 5 wrong codes in a minute every
pairing attempt gets 429. Only the SHA-256 of each phone's token is stored, under
`phone.devices`, and revoking a phone refuses its token at once. The page, its service worker,
manifest and icon carry no data and are served to anyone who reaches the port. When a
`phone-web/` folder (the phone app's web build) sits beside `hangard`, its files are served
instead; paths are resolved inside that folder, hidden files are refused even by their Windows
short names, and SVG files get a sandboxing policy. See `docs/phone.md`.

**Agents are semi-trusted.** They run as the user and can already read and write the user's
files, so Hangar does not try to contain them. What Hangar must not do is give text an agent
wrote more power than the agent had: a message rendered as a page that runs script with the phone
token, a file name typed into a shell that runs a command, a transcript line that makes Hangar
copy a private key somewhere a web page can read it, or terminal output that replaces the
clipboard. Those are the cases below.

## What each defense covers

| Threat | Defense | Where |
| ------ | ------- | ----- |
| An agent's message, title or link carries HTML or a `javascript:` URL that runs in the phone page and steals the token from `localStorage` | `escape()` covers `& < > " '`; links open only `http(s):` and `mailto:` (`safeUrl`); every value put into the page's HTML is escaped | `assets/phone/index.html` |
| Script that slips past the escaping anyway | Each load of the page gets a fresh nonce on its one `<script>` and a `Content-Security-Policy` that runs nothing else, sends requests only to the server itself and cannot be framed; `X-Content-Type-Options: nosniff` and `Referrer-Policy: no-referrer` on every reply | `Reply::page`, `Reply::wire` in `crates/hangar-core/src/phone.rs` |
| A server started by default on a machine that never set up a phone | `phone.enabled` is `false` unless the config says `true`; a config saved before this change already says `true` and keeps working | `PhoneRecord` in `crates/hangar-core/src/config.rs` |
| Another local user reading the token from `config.json` | Files written by `write_atomic` are `0600` on Unix; on Windows they keep the user profile's permissions | `write_atomic` in `config.rs` |
| Another local user reading `hangard.log`, `events.json`, screenshots, phone uploads or reviews in the state folder, which macOS keeps under a home others can list | The daemon and the window create the config and state folders as `0700` and tighten them when an older version left them open, so nothing below them is reachable by another user whatever its own mode; files written through `write_atomic` are `0600` as well. The process umask is left alone, because every shell, agent and build in a terminal inherits it. Only those two folders are changed, never a repository | `make_roots_private` and `write_atomic` in `crates/hangar-core/src/config.rs` |
| A token made from the clock and the process id when the system's random source fails, which someone who knows roughly when the daemon started could guess | No fallback: a failed random source leaves an empty token, which matches nothing, and both phone servers (the daemon's and the GTK window's) refuse to start without a token, logging why; `hangar phone` prints that the phone is off for lack of a token | `new_token` and `listen` in `phone.rs`, `Phone::start` in `crates/hangard/src/phone.rs`, `token_line` in `crates/hangar-cli/src/lib.rs` |
| A `config.json` with one typo, or a moment it cannot be read, makes Hangar write defaults over it, losing projects, sessions and the phone token; any `hangar` command an agent runs could do it | Only the daemon, which owns the file, writes a first config, and only when there is none. A file it cannot parse is renamed to `config.json.broken-<ms>` with its bytes untouched and a warning is logged; any other process, or a file that cannot be read, gets defaults in memory and that process never saves over the file | `load_at`, `own_config_file` in `config.rs` |
| A power cut right after a save leaves `config.json` empty, because the rename reached the disk before the new bytes did | `write_atomic` flushes the new file to disk before renaming it into place, and on Unix flushes the folder after | `write_atomic` in `config.rs` |
| Guessing the token from response times | The token is compared in constant time, and an empty token matches nothing | `same_token` in `phone.rs` |
| A transcript names a served path such as `C:\...` or `../..` and the artifact copy lands outside its folder | Every served path and file name goes through `clean()`, which drops `.`, `..`, empty parts and anything with `:` | `relative`, `clean` in `crates/hangar-core/src/artifacts.rs` |
| A transcript names `~/.ssh/id_rsa` or `.env` as an artifact file, and the copy is opened in a webview with network access | Files that look like secrets (`phone::is_secret`, `.git-credentials`, `.pypirc`, `.credentials.json`), anything inside `.ssh`, `.gnupg`, `.aws`, `.kube`, `.docker` or `.config/gh`, compared without case, and any link that resolves to one of those are never copied | `secret` in `artifacts.rs` |
| An agent's message names a private file so the phone's evidence list serves it | `GET /api/sessions/:id/media` serves only paths already on that session's list, and a file enters the list only when its first bytes are those of an image, a video or a PDF | `is_media` in `crates/hangar-core/src/evidence.rs`, `media_reply` in `phone.rs` |
| A local artifact page sends what it can read to another site | Local pages get `connect-src 'self'; form-action 'self'`; they still load scripts, styles, fonts and pictures from the web, because charts and fonts come from CDNs | `serve` in `crates/hangar-view/src/lib.rs` |
| A program, or a file an agent prints, replaces the clipboard with OSC 52 | OSC 52 writes are ignored unless `terminal.allow_clipboard_write` is `true`, which hangar-client applies to every screen when the window loads its config; reading the clipboard was never allowed | `crates/hangar-core/src/terminal/session.rs`, `Client::config_loaded` |
| A dropped or pasted file whose name holds `$(...)`, backticks or `;` runs a command when typed into a shell | Paths are typed single-quoted for POSIX shells unless every character is plain. On Windows, where the session may run Git Bash or PowerShell, a path is double-quoted, or single-quoted when it has `$`, a backtick or `!`; one that also has a single quote, or that has a typographic quote (U+2018 to U+201E, which PowerShell reads as a quote), has no quoting both shells read literally and is not typed. A name with a control character (C0, DEL or C1) is never typed | `typed_path` in `crates/hangar-core/src/platform.rs` |
| A dropped or pasted file whose name holds `$(...)`, backticks or `;` runs a command when typed into a shell | Paths are typed single-quoted for POSIX shells unless every character is plain. On Windows, where the session may run Git Bash or PowerShell, a path is double-quoted, or single-quoted when it has `$`, a backtick or `!`; one that also has a single quote has no quoting both shells read literally and is not typed | `typed_path` in `crates/hangar-core/src/platform.rs` |
| Another user on the same Mac or Linux machine creates `/tmp/hangar-<uid>` first, which a state folder whose path is too long for a socket uses, and receives every keystroke a window sends | The daemon creates the folder as `0700`; it and every client check, without following links, that the folder is a folder owned by this user that nobody else can open, and refuse it otherwise. In a sticky `/tmp` nobody else can then rename or replace it | `crates/hangar-proto/src/socket.rs` |
| Another user on the same Windows machine creates the daemon's pipe first, since its name is predictable, and receives every keystroke a window sends | The daemon creates the pipe as its first instance, so a pipe someone else made is an error, and gives it a security descriptor that admits only the user and SYSTEM (the default lets Everyone and Anonymous read it). A client asks which process serves the pipe and refuses one whose token belongs to another user before it sends anything | `listen` in `crates/hangard/src/server.rs`; `check_daemon_owner` in `crates/hangar-proto` |
| A local program opens many connections to the daemon and never speaks, each holding a thread forever | A connection gets 5 seconds to send its hello and is closed after that; a client that said hello is never timed out | `read_hello` in `crates/hangard/src/server.rs` |
| A cloned repository's `.git/config` names a program as `core.fsmonitor`, which Hangar's background `git status` and `diff` would run | Both git command builders pass `-c core.fsmonitor=false`, which wins over any repository config | `base` in `crates/hangar-core/src/git.rs`, `git` in `crates/hangar-files/src/git.rs` |
| A connection claims a 16 MiB frame and sends a few bytes, many times over, so the daemon reserves memory for data that never comes | A frame's payload grows with the bytes that arrive, up to its declared length, instead of being allocated whole from the length prefix | `read_frame` in `crates/hangar-proto/src/lib.rs` |
| A panic on one thread poisons a terminal's lock and takes every later reader down with it | The terminal session's locks recover a poisoned guard instead of unwrapping | `session.rs` |
| Whoever has a phone's token types commands in an empty terminal | Typing, and messages, keys or files sent to an empty terminal, need a paired phone with its Face ID lock on and a fresh unlock; every other route of a locked phone answers 423 | `may_type`, `route` in `phone.rs`, `unlock.rs` |
| A phone subscribes to notices with an address of this machine or its network, so `hangard` sends requests there | Only the hosts of the Apple, Google, Mozilla and Microsoft push services are taken, over HTTPS, with no port, user, fragment or `curl` pattern; redirects are not followed | `service` in `push.rs`, `post` in `speech/http.rs` |
| An agent's message names a credential file so the phone can download it | Only files the agent's messages name are offered, never the ones `holds_secrets` knows, checked again before the file is read; paths to another machine are never looked at | `downloads` in `evidence.rs`, `download_reply` in `phone.rs` |

## Known gaps

- When an agent exits and leaves its shell open, that session still counts as an agent's, so a
  message from a phone with no lock reaches the shell. Only empty terminals ask for the lock.
- The phone token also travels in `?t=` addresses: the link `hangar phone` prints and the
  addresses of pictures, which `<img>` cannot send a header for. The page removes `?t=` from its
  address bar as soon as it stores the token.
- The phone keeps the pictures, videos and PDFs it showed in its browser cache for up to 30 days, and
  revoking its token does not erase them. Clearing the site's data on the phone does.
- A local artifact page can still leak data through a picture or script address, since those may
  load from any site. `connect-src` stops `fetch`, `XMLHttpRequest`, WebSockets and beacons only.
- The artifact copy does not check that a file is inside the session's folder: agents publish from
  their own scratch folders, which are outside it.
