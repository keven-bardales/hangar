"""Builds the sample data the README screenshots show: a home for a made-up user `alex` with
four small git repositories, a Hangar profile whose sessions point at them, the state each
session reports, and the Claude Code transcripts the chat view reads.

Nothing here is real: the projects, branches, names and conversations are invented.

usage: python seed.py <home> <profile> <claude-projects> <agent-command>

  <home>             the made-up home, e.g. /tmp/x/home/alex or C:/home/alex
  <profile>          the folder `hangard --profile` and `hangar-next --profile` use
  <claude-projects>  where Claude Code keeps transcripts (`<home>/.claude/projects` on Linux
                     and macOS; on Windows Hangar reads the real user's folder, see take.sh)
  <agent-command>    what each session runs instead of Claude Code
"""

import json
import os
import subprocess
import sys
from datetime import datetime, timedelta, timezone
from pathlib import Path

HERE = Path(__file__).resolve().parent

# id, project, branch, name, state, conversation id, transcript file. The Expo session has
# no conversation, so it opens as a terminal, where the stand-in agent draws its screen.
SESSIONS = [
    ("a1", "shop-web", "feat/checkout-coupons", "Add coupon codes to checkout",
     "working", "6f1c2a4e-1b7d-4c3e-9a51-0d2b8e7f6a10", "checkout-coupons.jsonl"),
    ("a2", "billing-api", "fix/invoice-rounding", "Fix rounding on EUR invoice totals",
     "needs-you", "2b9e7d10-5c4a-4f8e-b3d2-7a6c1e0f9b21", "invoice-rounding.jsonl"),
    ("a3", "docs-site", "docs/getting-started", "Rewrite the getting started guide",
     "done", "9d4a6b3c-2e1f-4a7b-8c5d-3f0e9a1b2c32", "getting-started.jsonl"),
    ("a4", "mobile-app", "chore/upgrade-expo", "Upgrade to Expo SDK 53",
     "working", None, None),
    ("a5", "billing-api", "feat/webhook-retries", "Retry failed webhook deliveries",
     "done", "7e2d9c1b-4f6a-4b3e-8d7c-5a9f0e1d2c54", "webhook-retries.jsonl"),
    ("a6", "shop-web", "feat/dark-mode", "Dark mode for the storefront",
     "paused", "1a3b5c7d-9e2f-4a6b-8c1d-3e5f7a9b0c65", "dark-mode.jsonl"),
]

FILES = {
    "shop-web": {
        "package.json": '{\n  "name": "shop-web",\n  "private": true,\n  "scripts": {\n'
        '    "dev": "vite",\n    "test": "vitest run"\n  }\n}\n',
        "src/checkout/Checkout.tsx": "export function Checkout() {\n  return null;\n}\n",
        "src/checkout/total.ts": "export const total = (lines: number[]) =>\n"
        "  lines.reduce((a, b) => a + b, 0);\n",
        "README.md": "# shop-web\n\nThe storefront.\n",
    },
    "billing-api": {
        "go.mod": "module example.com/billing-api\n\ngo 1.23\n",
        "invoice/total.go": "package invoice\n\nfunc Total(lines []int64) int64 {\n"
        "\tvar t int64\n\tfor _, l := range lines {\n\t\tt += l\n\t}\n\treturn t\n}\n",
        "README.md": "# billing-api\n\nInvoices and payments.\n",
    },
    "docs-site": {
        "docs/getting-started.md": "# Getting started\n\nInstall the CLI.\n",
        "README.md": "# docs-site\n\nThe product documentation.\n",
    },
    "mobile-app": {
        "package.json": '{\n  "name": "mobile-app",\n  "dependencies": {\n'
        '    "expo": "~52.0.0"\n  }\n}\n',
        "app/index.tsx": "export default function Home() {\n  return null;\n}\n",
        "README.md": "# mobile-app\n\nThe shop's phone app.\n",
    },
}

GIT_ENV = {
    "GIT_AUTHOR_NAME": "Alex Rivera",
    "GIT_AUTHOR_EMAIL": "alex@example.com",
    "GIT_COMMITTER_NAME": "Alex Rivera",
    "GIT_COMMITTER_EMAIL": "alex@example.com",
    "GIT_CONFIG_GLOBAL": os.devnull,
    "GIT_CONFIG_NOSYSTEM": "1",
}


def git(cwd, *args):
    env = {**os.environ, **GIT_ENV}
    subprocess.run(["git", *args], cwd=cwd, env=env, check=True, stdout=subprocess.DEVNULL,
                   stderr=subprocess.DEVNULL)


def make_repo(path, files):
    path.mkdir(parents=True, exist_ok=True)
    git(path, "init", "-q", "-b", "main")
    for name, text in files.items():
        f = path / name
        f.parent.mkdir(parents=True, exist_ok=True)
        f.write_text(text, encoding="utf-8", newline="\n")
    git(path, "add", "-A")
    git(path, "commit", "-q", "-m", "chore: first commit")


def slug(path):
    """How Claude Code names a project's transcript folder: every character other than an
    ASCII letter or digit becomes a dash."""
    return "".join(c if c.isascii() and c.isalnum() else "-" for c in str(path))


def transcript(name, cwd, session_id, end):
    """The transcript file with its timestamps moved so its last line is `end`."""
    lines = (HERE / "transcripts" / name).read_text(encoding="utf-8").splitlines()
    out = []
    count = len(lines)
    for i, line in enumerate(lines):
        entry = json.loads(line)
        at = end - timedelta(seconds=40 * (count - 1 - i))
        entry["timestamp"] = at.strftime("%Y-%m-%dT%H:%M:%S.000Z")
        entry["sessionId"] = session_id
        entry["cwd"] = str(cwd)
        out.append(json.dumps(entry, ensure_ascii=False))
    return "\n".join(out) + "\n"


def main():
    home, profile, projects, command = (Path(sys.argv[1]), Path(sys.argv[2]),
                                        Path(sys.argv[3]), sys.argv[4])
    code = home / "code"
    trees = home / "worktrees"
    for repo, files in FILES.items():
        make_repo(code / repo, files)

    now = datetime.now(timezone.utc)
    used = set()
    panes = []
    for n, (pid, repo, branch, name, state, conv, file) in enumerate(SESSIONS):
        main_tree = code / repo
        if repo not in used:
            git(main_tree, "checkout", "-q", "-b", branch)
            cwd = main_tree
            used.add(repo)
        else:
            cwd = trees / repo / branch.split("/")[-1]
            cwd.parent.mkdir(parents=True, exist_ok=True)
            git(main_tree, "worktree", "add", "-q", "-b", branch, str(cwd), "main")
        # A file changed in each, so the cards have a diff to count.
        (cwd / "NOTES.md").write_text(f"# {name}\n\nWork in progress.\n", encoding="utf-8")
        panes.append({
            "id": pid,
            "cwd": str(cwd),
            "name": name,
            "paused": state == "paused",
            "unread": state == "needs-you",
            "claude_session": conv,
            "chatting": pid == "a1",
        })
        if conv:
            folder = projects / slug(cwd)
            folder.mkdir(parents=True, exist_ok=True)
            end = now - timedelta(minutes=[1, 3, 12, 0, 45, 180][n])
            (folder / f"{conv}.jsonl").write_text(transcript(file, cwd, conv, end),
                                                  encoding="utf-8", newline="\n")
        if state != "paused":
            status = profile / "state" / "status"
            status.mkdir(parents=True, exist_ok=True)
            (status / pid).write_text(state, encoding="utf-8")

    config = {
        "repos": [str(code / r) for r in FILES],
        "workspaces_dir": str(trees),
        "command": command,
        "panes": panes,
        "chats_dir": str(home / "chats"),
    }
    (profile / "config").mkdir(parents=True, exist_ok=True)
    (profile / "config" / "config.json").write_text(
        json.dumps(config, indent=2, ensure_ascii=False), encoding="utf-8")


if __name__ == "__main__":
    main()
