#!/usr/bin/env bash
# Takes the README pictures of Hangar from made-up sample data, never from a real machine:
# a scratch `hangard --profile` serves six invented sessions in four invented repositories,
# and `hangar-next --screenshot` photographs only its own window.
#
#   scripts/screenshots/take.sh [target-dir]
#
# target-dir holds release/hangard and release/hangar-next (default: ./target). Needs git,
# python 3 and ffmpeg. Writes docs/images/*.png, docs/images/demo.gif and
# docs/images/social-preview.png.
#
# The sample home is /home/alex under a scratch folder, and on Windows C:\home\alex, which the
# script creates and removes, so no real user's name shows in a path. (A `subst` drive does
# not work: git reports the real path, and Hangar then finds no branch.) On Windows Hangar
# reads Claude Code transcripts from the signed-in user's ~/.claude/projects (it asks Windows
# for the home folder, not $HOME), so the sample transcripts go there, in folders named after
# C:\home\alex, and are removed at the end too.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
target=${1:-$repo/target}
images=$repo/docs/images
exe=
windows=false
case "$(uname -s)" in MINGW* | MSYS* | CYGWIN*) windows=true exe=.exe ;; esac
root=$(mktemp -d)
if $windows; then
  if [ -e /c/home ]; then
    echo "take.sh: C:\home already exists; move it away first" >&2
    exit 1
  fi
  base=/c/home
  home=$base/alex
  projects=$(cygpath -u "$USERPROFILE")/.claude/projects
  # Claude Code's folder name for a path: every character but a letter or digit is a dash.
  slug=C--home-alex
else
  base=$root/home
  home=$base/alex
  projects=$home/.claude/projects
fi
hangard=$target/release/hangard$exe
window=$target/release/hangar-next$exe
profile=$root/profile
mkdir -p "$home/.local/bin" "$profile/state/hangar-next" "$images"
cp "$here/agent-demo.sh" "$home/.local/bin/agent"
printf 'PS1="\w $ "\n' >"$home/.bashrc"
# The window's size; the sidebar keeps its default width.
printf '{"width":1440,"height":900}\n' >"$profile/state/hangar-next/window.json"

daemon_pid=
cleanup() {
  HOME=$home "$hangard" stop --force --profile "$profile" >/dev/null 2>&1 || true
  if [ -n "$daemon_pid" ]; then kill "$daemon_pid" 2>/dev/null || true; fi
  if $windows; then rm -rf "$projects/$slug"-* "$base"; fi
  rm -rf "$root"
}
trap cleanup EXIT

python "$here/seed.py" "$home" "$profile" "$projects" "bash ~/.local/bin/agent"
# A session that wakes clears its reported state, so each picture starts from this copy.
cp -r "$profile/state/status" "$root/status"

HOME=$home USERPROFILE=$home HANGAR_PROFILE= "$hangard" --profile "$profile" &
daemon_pid=$!
sleep 3

# 256 colors keep a flat interface sharp at a fraction of the size.
small_png() {
  ffmpeg -loglevel error -y -i "$1" \
    -vf "split[a][b];[a]palettegen=max_colors=256:stats_mode=full[p];[b][p]paletteuse=dither=none" \
    "$2"
}

# shot <name> [hangar-next options...]: one picture of the window, after 8 seconds.
shot() {
  local name=$1
  shift
  cp "$root/status"/* "$profile/state/status/"
  HOME=$home "$window" --profile "$profile" "$@" --screenshot "$root/$name.png" 8
  small_png "$root/$name.png" "$images/$name.png"
}

# Sessions are opened by their seed.py id, since the sidebar reorders as states change: a1 is
# the coupon session, which opens as a conversation; a4 is the Expo upgrade, which has no
# conversation and opens as a terminal; a2 waits for an answer, and opening it wakes it so the
# bandeja can show its question.
shot hangar-dark --open-session a1
shot hangar-light --open-session a1 --theme light
shot terminal --open-session a4
shot bandeja --open-session a2 --view bandeja
shot palette --open-session a4 --view palette

# ffmpeg reads the files below by relative names, run from the scratch folder, so no path
# needs converting or escaping on Windows.
cp "$repo/crates/hangar-next/assets/fonts/Inter-SemiBold.ttf" "$root/inter.ttf"
cp "$repo/crates/hangar-next/brand/png/logo-512.png" "$root/logo.png"
cd "$root"

# The GIF walks the views, two seconds each, 960 pixels wide.
: >frames.txt
for name in hangar-dark bandeja palette terminal hangar-light; do
  printf "file '%s.png'\nduration 2\n" "$name" >>frames.txt
done
printf "file 'hangar-light.png'\n" >>frames.txt
ffmpeg -loglevel error -y -f concat -i frames.txt \
  -vf "fps=2,scale=960:-1:flags=lanczos,split[a][b];[a]palettegen=stats_mode=full[p];[b][p]paletteuse=dither=none" \
  demo.gif
cp demo.gif "$images/demo.gif"

# GitHub's social preview: 1280x640, the logo and the name beside a crop of the window.
text="fontfile=inter.ttf:fontcolor=0xB8BCC8:fontsize=28:x=64"
ffmpeg -loglevel error -y -f lavfi -i "color=c=0x0E0F13:s=1280x640" -i logo.png \
  -i hangar-dark.png -filter_complex "\
[2:v]scale=900:-1,crop=816:540:0:0[shot];[1:v]scale=112:112[logo];\
[0:v][shot]overlay=424:50[bg];[bg][logo]overlay=64:80[l];\
[l]drawtext=fontfile=inter.ttf:text='Hangar':fontsize=72:fontcolor=white:x=64:y=230,\
drawtext=$text:text='Every coding agent':y=340,\
drawtext=$text:text='in one window.':y=380" \
  -frames:v 1 social.png
small_png social.png "$images/social-preview.png"

ls -l "$images"
