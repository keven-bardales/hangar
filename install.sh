#!/bin/sh
# Installs Hangar on Linux (x86_64) or macOS (Apple Silicon) from the latest GitHub release:
#
#   curl -fsSL https://raw.githubusercontent.com/keven-bardales/hangar/main/install.sh | sh
#
# What it does, for the current user only, with no sudo:
#   1. downloads the release's SHA256SUMS and the package for this system;
#   2. checks the package's SHA-256 against SHA256SUMS and stops on a mismatch;
#   3. runs the installer inside the package: install.sh of the Linux tarball, or
#      Install.command of the macOS disk image. docs/install.md says what each one installs.
#
# Options after `sh -s --` go to that installer, for example `--no-hooks`:
#
#   curl -fsSL .../install.sh | sh -s -- --no-hooks
#
# Environment:
#   HANGAR_VERSION       a release tag such as v0.2.0 instead of the latest release
#   HANGAR_RELEASE_BASE  a URL or local folder holding SHA256SUMS and the packages, used
#                        instead of GitHub (for mirrors and for testing this script)
#   HANGAR_REPO          owner/name of the GitHub repository (default keven-bardales/hangar)
#
# Everything sits in one function, so a download cut short runs nothing.
set -eu

main() {
  repo=${HANGAR_REPO:-keven-bardales/hangar}

  case "$(uname -s)" in
    Linux)
      case "$(uname -m)" in
        x86_64 | amd64) pattern='Hangar-linux-x86_64-*.tar.gz' ;;
        *) die "Hangar is built for x86_64 Linux only; this machine is $(uname -m). See docs/install.md to build from source." ;;
      esac
      ;;
    Darwin)
      case "$(uname -m)" in
        arm64) pattern='Hangar-macos-arm64-*.dmg' ;;
        *) die "Hangar is built for Apple Silicon Macs only; this Mac is $(uname -m)." ;;
      esac
      ;;
    MINGW* | MSYS* | CYGWIN*)
      die "on Windows, run in PowerShell: irm https://raw.githubusercontent.com/$repo/main/install.ps1 | iex" ;;
    *) die "no Hangar package for $(uname -s)." ;;
  esac

  if [ -n "${HANGAR_RELEASE_BASE:-}" ]; then
    base=${HANGAR_RELEASE_BASE%/}
  elif [ -n "${HANGAR_VERSION:-}" ]; then
    base=https://github.com/$repo/releases/download/$HANGAR_VERSION
  else
    base=https://github.com/$repo/releases/latest/download
  fi

  work=$(mktemp -d "${TMPDIR:-/tmp}/hangar-install.XXXXXX")
  mounted=
  trap 'cleanup' EXIT
  trap 'exit 130' INT TERM

  say "downloading the checksums from $base"
  fetch "$base/SHA256SUMS" "$work/SHA256SUMS"
  # SHA256SUMS lines read "<hash>  <file>"; the package name carries the version.
  asset=
  expected=
  while read -r hash file; do
    file=${file#\*}
    # shellcheck disable=SC2254 # the pattern is meant to glob
    case $file in
      $pattern) asset=$file expected=$hash ;;
    esac
  done < "$work/SHA256SUMS"
  [ -n "$asset" ] || die "the release has no package matching $pattern."
  case $asset in
    */* | .*) die "unexpected package name in SHA256SUMS: $asset" ;;
  esac

  say "downloading $asset"
  fetch "$base/$asset" "$work/$asset"
  actual=$(sha256 "$work/$asset")
  [ "$actual" = "$expected" ] || die "checksum mismatch for $asset: expected $expected, got $actual. Nothing was installed."
  say "checksum verified"

  case $asset in
    *.tar.gz)
      tar -C "$work" -xzf "$work/$asset"
      dir=$work/${asset%.tar.gz}
      [ -x "$dir/install.sh" ] || die "the tarball has no install.sh."
      say "running the package's installer"
      "$dir/install.sh" "$@"
      ;;
    *.dmg)
      mounted=$work/volume
      mkdir -p "$mounted"
      hdiutil attach -nobrowse -readonly -mountpoint "$mounted" "$work/$asset" >/dev/null
      [ -x "$mounted/Install.command" ] || die "the disk image has no Install.command."
      say "running the package's installer"
      "$mounted/Install.command" "$@"
      ;;
  esac
}

say() { echo "hangar-install: $*"; }
die() { echo "hangar-install: $*" >&2; exit 1; }

cleanup() {
  if [ -n "${mounted:-}" ]; then
    hdiutil detach "$mounted" >/dev/null 2>&1 || true
  fi
  if [ -n "${work:-}" ]; then
    rm -rf "$work"
  fi
}

# fetch <url or path> <destination>
fetch() {
  case $1 in
    http://* | https://*)
      if command -v curl >/dev/null 2>&1; then
        curl -fsSL --proto '=https' --tlsv1.2 -o "$2" "$1" || die "could not download $1"
      elif command -v wget >/dev/null 2>&1; then
        wget -q --https-only -O "$2" "$1" || die "could not download $1"
      else
        die "curl or wget is needed to download Hangar."
      fi
      ;;
    file://*) cp "${1#file://}" "$2" || die "could not copy $1" ;;
    *) cp "$1" "$2" || die "could not copy $1" ;;
  esac
}

# sha256 <file>: prints the lowercase hex digest.
sha256() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -d ' ' -f 1
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | cut -d ' ' -f 1
  else
    die "sha256sum or shasum is needed to check the download."
  fi
}

main "$@"
