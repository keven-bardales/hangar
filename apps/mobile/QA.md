# Manual QA checklist for the phone app

Run it on a real phone against a Hangar that has the new pairing API and serves
`phone-web/`. Mark each item, and note the phone, the browser and what went wrong.

Without that Hangar, every item except pairing by QR can be tried against the mock:
`npm run export:web && npm run mock`, then open `http://<computer>:4478/#pair=123456` on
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
- [ ] After a Hangar upgrade, reopening the app shows the new version, at once or the time after,
      without clearing data.
- [ ] After an hour without using it, the installed app shows its last list in about a second, even
      while Tailscale reconnects. A spinner shows until it draws, never an empty screen.

## Sessions

- [ ] The list shows each session's title, what it is doing, project and branch, state colour,
      pull request and age, in the same groups as the computer.
- [ ] The title opens the views with their counts, saved ones included, and each filters.
- [ ] The four lights count every session once; tapping one filters, tapping it again clears.
- [ ] A session with a numbered question shows its answers; one tap answers it and the card
      changes state. If it was answered on the computer first, the phone says it changed.
- [ ] Search filters by title, project and branch.
- [ ] The ⋯ button: open, terminal, code, changes, pause and resume, read and unread, wake (on a
      sleeping session), rename (and back to the automatic name), close (asks twice).
- [ ] A session asking which Claude account to use shows "choose account"; the bar's button
      takes the suggested account in all of them.
- [ ] "Mi escritorio" shows the same sessions, headings and order as the computer's list; changing
      a filter there changes it here within a second.
- [ ] A session that starts needing you shows within a second, with nothing touched.
- [ ] With the app in the background for five minutes, coming back updates it in seconds.
- [ ] With the computer asleep, the list says it does not answer; waking it clears that by itself.
- [ ] Pull down to refresh.
- [ ] Light and dark mode follow the phone's setting.

## "Mi computadora"

- [ ] It is the first row. The first tap asks what he needs; an example fills the box, "Empezar"
      opens the session with that message sent. Afterwards the row opens the conversation.
- [ ] Asking for a file ends with a row that has its name and size. On an iPhone a tap opens the
      share sheet, and WhatsApp receives the file with its name; on a computer it downloads.
- [ ] A large file that takes a while says to tap again, and that tap opens the sheet.
- [ ] Asking for `.env` or a key: the agent may name it, and no row offers it.
- [ ] Closing the session on the computer brings back the first row's question.

## Controlling the agent

- [ ] While an agent works and the box is empty, the send button is a stop button.
- [ ] ⋯ and ＋ both open "Controlar al agente"; the current model and permission mode are right.
- [ ] Choosing a model or an effort shows the command in the conversation.
- [ ] Choosing a permission mode lights it, and the terminal says the same.
- [ ] With a question on the terminal, the modes are replaced by a sentence and nothing is pressed.
- [ ] "Bifurcar" opens a session with the same conversation; an account opens an empty one in the
      same folder.

## Conversation

- [ ] Opening a session starts at the first line of the last message. Leaving half way through an
      older one and coming back opens there.
- [ ] On an iPhone, installed and in Safari: nothing is cut at the bottom, no empty band under
      the message box, and the message box sits right above the keyboard.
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
- [ ] The microphone opens a bar that says it listens. "Listo" leaves the words in the box after
      what was there, and the × leaves the box as it was. Try it in Safari and in the app on the
      home screen, which sends the recording to the computer.
- [ ] With the microphone blocked, the app says so.
- [ ] A `hangar` block shows drawn: options, figures, a chart (a tap says its values), steps.
- [ ] At the end, the cards of the captures and of the pull request open their tabs.
- [ ] The app opened again shows the last list at once; a conversation read before opens at once.
- [ ] With a desktop keyboard, Ctrl+Enter or Cmd+Enter sends.
- [ ] When the session shows a prompt in its terminal, the conversation says so and shows the
      keys row (Enter, Esc, arrows, Tab, Shift+Tab, Ctrl+C, space); each key reaches the
      session.
- [ ] The account question shows one button per account; the suggested one is highlighted.
- [ ] The links row opens the pull request and the session's links.

## Changes, evidence and details

- [ ] Cambios shows the pull request's checks and each file with its added and removed lines.
- [ ] Two comments on different lines arrive as one message, with file, line and code.
- [ ] A file marked as seen stays so after leaving, and stops being so when it changes.
- [ ] "Integrar" asks first and sends the agent a message; nothing is merged by the phone.
- [ ] Evidencia shows the session's screenshots; a video plays in place on an iPhone, with
      sound and the time bar; swiping moves between them.
- [ ] "Pedir un cambio sobre esta" goes to the chat with the picture's name in the box.

## Turned sideways

- [ ] The list and the last conversation show side by side, with nothing under the camera on
      either side and no wide empty margin on the other.
- [ ] Full screen, each icon of the strip opens its page beside the chat, and a second tap
      closes it. Turning the phone upright keeps the conversation and the draft.
- [ ] Writing hides the list and the strip, and the message box stays above the keyboard.

## Terminal

- [ ] Shows the terminal with its colours and its cursor, live, and follows new output while at
      the end; scrolling up stops following.
- [ ] "más líneas" adds 200 lines each time, up to 600.
- [ ] Wrap and text size change and are remembered.
- [ ] The keys row reaches the session.
- [ ] A sleeping session says so and offers to wake it.
- [ ] Without Face ID on, there is no text box and a line leads to Settings.
- [ ] With it on: the box sends a line with Enter or without it, and Ctrl+C stops a command.
- [ ] ⋯, "Abrir una terminal en esta carpeta" opens an empty terminal there, and its lines wrap
      at the width of the phone, also after turning it.
- [ ] The same terminal open on the computer keeps the computer's width.

## Face ID

- [ ] Settings, "Pedir Face ID para abrir Hangar", asks for Face ID once and stays on.
- [ ] Closing the app and opening it asks for Face ID, and nothing of Hangar shows before.
- [ ] Coming back within 5 minutes does not ask; after 5 minutes it does, and the same screen is
      there once unlocked.
- [ ] Cancelling Face ID leaves "Desbloquear", which asks again.
- [ ] A notice tapped with Hangar locked opens its session after Face ID.
- [ ] On the lock screen after a failure, "Desconectar este teléfono" goes back to pairing.
- [ ] On an address without https, Settings says why it cannot be turned on.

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
- [ ] "marcar leídas" and "limpiar" apply within a second; the bell's badge follows.
- [ ] New: writing the request suggests a branch name; "Empezar" creates it, opens its session
      and the request arrives as its first message.
- [ ] New, on an existing branch and in a free chat, new or existing, opens and goes to it.

## Alerts

- [ ] With the app open on another screen, a session turning to "needs you" vibrates (Android)
      and beeps; the conversation being read does not alert for itself.
- [ ] On the web with the page in the background and notifications allowed, a system
      notification appears and tapping it brings the app forward.
- [ ] The installed app's icon shows the count of sessions that need you or are unread
      (Android Chrome, and iPhone 16.4 or later once installed).
- [ ] Turning alerts off in Settings stops the vibration and the beep.
- [ ] Settings in Safari on an iPhone, not installed, says to add the app to the home screen.
      Installed, the switch asks for permission once and stays on after closing the app.
- [ ] "Mandar un aviso de prueba" arrives within seconds with the app closed and the phone locked.
- [ ] A session that asks for you, with the app closed, notifies in about 10 seconds; a tap opens
      that session. Opening it on the computer within 8 seconds sends nothing.
- [ ] With "También cuando un agente termina" off, a session that finishes does not notify.
- [ ] Disconnecting the phone from the computer stops its notices.

## Known gaps, the next steps

- **Push in the native builds.** Notices with the app closed exist in the web app; the native
  builds would need Expo's push service.
- **Keyboard shortcuts.** The embedded page's shortcuts for a laptop are not rebuilt in the app.
- **QR scan on the web.** The browser build pairs from the QR opened by the phone's camera
  app; it has no scanner of its own.
