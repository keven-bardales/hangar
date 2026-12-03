#!/usr/bin/env bash
# Packs the four product programs, already built, into the two Linux downloads:
#   Hangar-linux-x86_64-<version>.tar.gz   unpack and run install.sh; no root, any distribution
#   hangar_<version>_amd64.deb             apt install ./hangar_*.deb on Debian and Ubuntu
#
#   packaging/linux/package.sh <folder with hangard, hangar-next, hangar-view, hangar-cli> \
#       <version> <output folder>
#
# Runs on Debian or Ubuntu: the .deb's dependencies come from dpkg-shlibdeps.
set -euo pipefail

built=${1:?usage: package.sh <built folder> <version> <output folder>}
version=${2:?usage: package.sh <built folder> <version> <output folder>}
out=${3:?usage: package.sh <built folder> <version> <output folder>}
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
brand=$root/crates/hangar-next/brand
mkdir -p "$out"
out=$(cd "$out" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

for program in hangard hangar-next hangar-view hangar-cli; do
  [ -x "$built/$program" ] || { echo "missing $built/$program" >&2; exit 1; }
done

# The programs under the names they are installed with: hangar-cli is the `hangar` command.
stage_programs() {
  local dest=$1
  mkdir -p "$dest"
  install -m 755 "$built/hangard" "$built/hangar-next" "$built/hangar-view" "$dest/"
  install -m 755 "$built/hangar-cli" "$dest/hangar"
  install -m 755 "$root/packaging/unix/hangar-open" "$dest/hangar-open"
  # The hook that names sessions: `hangar hooks install` writes its full path, found beside
  # the `hangar` it calls, so a hook never runs whatever else is on PATH under that name.
  install -m 755 "$root/scripts/hangar-session-name" "$dest/hangar-session-name"
  # The phone app, served by hangard from the folder beside it (docs/phone.md).
  "$root/packaging/phone-web.sh" "$dest"
}

# The tarball.
name=Hangar-linux-x86_64-$version
tree=$work/$name
stage_programs "$tree/lib"
mkdir -p "$tree/share"
install -m 644 "$here/app.hangar.Hangar.desktop" "$here/hangard.service.in" "$tree/share/"
install -m 644 "$brand/logo.svg" "$tree/share/app.hangar.Hangar.svg"
install -m 644 "$brand/png/logo-512.png" "$tree/share/app.hangar.Hangar.png"
install -m 755 "$here/install.sh" "$here/uninstall.sh" "$tree/"
install -m 644 "$here/README.txt" "$here/LEEME.txt" "$tree/"
printf '%s\n' "$version" > "$tree/VERSION"
tar -C "$work" -czf "$out/$name.tar.gz" "$name"

# The .deb: programs in /usr/lib/hangar, which hangar-next needs to find hangar-view beside it.
deb=$work/deb
stage_programs "$deb/usr/lib/hangar"
mkdir -p "$deb/usr/bin" "$deb/usr/share/applications" "$deb/usr/lib/systemd/user" \
  "$deb/usr/share/icons/hicolor/scalable/apps" "$deb/usr/share/icons/hicolor/512x512/apps" \
  "$deb/usr/share/doc/hangar" "$deb/DEBIAN"
for program in hangar hangard hangar-next hangar-open; do
  ln -s "../lib/hangar/$program" "$deb/usr/bin/$program"
done
install -m 644 "$here/app.hangar.Hangar.desktop" "$deb/usr/share/applications/"
install -m 644 "$brand/logo.svg" "$deb/usr/share/icons/hicolor/scalable/apps/app.hangar.Hangar.svg"
install -m 644 "$brand/png/logo-512.png" \
  "$deb/usr/share/icons/hicolor/512x512/apps/app.hangar.Hangar.png"
sed 's|@LIBDIR@|/usr/lib/hangar|g' "$here/hangard.service.in" \
  > "$deb/usr/lib/systemd/user/hangard.service"
install -m 644 "$here/README.txt" "$here/LEEME.txt" "$deb/usr/share/doc/hangar/"
install -m 755 "$here/deb/postinst" "$here/deb/prerm" "$deb/DEBIAN/"

# The libraries the programs link, WebKitGTK among them, as package names.
depends=""
shlibs=$work/shlibs
mkdir -p "$shlibs/debian"
printf 'Source: hangar\n\nPackage: hangar\nArchitecture: any\n' > "$shlibs/debian/control"
if found=$(cd "$shlibs" && dpkg-shlibdeps -O "$deb/usr/lib/hangar/hangard" \
  "$deb/usr/lib/hangar/hangar-next" "$deb/usr/lib/hangar/hangar-view" \
  "$deb/usr/lib/hangar/hangar" 2>/dev/null); then
  depends=${found#shlibs:Depends=}
fi
if [ -z "$depends" ]; then
  depends="libc6 (>= 2.35), libgcc-s1, libgtk-3-0, libwebkit2gtk-4.1-0, libfontconfig1"
fi
# Loaded with dlopen, so dpkg-shlibdeps cannot see them: the keyboard map, and the display
# and graphics libraries, one of each kind.
depends="$depends, libxkbcommon0"
size=$(du -sk "$deb/usr" | cut -f1)
cat > "$deb/DEBIAN/control" <<EOF
Package: hangar
Version: $version
Architecture: amd64
Maintainer: Hangar <noreply@hangar.invalid>
Installed-Size: $size
Depends: $depends
Recommends: libwayland-client0 | libx11-xcb1, libvulkan1 | libgl1, git, xdg-utils
Suggests: libnotify-bin, wl-clipboard | xclip, zenity
Section: devel
Priority: optional
Description: Run several coding agent sessions side by side
 Hangar shows each coding agent session in its folder or git worktree, with
 which one is working, which finished and which needs you. A user daemon,
 hangard, owns the terminals, so sessions outlive the window.
EOF
dpkg-deb --root-owner-group --build "$deb" "$out/hangar_${version}_amd64.deb" >/dev/null

ls -l "$out"
