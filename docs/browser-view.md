# Watching the browser a session drives

The user asks Claude to drive a web app with Playwright and wants to watch it from inside Hangar,
switching chats and coming back: "ponte a controlar esta app a claude con playright y que le
pudiera decir que adentro de hangar me muestre y me pueda cambiar de chat regresar y que vea
ahi en realtime lo que va haciendo". Before this, the browser was a separate window somewhere
on the desktop, or headless and invisible.

In hangar-next, the session header's `◫` button (or the leader key `Ctrl+.` then `v`) replaces
the session's pane with "Navegador": the browser's tabs in a row, the shown tab's title and
address, "Ver la ventana", "Cerrar", and a live picture of the tab scaled to fit the pane.
Switching to another session keeps the view open for this one; coming back shows it again.

## How it finds the browser

Hangar never starts, closes or navigates a browser. It only looks at the ones a session's
programs already started.

1. The window asks the daemon with `ClientMessage::Browsers { id, session }`
   (`crates/hangar-proto/src/lib.rs`). The daemon walks the process tree under the session's
   program and keeps every Chromium-family process (`chrome`, `msedge`, `chromium`,
   `chrome-headless-shell`, ...) that is not a helper (no `--type=`) and whose parent is not a
   browser (`crates/hangar-core/src/browser.rs`).
2. For each one it reads the command line (`/proc/<pid>/cmdline` on Linux, the process's
   parameters block on Windows) and finds its DevTools port: `--remote-debugging-port=<n>`,
   or, for port 0, the `DevToolsActivePort` file Chrome writes into its `--user-data-dir`.
   A port file left from an earlier run is ignored when the browser asked for no port.
3. The answer, `DaemonMessage::Browsers { id, browsers, error }`, lists each browser's pid,
   program, port and whether it is headless. `error` says why there is no list: an unknown
   session, or a sleeping one.

An older daemon reads the request as unknown and does not answer; the window gives up after
five seconds and says the daemon may be older. An older window ignores the answer.

### Turning it on: "Ver el navegador de los agentes"

The Playwright MCP server launches its browser with `--remote-debugging-pipe`, a pipe only
Playwright holds, so there is no port to watch. The port has a cost: while the browser runs,
any program on this machine can drive it through that port, including the sites signed in on
the Playwright profile. So it is off by default.

Opciones, under "Agentes", has the toggle "Ver el navegador de los agentes". It sets
`"browser_view": true` in `config.json` (left out while off). With it on, every session the
daemon starts from then on gets `PLAYWRIGHT_MCP_CONFIG` set to `<state>/playwright-mcp.json`
(`hangar_core::pane::with_browser_port`, called by `hangard`'s session start); with it off,
the session's environment gets nothing. Sessions already running keep the browser they have.
While it is off, the view says "Activá 'Ver el navegador de los agentes' en Opciones; se aplica
a sesiones nuevas." when it finds a browser without a port or none at all.

The file holds only:

```json
{ "browser": { "launchOptions": { "args": ["--remote-debugging-port=0"] } } }
```

Playwright merges it over its defaults, so the channel, headless mode and profile stay as they
were, and Chrome picks a free port and writes it to `DevToolsActivePort`. A
`PLAYWRIGHT_MCP_CONFIG` already in Hangar's environment, or `--config` on the MCP server's
command line, wins, and then nothing is added. With the setting on, a session started before
it keeps its browser without a port; the view says so and asks to restart the session. The
port listens on `127.0.0.1` only.

Not covered: Claude in Chrome (the extension drives the regular Chrome, which has no port and
is not under the session), and scripts that call `chromium.launch()` themselves, such as a
standalone QA harness, which use a pipe too.

## How it streams

`crates/hangar-next/src/browser.rs` runs one thread per view on screen, started by an iced
subscription keyed on the session. It:

- asks the daemon every 3 seconds until a browser with a port shows up;
- reads the tabs from `GET http://127.0.0.1:<port>/json/list` every 2 seconds, keeping
  `type: "page"` and dropping extension pages;
- opens the shown tab's WebSocket (only `ws://127.0.0.1`, `localhost` or `[::1]`) and sends
  `Page.startScreencast` with JPEG at quality 60 and at most 1280 x 800;
- decodes each `Page.screencastFrame` to pixels on its own thread and hands it to the window,
  then acknowledges it with `Page.screencastFrameAck`. Chrome sends the next frame only after
  the acknowledgement, and the thread waits at least 100 ms between two, so the view draws at
  most ten frames a second, and none while the page does not change.

"Ver la ventana" sends `Browser.getWindowForTarget`, restores that window with
`Browser.setWindowBounds { windowState: "normal" }` and activates the tab with
`Page.bringToFront`. Whether the window also takes the keyboard is up to the operating system.
A headless browser has no window, so the button does nothing visible there.

The view only watches. It sends no input, navigation or close command; clicking the picture
does nothing. Forwarding clicks with `Input.dispatchMouseEvent` is possible later.

## What it costs

Nothing while no pane shows it. "Cerrar", the `◫` button again, "back" (`Alt+Left`), a mode
key (`Ctrl+1/2/3`), another session in the pane or a minimized window drops the subscription; the thread notices within 200 ms, sends
`Page.stopScreencast`, closes its socket and ends. The browser itself is left as it was.

## Tests

- `crates/hangar-core/src/browser.rs`: process tree, port from the command line or the port
  file, helpers skipped, the config file.
- `crates/hangar-core/src/pane.rs`: off adds nothing to the environment, on adds the variable
  unless one is set, and `browser_view` is off unless `config.json` says so.
- `crates/hangar-core/src/platform/process.rs`: Windows and Linux command lines, and this
  process reading its own.
- `crates/hangard/tests/e2e.rs`: the real daemon answers for an unknown session and for a
  shell that started no browser.
- `crates/hangar-next/src/browser/tests.rs`: the worker against a fake DevTools server (tab
  list, screencast frame, acknowledgement, bring to front, stop on close, nothing else sent),
  and an ignored test against a real Chromium:
  `HANGAR_TEST_CDP_PORT=<n> cargo test -p hangar-next real_chrome -- --ignored`.
- `crates/hangar-next/src/app/ui_tests_browser.rs`: the header button, tabs, address,
  "Ver la ventana", closing, the Opciones toggle and the empty view's words with the setting
  off and on, through iced's simulator.
