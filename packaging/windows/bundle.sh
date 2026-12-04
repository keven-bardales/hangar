#!/usr/bin/env bash
# Builds the zip anyone installs Hangar on Windows from: hangard, hangar-next and the `hangar`
# command, without the GTK window, so it needs none of GTK's libraries.
#
#   packaging/windows/bundle.sh [--no-build]
#
# Run it in a shell with the Rust toolchain on PATH (MSYS2 UCRT64, or Git Bash with
# /c/msys64/ucrt64/bin first). It writes target/Hangar-windows-<version>.zip; the person who
# gets it unpacks it and double clicks Instalar.cmd, as LEEME.txt says. <version> is
# HANGAR_VERSION when set (the release workflow sets it from the tag), else the workspace
# version and the commit.
set -euo pipefail

root=$(cd "$(dirname "$0")/../.." && pwd)
# A target folder of its own: the flags below would otherwise rebuild the everyday one.
export CARGO_TARGET_DIR=$root/target/bundle
built=$CARGO_TARGET_DIR/release
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
commit=$(git -C "$root" rev-parse --short HEAD)
release=${HANGAR_VERSION:-$version-$commit}
name=Hangar-windows-$release
out=$root/target/$name
conpty_version=1.25.261109001
conpty_sha=3d77f535df848e44225c2a8912ac844fecb23f3057732b639f3034b587496f09
build=1
for arg in "$@"; do
  case $arg in
    --no-build) build=0 ;;
    *) echo "unknown option: $arg" >&2; exit 2 ;;
  esac
done

if [ "$build" = 1 ]; then
  # The zip is public: no folder of this machine, which carries the builder's name, goes into
  # the programs. Source paths are rewritten and symbol names, which hold them too, dropped.
  sep=$'\x1f'
  # Both spellings of each folder, since build scripts write some paths with forward slashes;
  # the last match wins, so the repository comes after the home that holds it.
  flags=()
  # MSYS2's home is not always the Windows profile, where cargo keeps the crates it downloads
  # (on CI it is a folder under the MSYS2 install), so both are rewritten.
  homes=("$HOME")
  if [ -n "${USERPROFILE:-}" ]; then homes+=("$(cygpath -u "$USERPROFILE")"); fi
  for each in "${homes[@]}"; do
    for form in "$(cygpath -w "$each")" "$(cygpath -m "$each")"; do
      flags+=("--remap-path-prefix=$form=~")
    done
  done
  for form in "$(cygpath -w "$root")" "$(cygpath -m "$root")"; do
    flags+=("--remap-path-prefix=$form=hangar")
  done
  CARGO_ENCODED_RUSTFLAGS=$(IFS=$sep; echo "${flags[*]}")
  export CARGO_ENCODED_RUSTFLAGS
  export CARGO_PROFILE_RELEASE_STRIP=symbols
  # The C code some crates compile (tree-sitter) keeps its own paths in its assertions. The
  # flags are shell-quoted because the home folder can have a space.
  export CC_SHELL_ESCAPED_FLAGS=1
  CFLAGS=""
  for each in "${homes[@]}" "$root"; do
    for form in "$(cygpath -m "$each")" "$(cygpath -w "$each")"; do
      CFLAGS+=" '-ffile-prefix-map=$form=~'"
    done
  done
  export CFLAGS
  (cd "$root" && cargo build --release --locked -p hangard -p hangar-next -p hangar-view -p hangar-cli)
fi

rm -rf "$out" "$out.zip"
mkdir -p "$out/bin/cli"
cp "$built/hangard.exe" "$built/hangardw.exe" "$built/hangar-next.exe" "$built/hangar-view.exe" \
  "$built/WebView2Loader.dll" "$out/bin/"
# hangard puts this folder first in every session's PATH (pane.rs CLI_FOLDER).
cp "$built/hangar-cli.exe" "$out/bin/cli/hangar.exe"
# The hook that names sessions, behind a wrapper that finds a Python that works. Beside the
# `hangar` it calls, so a session runs the pair built together.
cp "$root/scripts/hangar-session-name" "$out/bin/cli/hangar-session-name.py"
cp "$root/packaging/windows/hangar-session-name" "$out/bin/cli/"
# The phone app, served by hangard from the folder beside it (docs/phone.md).
"$root/packaging/phone-web.sh" "$out/bin"

# Windows Terminal's pseudoterminal, newer than the one Windows has, checked by its hash.
id=microsoft.windows.console.conpty
nupkg=$(mktemp)
curl -fsSL -o "$nupkg" \
  "https://api.nuget.org/v3-flatcontainer/$id/$conpty_version/$id.$conpty_version.nupkg"
echo "$conpty_sha  $nupkg" | sha256sum -c --quiet
unzip -qjo "$nupkg" runtimes/win-x64/native/conpty.dll \
  build/native/runtimes/x64/OpenConsole.exe -d "$out/bin"
rm -f "$nupkg"

cp "$root"/packaging/windows/bundle/* "$out/"
printf '%s\n' "$release" > "$out/VERSION"

# Refuse to pack anything that names this machine's user: their home folder, their Windows
# user name, their git name and email.
words=()
for word in "$(basename "$HOME")" "${USERNAME:-}" "$(git -C "$root" config user.name || true)" \
  "$(git -C "$root" config user.email || true)"; do
  if [ -n "$word" ]; then words+=("$word"); fi
done
if ! powershell -NoProfile -ExecutionPolicy Bypass -File "$(cygpath -w "$root/packaging/windows/leaks.ps1")" \
  -Folder "$(cygpath -w "$out")" -Words "$(IFS=,; echo "${words[*]}")"; then
  echo "those files name this machine's user; nothing was zipped" >&2
  exit 1
fi

# Windows' own zip, so the person unpacking it needs nothing else.
powershell -NoProfile -Command \
  "Compress-Archive -Path '$(cygpath -w "$out")\\*' -DestinationPath '$(cygpath -w "$out.zip")' -Force"
du -h "$out.zip"
echo "$out.zip"
