#!/usr/bin/env bash
# The developer's install of Hangar from a worktree, and the move away from the old GTK window.
# People who download Hangar use the release packages instead (docs/install.md).
#
#   packaging/install-daemon.sh [install] [--no-build]
#       Builds hangard, hangar-next, hangar-view and the `hangar` command (hangar-cli), copies
#       them to ~/.local/lib/hangar-next, links hangard and hangar-next into ~/.local/bin, adds
#       Hangar Next to the applications menu and puts hangard.service in the user's systemd
#       folder, disabled. The installed `hangar` and its menu entry stay as they are.
#   packaging/install-daemon.sh switch
#       Points `hangar` at the new command, hides the old GTK window's menu entry and starts
#       hangard now and at every login. Close the old Hangar window first.
#   packaging/install-daemon.sh rollback [--force]
#       Stops hangard, refused while a session is awake unless --force, and puts the previous
#       `hangar` and menu entry back. Both read the same config.json.
#
# Everything lands under $HOME, so no root is needed. Run it from a worktree that is not the one
# the current `hangar` was built in, since building there would replace the running install.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/.." && pwd)

bin=$HOME/.local/bin
lib=$HOME/.local/lib/hangar-next
apps=${XDG_DATA_HOME:-$HOME/.local/share}/applications
icons=${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor
units=${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user
envd=${XDG_CONFIG_HOME:-$HOME/.config}/environment.d
socket=${XDG_STATE_HOME:-$HOME/.local/state}/hangar/hangard.sock

say() { echo "hangar: $*"; }
die() { echo "hangar: $*" >&2; exit 1; }
have_systemd() { command -v systemctl >/dev/null && systemctl --user show-environment >/dev/null 2>&1; }

action=install build=1 force=0
for arg in "$@"; do
  case $arg in
    install|switch|rollback) action=$arg ;;
    --no-build) build=0 ;;
    --force) force=1 ;;
    -h|--help) sed -n '2,18p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) die "opción desconocida: $arg" ;;
  esac
done

# Optional programs hangar-next runs: name, apt package, dnf package, what needs it. They are
# the same list as crates/hangar-core/src/platform/helpers.rs.
helpers='wl-paste wl-clipboard wl-clipboard pegar_imágenes_en_Wayland
xclip xclip xclip pegar_imágenes_en_X11
zenity zenity zenity elegir_archivos_(o_kdialog)
notify-send libnotify-bin libnotify notificaciones_del_escritorio
gdbus libglib2.0-bin glib2 quitar_notificaciones_al_abrir_la_sesión
systemd-inhibit systemd systemd seguir_con_la_tapa_cerrada
xdg-open xdg-utils xdg-utils abrir_carpetas_y_enlaces'

report_helpers() {
  local missing=0 program apt dnf why
  while read -r program apt dnf why; do
    # One file dialog is enough.
    if [ "$program" = zenity ] && command -v kdialog >/dev/null; then continue; fi
    # The clipboard is read with the tool of the session's kind only.
    if [ "$program" = wl-paste ] && [ -z "${WAYLAND_DISPLAY:-}" ]; then continue; fi
    if [ "$program" = xclip ] && [ -n "${WAYLAND_DISPLAY:-}" ]; then continue; fi
    if ! command -v "$program" >/dev/null; then
      [ "$missing" = 0 ] && say "programas opcionales que faltan:"
      missing=1
      echo "  $program, para ${why//_/ }: apt install $apt, o dnf install $dnf"
    fi
  done <<< "$helpers"
  [ "$missing" = 0 ] && say "están todos los programas opcionales (portapapeles, notificaciones...)."
  return 0
}

install_stack() {
  # The current install is a link into some worktree's target/release; never build over it.
  local current
  current=$(readlink -f "$bin/hangar" 2>/dev/null || true)
  if [ "$build" = 1 ] && [ -n "$current" ] && [ "${current#"$root/target/"}" != "$current" ]; then
    die "el hangar instalado es $current, compilado en este worktree; corré esto desde otro"
  fi
  if [ "$build" = 1 ]; then
    (cd "$root" && cargo build --release --locked -p hangard -p hangar-next -p hangar-view \
      -p hangar-cli)
  fi
  local built=$root/target/release
  for program in hangard hangar-next hangar-view hangar-cli; do
    [ -x "$built/$program" ] || die "falta $built/$program; corré sin --no-build"
  done

  mkdir -p "$bin" "$lib" "$apps" "$icons/scalable/apps" "$units"
  # Copies, not links: a later build in the worktree must not change what is running.
  # hangar-view, the artifact viewer, sits beside hangar-next, which looks for it there.
  install -m 755 "$built/hangard" "$built/hangar-next" "$built/hangar-view" "$lib/"
  install -m 755 "$built/hangar-cli" "$lib/hangar"
  ln -sfn "$lib/hangard" "$bin/hangard"
  ln -sfn "$lib/hangar-next" "$bin/hangar-next"
  install -m 644 "$root/crates/hangar-next/brand/logo.svg" \
    "$icons/scalable/apps/dev.keven.HangarNext.svg"
  install -m 644 "$here/linux/dev.keven.HangarNext.desktop" "$apps/dev.keven.HangarNext.desktop"
  install -m 644 "$here/linux/hangard.service" "$units/hangard.service"

  update-desktop-database "$apps" 2>/dev/null || true
  gtk-update-icon-cache -f -t "$icons" 2>/dev/null || true
  if have_systemd; then systemctl --user daemon-reload; fi

  say "instalados hangard y hangar-next en $lib; el hangar actual sigue igual."
  report_helpers
  say "para pasarte: cerrá Hangar y corré $0 switch"
}

switch_stack() {
  [ -x "$lib/hangar" ] || die "primero corré $0 install"
  command -v pgrep >/dev/null || die "falta pgrep (paquete procps) para ver si Hangar está abierto"
  if pgrep -x hangar >/dev/null; then
    die "Hangar está abierto; cerralo primero, porque él y hangard no pueden servir el mismo config.json"
  fi
  have_systemd || die "no hay systemctl --user, así que hangard no puede arrancar al iniciar sesión"

  # What `hangar` was before, kept once, so rollback puts back the real previous install.
  if [ ! -e "$lib/previous-hangar" ] && [ -L "$bin/hangar" ]; then
    readlink "$bin/hangar" > "$lib/previous-hangar"
  fi
  if [ ! -e "$lib/previous.desktop" ] && [ -f "$apps/dev.keven.Hangar.desktop" ]; then
    cp "$apps/dev.keven.Hangar.desktop" "$lib/previous.desktop"
  fi
  ln -sfn "$lib/hangar" "$bin/hangar"
  # `hangar` is now the command, not the GTK window, so the old menu entry would open nothing;
  # it was saved above for rollback.
  rm -f "$apps/dev.keven.Hangar.desktop"
  update-desktop-database "$apps" 2>/dev/null || true

  systemctl --user daemon-reload
  systemctl --user enable --now hangard.service
  for _ in $(seq 1 30); do
    [ -S "$socket" ] && break
    sleep 0.5
  done
  if [ -S "$socket" ]; then
    say "hangard corre y arranca en cada inicio de sesión. Abrí Hangar Next o Hangar."
  else
    systemctl --user --no-pager status hangard.service || true
    die "hangard no abrió $socket en 15 segundos; mirá journalctl --user -u hangard"
  fi
}

rollback_stack() {
  if have_systemd && systemctl --user is-active --quiet hangard.service; then
    if [ "$force" = 0 ] && ! "$lib/hangard" stop; then
      die "hangard no se detiene con sesiones despiertas; corré con --force para terminarlas"
    fi
  fi
  if have_systemd; then
    systemctl --user disable --now hangard.service 2>/dev/null || true
  fi
  if [ -s "$lib/previous-hangar" ]; then
    ln -sfn "$(cat "$lib/previous-hangar")" "$bin/hangar"
    rm -f "$lib/previous-hangar"
  fi
  if [ -f "$lib/previous.desktop" ]; then
    mv "$lib/previous.desktop" "$apps/dev.keven.Hangar.desktop"
  fi
  rm -f "$envd/hangar-daemon.conf"
  update-desktop-database "$apps" 2>/dev/null || true
  say "de vuelta al Hangar anterior: $(readlink "$bin/hangar" 2>/dev/null || echo "$bin/hangar")"
}

case $action in
  install) install_stack ;;
  switch) switch_stack ;;
  rollback) rollback_stack ;;
esac
