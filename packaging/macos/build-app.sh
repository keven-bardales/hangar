#!/usr/bin/env bash
# Wraps the four product programs, already built for this Mac, into Hangar.app and puts it in
# a disk image with its installer:
#   Hangar-macos-arm64-<version>.dmg   Hangar.app, Install.command, Uninstall.command, README
#
#   packaging/macos/build-app.sh <folder with hangard, hangar-next, hangar-view, hangar-cli> \
#       <version> <output folder>
#
# Runs on macOS: it needs sips, iconutil, codesign and hdiutil. The app is signed ad hoc only,
# which Apple Silicon requires to run it at all; Gatekeeper still warns on the first open.
set -euo pipefail

built=${1:?usage: build-app.sh <built folder> <version> <output folder>}
version=${2:?usage: build-app.sh <built folder> <version> <output folder>}
out=${3:?usage: build-app.sh <built folder> <version> <output folder>}
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
mkdir -p "$out"
out=$(cd "$out" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

for program in hangard hangar-next hangar-view hangar-cli; do
  [ -x "$built/$program" ] || { echo "missing $built/$program" >&2; exit 1; }
done

image=$work/Hangar
app=$image/Hangar.app
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
# hangar-next finds hangar-view beside itself; hangar-open is the program Finder starts.
install -m 755 "$built/hangard" "$built/hangar-next" "$built/hangar-view" "$app/Contents/MacOS/"
install -m 755 "$built/hangar-cli" "$app/Contents/MacOS/hangar"
install -m 755 "$root/packaging/unix/hangar-open" "$app/Contents/MacOS/hangar-open"
# macOS reads only the numbers: 0.1.0 of 0.1.0+abc1234.
sed "s|@SHORT@|${version%%[+-]*}|g" "$here/Info.plist.in" > "$app/Contents/Info.plist"
install -m 644 "$here/app.hangar.hangard.plist.in" "$app/Contents/Resources/"
# The hook that names sessions, in Resources because codesign accepts only programs in MacOS;
# `hangar hooks install` finds it there and writes its full path into the hook.
install -m 755 "$root/scripts/hangar-session-name" "$app/Contents/Resources/"
# The phone app hangard serves from the folder beside it (docs/phone.md). It lives in
# Resources, since codesign takes only programs in MacOS, and a link beside hangard points there.
"$root/packaging/phone-web.sh" "$app/Contents/Resources"
if [ -d "$app/Contents/Resources/phone-web" ]; then
  ln -s ../Resources/phone-web "$app/Contents/MacOS/phone-web"
fi
# A copy inside the app, for when the disk image is long gone.
install -m 755 "$here/Uninstall.command" "$app/Contents/Resources/"

# The icon, from the 512-pixel logo; the 1024-pixel slot is left out rather than upscaled.
icons=$work/Hangar.iconset
mkdir -p "$icons"
logo=$root/crates/hangar-next/brand/png/logo-512.png
for size in 16 32 128 256 512; do
  sips -z "$size" "$size" "$logo" --out "$icons/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  if [ "$double" -le 512 ]; then
    sips -z "$double" "$double" "$logo" --out "$icons/icon_${size}x${size}@2x.png" >/dev/null
  fi
done
iconutil -c icns "$icons" -o "$app/Contents/Resources/Hangar.icns"

# Ad hoc: no identity. A Developer ID signature and notarization replace this once the
# repository has the APPLE_* secrets (see docs/install.md).
codesign --force --deep --sign - "$app"

install -m 755 "$here/Install.command" "$here/Uninstall.command" "$image/"
install -m 644 "$here/README.txt" "$here/LEEME.txt" "$image/"

name=Hangar-macos-arm64-$version
hdiutil create -volname Hangar -srcfolder "$image" -ov -format UDZO "$out/$name.dmg" >/dev/null
ls -l "$out"
