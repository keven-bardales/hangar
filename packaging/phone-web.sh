#!/usr/bin/env bash
# Copies the phone app's web build into <folder>/phone-web, beside hangard, which serves it to
# phones (docs/phone.md). Build it first with `npm ci && npx expo export -p web` in apps/mobile;
# HANGAR_PHONE_WEB names another build folder.
#
#   packaging/phone-web.sh <folder that holds hangard>
#
# Without a build it says so and copies nothing, so a local package still works with the
# older page built into hangard; the release workflow builds it before packaging.
set -euo pipefail

dest=${1:?usage: phone-web.sh <folder that holds hangard>}
root=$(cd "$(dirname "$0")/.." && pwd)
from=${HANGAR_PHONE_WEB:-$root/apps/mobile/dist}

if [ ! -f "$from/index.html" ]; then
  echo "hangar: no phone app build in $from; packaging without phone-web/" >&2
  exit 0
fi
rm -rf "$dest/phone-web"
mkdir -p "$dest/phone-web"
cp -R "$from"/. "$dest/phone-web/"
