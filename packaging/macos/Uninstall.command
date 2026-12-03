#!/bin/bash
# Removes what Install.command added: Hangar.app, the hangard launchd agent, the `hangar` link
# and the coding agent hooks. Keeps the configuration and every conversation.
set -euo pipefail

case "$(defaults read -g AppleLocale 2>/dev/null || echo "${LANG:-}")" in es*) es=1 ;; *) es=0 ;; esac
t() { if [ "$es" = 1 ]; then printf '%s' "$2"; else printf '%s' "$1"; fi; }
say() { echo "hangar: $*"; }

label=app.hangar.hangard
uid=$(id -u)
record=$HOME/.local/state/hangar/macos-app
# Only a Hangar.app this package built: another app may have the same name.
ours() {
  case $1 in /*.app) ;; *) return 1 ;; esac
  [ -x "$1/Contents/MacOS/hangard" ] && [ "$(/usr/libexec/PlistBuddy \
    -c 'Print :CFBundleIdentifier' "$1/Contents/Info.plist" 2>/dev/null)" = app.hangar.Hangar ]
}
app=""
# The folder Install.command recorded, else the two it may have chosen.
for candidate in "$(cat "$record" 2>/dev/null || true)" /Applications/Hangar.app \
  "$HOME/Applications/Hangar.app"; do
  if ours "$candidate"; then app=$candidate; break; fi
done
[ -n "$app" ] || { say "$(t "no Hangar.app installed" "no hay un Hangar.app instalado")"; exit 1; }
bin=$app/Contents/MacOS

"$bin/hangar" hooks remove || true
if launchctl print "gui/$uid/$label" >/dev/null 2>&1; then
  "$bin/hangard" stop --force || true
  launchctl bootout "gui/$uid/$label" 2>/dev/null || true
fi
rm -f "$HOME/Library/LaunchAgents/$label.plist"
if [ "$(readlink "$HOME/.local/bin/hangar" 2>/dev/null || true)" = "$bin/hangar" ]; then
  rm -f "$HOME/.local/bin/hangar"
fi
rm -rf "$app"
rm -f "$record"

say "$(t "Hangar was removed. Your settings and sessions stay in ~/Library/Application Support/hangar and ~/.local/state/hangar." \
  "Hangar quedó desinstalado. Tu configuración y tus sesiones siguen en ~/Library/Application Support/hangar y ~/.local/state/hangar.")"
