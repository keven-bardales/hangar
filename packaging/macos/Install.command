#!/bin/bash
# Installs Hangar for the current user from the opened disk image, with no administrator
# password: Hangar.app in /Applications (or ~/Applications when that is not writable), hangard
# as a launchd agent started now and at every login, and the `hangar` command in ~/.local/bin.
# Running it again upgrades in place.
#
#   Install.command [--no-hooks]
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)

case "$(defaults read -g AppleLocale 2>/dev/null || echo "${LANG:-}")" in es*) es=1 ;; *) es=0 ;; esac
t() { if [ "$es" = 1 ]; then printf '%s' "$2"; else printf '%s' "$1"; fi; }
say() { echo "hangar: $*"; }
die() { echo "hangar: $*" >&2; exit 1; }

hooks=1
[ "${1:-}" = --no-hooks ] && hooks=0
[ -d "$here/Hangar.app" ] || die "$(t "Hangar.app is not beside this script" "Hangar.app no está al lado de este script")"

apps=/Applications
[ -w "$apps" ] || apps=$HOME/Applications
mkdir -p "$apps"
app=$apps/Hangar.app
label=app.hangar.hangard
agent=$HOME/Library/LaunchAgents/$label.plist
uid=$(id -u)

# The running daemon keeps its old files open, so the app can be replaced under it.
rm -rf "$app.new"
ditto "$here/Hangar.app" "$app.new"
rm -rf "$app"
mv "$app.new" "$app"
# The person chose to install it; without this, Gatekeeper asks again for every program inside.
xattr -dr com.apple.quarantine "$app" 2>/dev/null || true
say "$(t "copied Hangar.app to $apps" "copié Hangar.app a $apps")"

mkdir -p "$HOME/.local/bin" "$HOME/.local/state/hangar" "$HOME/Library/LaunchAgents"
link=$HOME/.local/bin/hangar
current=$(readlink "$link" 2>/dev/null || true)
if [ -e "$link" ] && [ "$current" != "$app/Contents/MacOS/hangar" ]; then
  say "$(t "kept $link, which is not ours" "dejé $link, que no es nuestro")"
else
  ln -sfn "$app/Contents/MacOS/hangar" "$link"
fi
case ":$PATH:" in
  *":$HOME/.local/bin:"*) ;;
  *) say "$(t "add ~/.local/bin to PATH (for example in ~/.zprofile) so terminals and agents find hangar" \
       "agregá ~/.local/bin al PATH (por ejemplo en ~/.zprofile) para que las terminales y los agentes encuentren hangar")" ;;
esac

# Uninstall.command removes the app recorded here and nothing else named Hangar.app.
printf '%s\n' "$app" > "$HOME/.local/state/hangar/macos-app"

# Filled in with plutil, which escapes for XML whatever the folders hold. The daemon's path is
# also part of a zsh command line, so it is single-quoted for zsh first.
daemon=$app/Contents/MacOS/hangard
sq="'\\''"
log=$HOME/.local/state/hangar/hangard-launchd.log
cp "$here/Hangar.app/Contents/Resources/$label.plist.in" "$agent.new"
plutil -replace ProgramArguments.2 -string "exec '${daemon//\'/$sq}'" "$agent.new"
plutil -replace WorkingDirectory -string "$HOME" "$agent.new"
plutil -replace StandardOutPath -string "$log" "$agent.new"
plutil -replace StandardErrorPath -string "$log" "$agent.new"
plutil -lint -s "$agent.new"
mv -f "$agent.new" "$agent"
if launchctl print "gui/$uid/$label" >/dev/null 2>&1; then
  # Restarting ends the agents running now, so an upgrade leaves that to the person.
  say "$(t "hangard keeps running the previous version until: launchctl kickstart -k gui/$uid/$label" \
    "hangard sigue con la versión anterior hasta: launchctl kickstart -k gui/$uid/$label")"
else
  launchctl bootstrap "gui/$uid" "$agent" || \
    say "$(t "hangard did not start; see ~/.local/state/hangar/hangard-launchd.log" \
      "hangard no arrancó; mirá ~/.local/state/hangar/hangard-launchd.log")"
fi

if [ "$hooks" = 1 ]; then
  "$app/Contents/MacOS/hangar" hooks install || \
    say "$(t "could not add the Claude Code hooks; Hangar works, but guesses session states" \
      "no pude agregar los hooks de Claude Code; Hangar funciona igual, pero adivina los estados")"
fi

say "$(t "Hangar is installed. Opening it now; later, find it in Launchpad or Applications." \
  "Hangar quedó instalado. Lo abro ahora; después lo encontrás en Launchpad o en Aplicaciones.")"
open "$app"
