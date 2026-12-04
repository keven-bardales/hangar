#!/usr/bin/env bash
# Removes what install.sh put under the prefix: programs, links, menu entry, icons, the
# hangard user service and the coding agent hooks. Keeps ~/.config/hangar and
# ~/.local/state/hangar, which hold the configuration and every conversation.
#
#   uninstall.sh [--prefix <dir>]
#       --prefix  the folder given to install.sh; by default the install this script sits in
set -euo pipefail

case "${LC_ALL:-${LC_MESSAGES:-${LANG:-}}}" in es*) es=1 ;; *) es=0 ;; esac
t() { if [ "$es" = 1 ]; then printf '%s' "$2"; else printf '%s' "$1"; fi; }
say() { echo "hangar: $*"; }
have_systemd() { command -v systemctl >/dev/null && systemctl --user show-environment >/dev/null 2>&1; }

# install.sh copies this script into <prefix>/lib/hangar, so its own folder names the install.
lib=$(cd "$(dirname "$0")" && pwd)
prefix=$(dirname "$(dirname "$lib")")
if [ "${1:-}" = --prefix ]; then
  prefix=${2:?--prefix needs a folder}
  lib=$prefix/lib/hangar
fi
bin=$prefix/bin
unit=${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user/hangard.service
[ -x "$lib/hangard" ] || { say "$(t "no Hangar installed in $lib" "no hay un Hangar instalado en $lib")"; exit 1; }

"$lib/hangar" hooks remove || true
# Only the unit install.sh wrote; another install's unit and daemon stay.
if [ -f "$unit" ] && grep -q 'X-Hangar-Package=app.hangar.Hangar' "$unit"; then
  if have_systemd; then
    if systemctl --user is-active --quiet hangard.service && ! "$lib/hangard" stop; then
      say "$(t "hangard has running sessions; stopping them (their conversations stay)" \
        "hangard tiene sesiones corriendo; las detengo (sus conversaciones quedan)")"
    fi
    systemctl --user disable --now hangard.service 2>/dev/null || true
  fi
  rm -f "$unit"
  if have_systemd; then systemctl --user daemon-reload; fi
fi
for program in hangar hangard hangar-next hangar-open; do
  if [ "$(readlink -f "$bin/$program" 2>/dev/null || true)" = "$lib/$program" ]; then
    rm -f "$bin/$program"
  fi
done
rm -f "$prefix/share/applications/app.hangar.Hangar.desktop" \
  "$prefix/share/icons/hicolor/scalable/apps/app.hangar.Hangar.svg" \
  "$prefix/share/icons/hicolor/512x512/apps/app.hangar.Hangar.png"
update-desktop-database "$prefix/share/applications" 2>/dev/null || true
rm -rf "$lib"

say "$(t "Hangar was removed. Your settings and sessions stay in ~/.config/hangar and ~/.local/state/hangar." \
  "Hangar quedó desinstalado. Tu configuración y tus sesiones siguen en ~/.config/hangar y ~/.local/state/hangar.")"
