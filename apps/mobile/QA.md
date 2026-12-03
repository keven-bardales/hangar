# Manual QA checklist for the phone app

Run it on a real phone against a Hangar that has the new pairing API and serves
`phone-web/`. Mark each item, and note the phone, the browser and what went wrong.

Without that Hangar, every item except pairing by QR can be tried against the mock:
`npx expo export -p web && npm run mock`, then open `http://<computer>:4478/#pair=123456` on
the phone (the mock listens on 127.0.0.1; change `start()` in `mock/server.js` to `0.0.0.0` for
a phone on the network).

## Pairing and servers

- [ ] Scanning Hangar's QR with the phone camera opens the app and pairs it; the address bar
      no longer shows `#pair=`.
- [ ] The same QR scanned a second time says the code was already used (410).
- [ ] A wrong code typed by hand says the code is wrong (401); many wrong tries say to wait (429).
- [ ] An old link with `?t=<token>` still opens the list.
- [ ] Settings lists this phone as "este dispositivo" with a recent "last seen".
- [ ] Settings, add a server: pairing a second computer, then switching between both, shows
      each one's sessions.
- [ ] Disconnecting this device from Settings returns to pairing; the computer no longer
      lists it.
- [ ] Disconnecting the phone from the computer's side sends the app back to pairing on its
      next call, with a note saying so.

## Install as an app

- [ ] Android Chrome offers "Install app"; iPhone Safari, Share, "Add to Home Screen". The
      installed app opens full screen with the Hangar icon.
- [ ] With Hangar stopped, the installed app still opens its shell and shows it cannot reach
      Hangar, instead of a browser error page.
- [ ] After a Hangar upgrade, reopening the app shows the new version without clearing data.

## Sessions

- [ ] The list shows each session's title, project and branch, state colour, pull request and
      age; sessions that need you come first in the "attention" chip.
- [ ] Each chip filters and its count matches; saved views from the desktop appear as chips.
- [ ] Search filters by title, project and branch.
- [ ] The ⋯ button: open, terminal, code, changes, pause and resume, read and unread, wake (on a
      sleeping session), rename (and back to the automatic name), close (asks twice).
- [ ] A session asking which Claude account to use shows "choose account"; the bar's button
      takes the suggested account in all of them.
- [ ] Pull down to refresh.
- [ ] Light and dark mode follow the phone's setting.

## Conversation

- [ ] Opening a session shows its last messages and stays at the end.
- [ ] A new agent message scrolls to its first line, not its last.
- [ ] Markdown: headings, bold, lists, tables, quotes, links, fenced code with copy and wrap,
      and the closing "📍 Estado" lines in a card.
- [ ] Tapping a file name in inline code opens the file, at its line when it has one.
- [ ] Pictures an agent names show as thumbnails and open full size.
- [ ] Tool calls and thinking are folded; tapping shows input and result. Runs of tool-only
      turns fold into one "agent steps" line.
- [ ] "Ver más atrás" loads older messages, up to 400 turns.
- [ ] Sending shows "enviando…", then "enviado", then the message joins the conversation.
      With the network off, it turns red and a tap retries it.
- [ ] Sending to a sleeping session wakes it and says so.
- [ ] The draft survives leaving the conversation and coming back.
- [ ] Attach: a photo from the library and one from the camera arrive shrunk (about 1600 px);
      any file under 9 MB arrives; a bigger one is refused with a message.
- [ ] Attach, command or skill: the list filters and picking one writes `/name ` in the box.
- [ ] On the web in Chrome, the microphone button dictates into the box.
- [ ] With a desktop keyboard, Ctrl+Enter or Cmd+Enter sends.
- [ ] When the session shows a prompt in its terminal, the conversation says so and shows the
      keys row (Enter, Esc, arrows, Tab, Shift+Tab, Ctrl+C, space); each key reaches the
      session.
- [ ] The account question shows one button per account; the suggested one is highlighted.
- [ ] The links row opens the pull request and the session's links.

## Terminal

- [ ] Shows the last 120 lines and follows new output while at the end; scrolling up stops
      following.
- [ ] "más líneas" adds 140 lines each time, up to 400.
- [ ] Wrap and text size change and are remembered.
- [ ] The keys row reaches the session.
- [ ] A sleeping session and a window that has not drawn yet each say so.

## Code

- [ ] Files: the breadcrumb navigates folders; changed files carry their git mark; `.env` and
      other secret files are greyed out and do not open.
- [ ] Search lists matching file names, then matching lines; a line opens the file there.
- [ ] Changes: the files the branch changed; each opens its diff with added and removed lines
      coloured. An untracked file shows its whole content as added.
- [ ] Commits: the branch's commits; one opens its files, and each file its diff in that commit.
- [ ] File view: colours, line numbers, wrap and size remembered, copy; a file over 4000 lines
      shows the first 4000 and says so.
- [ ] Tapping a type or function name lists where it is defined; a definition opens there.
- [ ] Find in file: counts matches and the arrows move between them.
- [ ] Edit appears only on a whole, writable file. Find and replace all, save, and the file on
      the computer changes.
- [ ] Changing the file on the computer, then saving from the phone, says the file changed on
      disk and keeps the phone's text.
- [ ] Leaving with unsaved changes asks; a second tap leaves.

## Notices and new sessions

- [ ] Notices lists the last notifications, newest first; tapping one opens its session.
- [ ] "marcar leídas" and "limpiar" apply within a second; the tab badge follows.
- [ ] New, worktrees: grouped by repository; tapping one opens its session and the app goes
      to it.
- [ ] New, branch: typing a branch name and tapping a repository creates the worktree and
      opens its session.
- [ ] New, chat: a new chat by name, or an existing one, opens.

## Alerts

- [ ] With the app open on another screen, a session turning to "needs you" vibrates (Android)
      and beeps; the conversation being read does not alert for itself.
- [ ] On the web with the page in the background and notifications allowed, a system
      notification appears and tapping it brings the app forward.
- [ ] The installed app's icon shows the count of sessions that need you or are unread
      (Android Chrome, and iPhone 16.4 or later once installed).
- [ ] Turning alerts off in Settings stops all of them.

## Known gaps, the next steps

- **Push while the app is closed.** Alerts work only while the app is open, or a browser tab
  holds it. Real push needs the native builds (EAS) with Expo's push service, or Web Push with
  a VAPID key, and Hangar sending to the paired devices.
- **Wide screens.** The desktop page's two-pane layout and keyboard shortcuts on a tablet or
  laptop are not rebuilt; the app is one column at any width.
- **QR scan on the web.** The browser build pairs from the QR opened by the phone's camera
  app; it has no scanner of its own.
