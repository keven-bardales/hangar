# Working on Hangar

Instructions for any agent or person changing this repository. Read
[README.md](README.md) for what the app does and [docs/architecture.md](docs/architecture.md)
for how it works before editing code.

## Commands

Rust is installed per user with rustup; if `cargo` is not found, use `~/.cargo/bin/cargo`.
The machine usually runs other agents' test suites, so run builds at low priority with a
job limit.

| Task              | Command                                                  |
| ----------------- | -------------------------------------------------------- |
| Format            | `cargo fmt --all`                                        |
| Lint              | `nice -n 15 cargo clippy -j 4 --workspace --all-targets` |
| Test              | `nice -n 15 cargo test -j 4 -p <crate>`                  |
| Release build     | `nice -n 15 cargo build --release -j 4 --workspace`      |
| Run               | `./target/release/hangard`, then `./target/release/hangar-next` |
| Picture of the running window | `hangar shot [file.png]`                     |

A bare `cargo build` or `cargo test` at the root covers only `default-members` in
`Cargo.toml` (the daemon, the command line and the libraries they share); the window and its
editor crates need `--workspace` or `-p`.

**Done means:** `cargo fmt --all --check` passes, clippy reports zero warnings, tests pass and
the release build succeeds. Lints live in `[workspace.lints]` in `Cargo.toml`; fix the code
rather than adding `#[allow]`, and when an `allow` is unavoidable, put a one-line reason above it.

A GUI change also needs a manual check: start the release binary and try the changed
behavior. Say so in your report if you could not, because only the user can see the window.
When Hangar is already running, `hangar shot` asks that window to photograph itself and prints
the path; naming that path in your answer draws it in the conversation pane, which is how the
user sees what you changed without opening anything. Taking several and naming them all makes
one gallery. For a window the user is not running, use `hangar-next --screenshot <png>
<seconds>` against a scratch `hangard --profile`, as `docs/ui.md` describes.
Never stop a Hangar process you did not start: the user's agents run inside it.

## Code conventions

- **Keep the window's thread free.** `update` and `view` in `hangar-next` run on the thread
  that draws. Anything that can take more than a few milliseconds (running `git`, reading many
  files, network) runs on a thread or a subscription and comes back as a `Message`.
- **Toolkit-free logic.** Parsing, path handling and decision logic go in `hangar-core` or
  another library crate with no iced in it, so they can be unit tested and the daemon can use
  them.
- **The daemon owns the sessions.** A terminal, a session's state and `config.json` belong to
  `hangard`; the window asks for changes through `hangar-client` and never writes the config
  itself.
- **Errors.** Fallible functions in logic modules return `anyhow::Result` with `context`.
  The window shows the error to the user or logs it with `eprintln!("hangar: ...")`. No
  `unwrap()` or `expect()` on anything that depends on the file system, a subprocess or user
  input.
- **No panics in `update`, `view` or the daemon's threads.** A panic in the daemon ends every
  session the user has open.
- **`unsafe`** only for platform calls with no safe wrapper, each block preceded by a
  `// SAFETY:` comment.
- **Dependencies.** Add a crate only when the standard library or a crate already in the
  workspace cannot do the job in a few lines. State the reason in the commit body.

## Style

- **Language:** code, comments, docs and commit messages are in English. User-facing text
  in the window is in Spanish, matching the existing strings.
- **Comments** explain why, never what, in one line when possible. No change history.
- **Names:** `snake_case` functions, `CamelCase` types, constants in `SCREAMING_CASE` at
  the top of the module with a doc comment when the value is a tuning choice
  (`WORKING_WINDOW_MS`).
- **Colours and sizes** come from `crates/hangar-next/brand/tokens.toml` and `typography.rs`;
  never write a colour or a font size as a literal in a view.
- **Formatting** is whatever `cargo fmt` produces with `rustfmt.toml`.

## Tests

- Unit tests sit in a `#[cfg(test)] mod tests` at the bottom of the module they test.
- Test logic modules directly with literal input, as `git::tests` does with porcelain text.
- Code that needs a git repository creates one in a temporary directory and removes it;
  never point a test at the user's real repositories or config.
- The window is tested through iced's headless simulator (`iced_test`), clicking and typing
  against the real view, in `crates/hangar-next/src/app/ui_tests*.rs`.
- A bug fix comes with a test that fails before the fix whenever the logic is testable.

## Commits

- Conventional commits: `feat:`, `fix:`, `refactor:`, `docs:`, `chore:`, `test:`.
- Imperative subject under 72 characters; a body of one to three lines only when the why
  is not obvious.
- No co-author or AI attribution lines.
- One behavior per commit, with its tests and docs.

## Branches

`main` is the newest Hangar, and the installed Hangar is built from it.

- Start every change from an up-to-date `main` (`git fetch origin` and branch from
  `origin/main`), never from another feature branch or an old worktree.
- When the change passes the checks under "Done means", merge it into `main` and push
  `main` to `origin` before installing it. Install only builds of `main`.
- If `main` moved while you worked, rebase your branch on it and run the checks again.

## Documentation

- Changing a shortcut, command, config field or file location: update `README.md`.
- Changing how state, threads or the update loop work: update `docs/architecture.md`.
- Making or reversing a design choice: add or edit an entry in `docs/decisions.md`.
- Finishing or adding a roadmap item: update `docs/roadmap.md`.

## Safety

- Never read `.env` files, credentials or private keys.
- Never use `sudo`; ask the user to run the command.
- Tests and manual runs must not modify `~/.config/hangar/config.json` or the user's
  worktrees. Point `XDG_CONFIG_HOME` and `XDG_STATE_HOME` at a temporary directory when a
  run would write them.
