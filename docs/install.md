# Installing Hangar

Hangar runs several coding agent sessions side by side. It is four programs: `hangar-next`,
the window; `hangard`, the daemon that owns every terminal so sessions keep running when the
window closes; `hangar-view`, which shows an artifact page in a window of its own; and the
`hangar` command, which agents and hooks use to talk to Hangar. Each package below installs all
four for the current user and starts `hangard` at every login.

## One-line install

These commands download the latest release from
[GitHub](https://github.com/keven-bardales/hangar/releases), check its SHA-256 against the
release's `SHA256SUMS` file, and run the installer inside the package, described per system
below. Neither needs administrator rights.

```sh
# Linux (x86_64) and macOS (Apple Silicon)
curl -fsSL https://raw.githubusercontent.com/keven-bardales/hangar/main/install.sh | sh
```

```powershell
# Windows 10 or 11, in PowerShell
irm https://raw.githubusercontent.com/keven-bardales/hangar/main/install.ps1 | iex
```

On Linux, `install.sh` uses the tarball, not the .deb. Options after `sh -s --` go to the
package's installer, for example `curl -fsSL .../install.sh | sh -s -- --no-hooks`. Both scripts
read `HANGAR_VERSION` to install a given tag (such as `v0.2.0`) instead of the latest release,
and `HANGAR_RELEASE_BASE` to download from a mirror or a local folder that holds `SHA256SUMS`
and the packages. Read either script before you run it if you prefer; each is one short file at
the root of the repository.

## Packages

To install by hand, download the package for your system from the
[releases page](https://github.com/keven-bardales/hangar/releases). `<version>` is the release
tag without its `v`: tag `v0.2.0` gives `Hangar-linux-x86_64-0.2.0.tar.gz`. A manual run of the
`Release` workflow keeps the same packages as workflow artifacts for 90 days, named with the
workspace version and the commit instead.

Every release also has a `SHA256SUMS` file with the SHA-256 hash of each package. To check a
download, put it in a folder with `SHA256SUMS` and run `sha256sum -c --ignore-missing SHA256SUMS`
(on macOS, `shasum -a 256 -c --ignore-missing SHA256SUMS`; on Windows, compare the output of
`Get-FileHash <file>` with the line for that file). The hashes come from the same GitHub
release as the packages, so they catch a damaged or swapped download on its way to you, not a
release published by someone who took over the repository.

| System                           | File                                   |
| -------------------------------- | -------------------------------------- |
| Windows 10 or 11, 64-bit         | `Hangar-windows-<version>.zip`         |
| Debian or Ubuntu, x86_64         | `hangar_<version>_amd64.deb`           |
| Any other Linux, x86_64          | `Hangar-linux-x86_64-<version>.tar.gz` |
| macOS 12 or later, Apple Silicon | `Hangar-macos-arm64-<version>.dmg`     |

Every system needs `git` and a coding agent you can already run in a terminal, such as Claude
Code. The installers add Claude Code's hooks to `~/.claude/settings.json`, after saving a copy
beside it, so Hangar knows when a session works, finishes or needs you; outside Hangar those
hooks do nothing.

## Windows

**Install.** Unpack the zip (right click, "Extract All") and double click `Install.cmd`
(`Instalar.cmd` is the same installer). It needs no administrator rights. The programs go to
`%LOCALAPPDATA%\Programs\Hangar`, `hangar` goes on your PATH, Hangar appears in the Start menu
and `hangard` starts at every sign-in. Hangar opens when the installer finishes.

**First launch.** Later, open it from the Start menu by typing "Hangar".

**Upgrade.** Install a newer zip the same way; your sessions stay. When sessions are running,
the installer asks before closing them.

**Uninstall.** Double click `Uninstall.cmd` in `%LOCALAPPDATA%\Programs\Hangar`. Your settings
and conversations stay in `~\.config\hangar` and `~\.local\state\hangar`. It deletes only the
files the installer listed in `hangar-files.txt` in that folder, then the folders they leave
empty, so a file of yours inside the install folder stays.

**SmartScreen warning.** The programs are not signed yet, so Windows SmartScreen may say "Windows
protected your PC". Click "More info", then "Run anyway". The installer unblocks the rest of the
files itself.

## Linux

**Requirements.** glibc 2.35 or newer (Ubuntu 22.04, Debian 12, Fedora 36 or later) and
WebKitGTK 4.1 for the artifact window. Without WebKitGTK the rest of Hangar works and artifact
pages do not open in their own window.

### Debian and Ubuntu: the .deb

**Install.** `sudo apt install ./hangar_<version>_amd64.deb`. apt installs WebKitGTK and the
other libraries. The programs go to `/usr/lib/hangar`, with `hangar`, `hangard`, `hangar-next`
and `hangar-open` in `/usr/bin`, and `hangard` is enabled as a systemd user service for every
user's next login.

**First launch.** Open Hangar from the applications menu, or run `hangar-open`. It starts
`hangard` when it is not running yet, so there is no need to log out first. Run
`hangar hooks install` once to add the Claude Code hooks; the .deb cannot do it for you because
it does not know your home folder.

**Uninstall.** `sudo apt remove hangar`. A running `hangard` keeps going until you log out or
run `hangard stop`.

### Any distribution: the tarball, no root

**Install.**

```sh
tar xf Hangar-linux-x86_64-<version>.tar.gz
./Hangar-linux-x86_64-<version>/install.sh
```

The programs go to `~/.local/lib/hangar`, links to `~/.local/bin`, a menu entry and icon to
`~/.local/share`, and `hangard` becomes a systemd user service started now and at every login.
`--prefix <dir>` installs under another folder than `~/.local`; `--no-hooks` leaves Claude
Code's settings alone. Without systemd, `hangar-open` starts `hangard` itself.

The installer never replaces a file another Hangar install owns: a `~/.local/bin/hangar` that
points elsewhere, or a `~/.config/systemd/user/hangard.service` it did not write, is kept and
reported.

**First launch.** Open Hangar from the applications menu, or run `hangar-open`.

**Upgrade.** Run the `install.sh` of a newer tarball. A running `hangard` keeps the previous
version until `systemctl --user restart hangard`, which stops the agents running at that moment;
their conversations stay.

**Uninstall.** `~/.local/lib/hangar/uninstall.sh`. Your settings and conversations stay in
`~/.config/hangar` and `~/.local/state/hangar`.

## macOS

This is an early build for Apple Silicon. Its tests pass on macOS in CI, but nobody has used the
app on a Mac yet; see "Known gaps" below.

**Install.** Open the `.dmg`, Control-click `Install.command` and choose Open. It needs no
administrator password. `Hangar.app` goes to `/Applications` (or `~/Applications` when that is
not writable), `hangard` becomes a launchd agent (`~/Library/LaunchAgents/app.hangar.hangard.plist`)
started now and at every login, and `hangar` is linked into `~/.local/bin`. Add that folder to
your PATH, for example in `~/.zprofile`, so terminals and agents find it.

**Python for session names.** Hangar names each session from its first prompt with a Python
script. A Mac without Apple's Command Line Tools has no real `python3`, and the installer says
so; sessions then keep the name you give them. `xcode-select --install` adds Python, and naming
starts on the next prompt with nothing else to do.

**Gatekeeper warning.** The app is not signed by an Apple developer yet, so macOS says it "cannot
be opened because the developer cannot be verified". Control-click and choose Open. On macOS 15,
when there is no Open button, go to System Settings, Privacy & Security, scroll down and click
"Open Anyway". The installer removes the download mark from `Hangar.app`, so the app itself opens
without another warning.

**First launch.** Hangar opens when the installer finishes. Later, open it from Launchpad or
Applications.

**Upgrade.** Run the `Install.command` of a newer disk image. A running `hangard` keeps the
previous version until `launchctl kickstart -k gui/$(id -u)/app.hangar.hangard`.

**Uninstall.** Run `Uninstall.command` from the disk image, or the copy in
`Hangar.app/Contents/Resources/`. Your settings stay in `~/Library/Application Support/hangar`
and your conversations in `~/.local/state/hangar`. It removes the `Hangar.app` the installer
recorded in `~/.local/state/hangar/macos-app`, and only when that app is Hangar's
(`app.hangar.Hangar`); another app with the same name stays.

## Known gaps

- **Unsigned programs.** No package is signed with a publisher certificate yet, hence the
  SmartScreen and Gatekeeper warnings above. The `Release` workflow marks where signing goes and
  which repository secrets it will read: `WINDOWS_CERTIFICATE_PFX` and
  `WINDOWS_CERTIFICATE_PASSWORD` for Windows; `APPLE_CERTIFICATE_P12`,
  `APPLE_CERTIFICATE_PASSWORD`, `APPLE_TEAM_ID`, `APPLE_ID` and `APPLE_APP_PASSWORD` for macOS
  signing and notarization.
- **macOS features that use Linux tools.** The code builds the Linux behavior on macOS, so these
  do not work there yet: desktop notifications (`notify-send`), opening links, files and folders
  (`xdg-open`), the "open in" lists, pasting images (`wl-paste`, `xclip`), the file picker
  (`zenity`), dictation (`pw-record`) and keeping the computer awake (`systemd-inhibit`). The
  run monitor shows no processor use on macOS. Settings are read from
  `~/Library/Application Support/hangar` while state is in `~/.local/state/hangar`.
- **Architectures.** Only x86_64 for Windows and Linux, and arm64 for macOS.
- **Linux AppImage.** Not offered; see `docs/decisions.md` for why the tarball and the .deb were
  chosen instead.
