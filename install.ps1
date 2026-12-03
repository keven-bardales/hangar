# Installs Hangar on Windows 10 or 11 (64-bit) from the latest GitHub release:
#
#   irm https://raw.githubusercontent.com/keven-bardales/hangar/main/install.ps1 | iex
#
# What it does, for the current user only, with no administrator rights:
#   1. downloads the release's SHA256SUMS and the Windows zip;
#   2. checks the zip's SHA-256 against SHA256SUMS and stops on a mismatch;
#   3. unpacks the zip into a temporary folder and runs its install.ps1, the same installer
#      Install.cmd runs: programs in %LOCALAPPDATA%\Programs\Hangar, `hangar` on PATH, a Start
#      menu entry and hangard started at sign-in. docs/install.md has the details.
#
# Environment:
#   HANGAR_VERSION       a release tag such as v0.2.0 instead of the latest release
#   HANGAR_RELEASE_BASE  a URL or local folder holding SHA256SUMS and the packages, used
#                        instead of GitHub (for mirrors and for testing this script)
#   HANGAR_REPO          owner/name of the GitHub repository (default keven-bardales/hangar)
#
# Runs inside a script block and never calls `exit`, so the PowerShell window it was pasted into
# stays open whatever happens.
& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'
    function Say([string]$text) { Write-Host "hangar-install: $text" }

    $repo = if ($env:HANGAR_REPO) { $env:HANGAR_REPO } else { 'keven-bardales/hangar' }
    if (-not [Environment]::Is64BitOperatingSystem) {
        throw 'Hangar needs 64-bit Windows.'
    }
    if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') {
        Say 'this is an ARM64 PC; Hangar is built for x64 and runs under Windows emulation.'
    }

    if ($env:HANGAR_RELEASE_BASE) {
        $base = $env:HANGAR_RELEASE_BASE.TrimEnd('/', '\')
    } elseif ($env:HANGAR_VERSION) {
        $base = "https://github.com/$repo/releases/download/$($env:HANGAR_VERSION)"
    } else {
        $base = "https://github.com/$repo/releases/latest/download"
    }
    $remote = $base -match '^https?://'
    if ($remote) {
        # Windows PowerShell 5.1 may still default to TLS 1.0, which GitHub refuses.
        [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    }
    function Fetch([string]$name, [string]$to) {
        if ($remote) {
            Invoke-WebRequest -UseBasicParsing -Uri "$base/$name" -OutFile $to
        } else {
            Copy-Item -LiteralPath (Join-Path $base $name) -Destination $to
        }
    }

    $work = Join-Path ([IO.Path]::GetTempPath()) ("hangar-install-" + [Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $work | Out-Null
    try {
        Say "downloading the checksums from $base"
        $sums = Join-Path $work 'SHA256SUMS'
        Fetch 'SHA256SUMS' $sums
        # SHA256SUMS lines read "<hash>  <file>"; the zip name carries the version.
        $line = Get-Content -LiteralPath $sums |
            Where-Object { $_ -match '^([0-9a-fA-F]{64}) [ *]?(Hangar-windows-[^\s/\\]+\.zip)$' } |
            Select-Object -First 1
        if (-not $line) { throw 'the release has no Windows package (Hangar-windows-*.zip).' }
        $null = $line -match '^([0-9a-fA-F]{64}) [ *]?(Hangar-windows-[^\s/\\]+\.zip)$'
        $expected = $Matches[1].ToLowerInvariant()
        $asset = $Matches[2]

        Say "downloading $asset"
        $zip = Join-Path $work $asset
        Fetch $asset $zip
        $actual = (Get-FileHash -Algorithm SHA256 -LiteralPath $zip).Hash.ToLowerInvariant()
        if ($actual -ne $expected) {
            throw "checksum mismatch for ${asset}: expected $expected, got $actual. Nothing was installed."
        }
        Say 'checksum verified'

        $unpacked = Join-Path $work 'package'
        Expand-Archive -LiteralPath $zip -DestinationPath $unpacked
        Get-ChildItem -LiteralPath $unpacked -Recurse -File | Unblock-File
        $installer = Join-Path $unpacked 'install.ps1'
        if (-not (Test-Path -LiteralPath $installer)) { throw 'the zip has no install.ps1.' }

        Say "running the package's installer"
        # A process of its own: the installer ends with `exit`, which would close this window.
        & powershell.exe -NoProfile -ExecutionPolicy Bypass -File $installer
        if ($LASTEXITCODE -ne 0) { throw "the installer stopped with code $LASTEXITCODE." }
    } catch {
        Write-Host "hangar-install: $($_.Exception.Message)" -ForegroundColor Red
    } finally {
        Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
    }
}
