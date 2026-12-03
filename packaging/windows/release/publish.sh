#!/usr/bin/env bash
# Publishes a zip built by bundle.sh as a GitHub release of the public repository people install
# Hangar from. That repository holds only README.md and the releases, so nothing else of this
# one becomes public.
#
#   packaging/windows/release/publish.sh <owner/repo> <zip>
#
# Creates the repository, public, when it does not exist yet. Uses the gh account that is
# active; switch with `gh auth switch` first.
set -euo pipefail

repo=${1:?usage: publish.sh <owner/repo> <zip>}
zip=${2:?usage: publish.sh <owner/repo> <zip>}
here=$(cd "$(dirname "$0")" && pwd)
name=$(basename "$zip" .zip)
tag=v${name#Hangar-windows-}

if ! gh repo view "$repo" >/dev/null 2>&1; then
  gh repo create "$repo" --public --description "Hangar para Windows: varias sesiones de Claude Code en una ventana"
fi

# README.md through the contents API, so no clone of this machine is involved.
sha=$(gh api "repos/$repo/contents/README.md" --jq .sha 2>/dev/null || true)
content=$(base64 -w0 "$here/README.md")
args=(-X PUT "repos/$repo/contents/README.md" -f message="Update README" -f content="$content")
[ -n "$sha" ] && args+=(-f sha="$sha")
gh api "${args[@]}" >/dev/null

gh release create "$tag" "$zip" --repo "$repo" --title "Hangar $tag" \
  --notes "Bajá $(basename "$zip"), descomprimilo y hacé doble clic en Instalar.cmd. LEEME.txt, dentro del zip, dice qué instalar antes."
echo "https://github.com/$repo/releases/tag/$tag"
