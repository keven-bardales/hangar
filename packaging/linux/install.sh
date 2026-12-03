#!/usr/bin/env bash
# Installs Hangar for the current user from the unpacked Linux tarball, with no root:
# the programs in ~/.local/lib/hangar, links in ~/.local/bin, a menu entry, and hangard as a
# systemd user service started now and at every login. Running it again upgrades in place.
#
#   ./install.sh [--prefix <dir>] [--no-hooks]
#       --prefix    install under <dir> instead of ~/.local
#       --no-hooks  leave the coding agent's settings alone (see "hangar hooks install")
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)

case "${LC_ALL:-${LC_MESSAGES:-${LANG:-}}}" in es*) es=1 ;; *) es=0 ;; esac
# t <english> <spanish>
t() { if [ "$es" = 1 ]; then printf '%s' "$2"; else printf '%s' "$1"; fi; }
say() { echo "hangar: $*"; }
die() { echo "hangar: $*" >&2; exit 1; }
have_systemd() { command -v systemctl >/dev/null && systemctl --user show-environment >/dev/null 2>&1; }

prefix=$HOME/.local hooks=1
while [ $# -gt 0 ]; do
  case $1 in
    --prefix) prefix=${2:?--prefix needs a folder}; shift ;;
    --no-hooks) hooks=0 ;;
    -h|--help) sed -n '2,9p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) die "$(t "unknown option: $1" "opción desconocida: $1")" ;;
  esac
  shift
done

lib=$prefix/lib/hangar
bin=$prefix/bin
apps=$prefix/share/applications
icons=$prefix/share/icons/hicolor
units=${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user
marker='X-Hangar-Package=app.hangar.Hangar'

for program in hangard hangar-next hangar-view hangar hangar-open hangar-session-name; do
  [ -x "$here/lib/$program" ] || die "$(t "missing lib/$program; unpack the whole tarball" "falta lib/$program; descomprimí el archivo completo")"
done

# The artifact window needs WebKitGTK; the rest of Hangar runs without it.
if command -v ldconfig >/dev/null && ! ldconfig -p 2>/dev/null | grep -q 'libwebkit2gtk-4.1\.so\.0'; then
  say "$(t "WebKitGTK 4.1 is missing, so artifact pages will not open in their own window." \
    "falta WebKitGTK 4.1, así que las páginas de artefactos no abren en su propia ventana.")"
  echo "  apt install libwebkit2gtk-4.1-0 | dnf install webkit2gtk4.1 | pacman -S webkit2gtk-4.1"
fi

# Each file is replaced by a rename, so a running hangard keeps its old copy open.
mkdir -p "$lib" "$bin" "$apps" "$icons/scalable/apps" "$icons/512x512/apps"
for program in hangard hangar-next hangar-view hangar hangar-open hangar-session-name; do
  install -m 755 "$here/lib/$program" "$lib/$program.new"
  mv -f "$lib/$program.new" "$lib/$program"
done
# The phone app hangard serves, swapped whole so a phone never loads half of two versions.
if [ -d "$here/lib/phone-web" ]; then
  rm -rf "$lib/phone-web.new"
  cp -R "$here/lib/phone-web" "$lib/phone-web.new"
  rm -rf "$lib/phone-web"
  mv "$lib/phone-web.new" "$lib/phone-web"
fi
install -m 755 "$here/uninstall.sh" "$lib/uninstall.sh"
for doc in README.txt LEEME.txt VERSION; do
  [ -f "$here/$doc" ] && install -m 644 "$here/$doc" "$lib/$doc"
done

# Links only where nothing else lives: another Hangar install may own these names.
for program in hangar hangard hangar-next hangar-open; do
  link=$bin/$program
  if [ -e "$link" ] || [ -L "$link" ]; then
    current=$(readlink -f "$link" 2>/dev/null || true)
    if [ "$current" != "$lib/$program" ]; then
      say "$(t "kept $link, which is not ours ($current)" "dejé $link, que no es nuestro ($current)")"
      continue
    fi
  fi
  ln -sfn "$lib/$program" "$link"
done
case ":$PATH:" in
  *":$bin:"*) ;;
  *) say "$(t "$bin is not on PATH; add it so terminals find the hangar command" \
       "$bin no está en el PATH; agregalo para que las terminales encuentren el comando hangar")" ;;
esac

# The menu entry runs the launcher by its full path: the desktop's PATH may lack ~/.local/bin.
# Quoted as the desktop entry spec asks: \ " ` $ escaped inside the quotes, % doubled for the
# field codes, then every \ doubled again because the Exec value is also a string.
launcher=$lib/hangar-open
bs='\'
launcher=${launcher//"$bs"/"$bs$bs"}
for c in '"' '`' '$'; do launcher=${launcher//"$c"/"$bs$c"}; done
launcher=${launcher//%/%%}
launcher=${launcher//"$bs"/"$bs$bs"}
while IFS= read -r line; do
  case $line in
    Exec=hangar-open*) printf 'Exec="%s"%s\n' "$launcher" "${line#Exec=hangar-open}" ;;
    *) printf '%s\n' "$line" ;;
  esac
done < "$here/share/app.hangar.Hangar.desktop" > "$apps/app.hangar.Hangar.desktop"
install -m 644 "$here/share/app.hangar.Hangar.svg" "$icons/scalable/apps/app.hangar.Hangar.svg"
install -m 644 "$here/share/app.hangar.Hangar.png" "$icons/512x512/apps/app.hangar.Hangar.png"
update-desktop-database "$apps" 2>/dev/null || true
gtk-update-icon-cache -f -t "$icons" 2>/dev/null || true

unit=$units/hangard.service
wrote_unit=0
if [ -f "$unit" ] && ! grep -q "$marker" "$unit"; then
  say "$(t "kept $unit, written by another Hangar install; the launcher starts hangard when needed" \
    "dejé $unit, de otra instalación de Hangar; el lanzador arranca hangard cuando hace falta")"
else
  mkdir -p "$units"
  # Replaced by bash, not sed, which would misread a | or & in the folder.
  service=$(< "$here/share/hangard.service.in")
  # systemd reads % as a specifier, so a literal one is doubled.
  printf '%s\n' "${service//@LIBDIR@/${lib//%/%%}}" > "$unit"
  wrote_unit=1
fi
if [ "$wrote_unit" = 1 ] && have_systemd; then
  systemctl --user daemon-reload || true
  systemctl --user enable hangard.service >/dev/null 2>&1 || \
    say "$(t "could not enable hangard at login; the launcher starts it when needed" \
      "no pude hacer que hangard arranque al iniciar sesión; el lanzador lo arranca cuando hace falta")"
  # Restarting ends the agents running now, so an upgrade leaves that to the person.
  if systemctl --user is-active --quiet hangard.service; then
    say "$(t "hangard keeps running the previous version until: systemctl --user restart hangard (running agents stop; conversations stay)" \
      "hangard sigue con la versión anterior hasta: systemctl --user restart hangard (los agentes que corren se detienen; las conversaciones quedan)")"
  elif ! systemctl --user start hangard.service; then
    say "$(t "hangard did not start; see journalctl --user -u hangard" "hangard no arrancó; mirá journalctl --user -u hangard")"
  fi
fi

if [ "$hooks" = 1 ]; then
  "$lib/hangar" hooks install || \
    say "$(t "could not add the Claude Code hooks; Hangar works, but guesses session states" \
      "no pude agregar los hooks de Claude Code; Hangar funciona igual, pero adivina los estados")"
fi

say "$(t "installed in $lib. Open Hangar from the applications menu, or run hangar-open." \
  "instalado en $lib. Abrí Hangar desde el menú de aplicaciones, o corré hangar-open.")"
say "$(t "to remove it: $lib/uninstall.sh" "para quitarlo: $lib/uninstall.sh")"
