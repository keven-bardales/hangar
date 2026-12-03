# Contributing to Hangar

Thanks for helping. Bug reports, fixes, new agent profiles and documentation are all welcome.

## Before you start

- **A bug:** open an issue with the bug template, unless it is a security problem; those go
  through [SECURITY.md](SECURITY.md).
- **A feature or a larger change:** open an issue first to agree on the approach, so a pull
  request does not go in a direction that cannot be merged.
- **The conventions:** read [AGENTS.md](AGENTS.md). It holds the code conventions, what "done"
  means and the documentation each kind of change updates, for people and coding agents alike.

## Build

The [README](README.md#build-from-source) lists the system packages per operating system. Then:

```sh
cargo build --workspace
```

A bare `cargo build` covers only the daemon, the `hangar` command and their libraries
(`default-members` in `Cargo.toml`); the window and its editor need `--workspace` or `-p`.

## Test

Run the tests of the crates you changed, with a limit on parallel jobs so a full build does not
take over the machine:

```sh
cargo test -j 4 -p hangar-core
cargo test -j 4 -p hangar-next -- --test-threads=4
```

Some tests create git repositories and commit, so git needs a name and email configured. Tests
must never read or write your real `~/.config/hangar` or your worktrees; point
`XDG_CONFIG_HOME` and `XDG_STATE_HOME` at a temporary folder when a manual run would write them,
or give `hangard` and `hangar-next` a scratch `--profile <dir>`.

Before opening a pull request:

```sh
cargo fmt --all -- --check
cargo clippy -j 4 --workspace --all-targets -- -D warnings
```

CI runs the format check, clippy and the whole test suite on Linux, Windows and macOS for every
pull request.

## Commits

- [Conventional Commits](https://www.conventionalcommits.org): `feat:`, `fix:`, `refactor:`,
  `docs:`, `chore:`, `test:`, `ci:`.
- An imperative subject under 72 characters, and a body of one to three lines only when the why
  is not obvious.
- One behavior per commit, with its tests and its documentation.

## Pull requests

1. Fork the repository and create a branch from `main`.
2. Make the change with its tests. A bug fix comes with a test that fails without the fix.
3. Run the checks above and fill in the pull request template.
4. A change to the window needs a manual check: start the release build and try it. Attach a
   screenshot when the change is visible.
5. A maintainer reviews it. Keep the pull request focused; split unrelated changes.

By submitting a contribution you agree that it is licensed under the project's dual
MIT OR Apache-2.0 license, as the [README](README.md#license) states.
