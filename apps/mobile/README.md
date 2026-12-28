# Hangar phone app

The phone client of Hangar: read every session's conversation, answer the agents, send photos
and files, press the keys a terminal prompt needs, browse and edit the worktree, read diffs and
commits, and start new sessions, from a phone on the same network as the computer that runs
Hangar.

It is an [Expo](https://docs.expo.dev) app (SDK 58, `expo-router`, TypeScript). Today it ships
as a web build that Hangar serves itself, which a phone can install as an app from the
browser. The same code builds as a native iOS and Android app with EAS later; see
[Native builds](#native-builds).

## How it reaches Hangar

Hangar's daemon, `hangard`, serves this app from the `phone-web/` folder next to its own
program, and answers the app's calls under `/api/` on the same address. Every call carries the
device's token in the `X-Hangar-Token` header; the API is described in `docs/phone.md` at the
root of the repository.

A phone gets its token by pairing:

1. On the computer, the Hangar window shows a QR code. It encodes
   `http://<computer>:4477/#pair=<code>`, where the code is good for one use and a few minutes.
2. Scanning it with the phone's camera opens the app, which reads `#pair=` from its own
   address, sends `POST /api/pair` with the code and a name for the device, and keeps the
   token it gets back. The code is removed from the address bar at once.
3. The native app scans the same QR from its pairing screen instead.

The pairing screen also takes the address and the code typed by hand, or a whole pairing link
pasted into the address box. Links from older Hangar versions, `?t=<token>`, still work.

The app remembers several computers. **Settings** lists them, switches between them, pairs a
new one, lists the devices paired with the current one, and disconnects any of them. When
Hangar answers `401`, the device was disconnected from the computer: the app forgets that
computer and goes back to pairing.

Tokens are kept with `expo-secure-store` on iOS and Android and in `localStorage` on the web,
behind `src/platform/storage.ts`.

## Layout

| Path                 | What it holds                                                          |
| -------------------- | ---------------------------------------------------------------------- |
| `src/app/`           | The screens, one file per route (`expo-router`)                        |
| `src/app/(main)/`    | The list and what opens from it: notices, new session, settings        |
| `src/components/`    | Shared views: buttons, rows, the markdown renderer, a message          |
| `src/state/`         | The paired server, the live session list, the layout, the bottom sheet |
| `src/lib/`           | Logic with no React in it, unit tested: API client, pairing, filters    |
| `src/platform/`      | What differs between web and native: storage, alerts, files, dictation |
| `public/`            | The page shell, web manifest, service worker and icons of the web build |
| `mock/`              | A fake Hangar with sample data, for development and manual checks      |

All user-facing text is in `src/lib/i18n.ts`, in Spanish and English; the app follows the
device language and falls back to Spanish. Colours come from
`crates/hangar-next/brand/tokens.toml` through `src/lib/theme.ts`, in a dark and a light
palette that follow the system.

## Development

Install once, with Node 24:

```sh
cd apps/mobile
npm ci
```

Run the app in a browser against the mock Hangar:

```sh
npm run dev:mock
```

It starts the mock on `http://127.0.0.1:4478` and Expo's dev server for the web, with the
pairing screen already filled in (address and code `123456`); press **Conectar**. The mock
holds four sessions in different states, a conversation with a table, code and a picture,
a worktree with a secret file, a branch diff, two commits and notices.

To try the web build the way Hangar serves it:

```sh
npm run export:web
npm run mock
```

then open `http://127.0.0.1:4478/#pair=123456`.

### Against a real Hangar

`hangard` sends no CORS headers, so a page served by Expo's dev server on another port cannot
call it. Either try the export through Hangar itself (copy `dist/` to `phone-web/` beside
`hangard` and open Hangar's address), or use the native app from Expo Go, which has no such
limit:

```sh
npx expo start
```

and scan the QR code Expo prints with Expo Go. The pairing screen's **Escanear el código QR** then scans
Hangar's own QR code.

### Checks

```sh
npx tsc --noEmit
npx eslint .
npx jest --maxWorkers=2
npm run export:web
```

The `Phone app` workflow (`.github/workflows/mobile.yml`) runs the same on every pull request
that touches `apps/mobile`. The release workflow exports the web build once and every package
carries it as `phone-web/` beside `hangard`.

## Native builds

`app.json` already has the identifiers (`app.hangar.mobile` on both platforms), the camera
and photo permission texts, and the plugins. Code that only works in a browser sits behind a
platform check or in a `.web.ts` file. To build:

```sh
npx eas build --platform ios
npx eas build --platform android
```

This needs an Expo account and, for iOS, an Apple developer account; neither is set up yet.
The web app gets notices while it is closed (`src/platform/push.web.ts`, `public/sw.js`); the
native builds alert only while open, and would need Expo's push service.
