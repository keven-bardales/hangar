# Installs Hangar for the current user, with no administrator rights. Instalar.cmd runs it.
# Running it again over an installed Hangar upgrades it in place.
#
#   -Prefix <folder>    where the programs go (default %LOCALAPPDATA%\Programs\Hangar)
#   -Settings <file>    the Claude Code settings that get the hooks (default: the one of
#                       CLAUDE_CONFIG_DIR, else ~\.claude\settings.json)
#   -FilesOnly          copy the programs and add the hooks, nothing else: no PATH, no
#                       shortcuts, nothing started. For trying the installer out.
param(
    [string]$Prefix = (Join-Path $env:LOCALAPPDATA 'Programs\Hangar'),
    [string]$Settings,
    [switch]$FilesOnly
)
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
function Say([string]$text, [string]$color = 'Gray') { Write-Host $text -ForegroundColor $color }
# Messages follow the Windows display language: Spanish when it is Spanish, else English.
$es = (Get-UICulture).TwoLetterISOLanguageName -eq 'es'
function T([string]$en, [string]$sp) { if ($es) { $sp } else { $en } }

Say ''
Say (T 'Installing Hangar' 'Instalando Hangar') Cyan

# Claude Code runs its hooks and Hangar runs its sessions in Git Bash.
$bash = @(
    $env:CLAUDE_CODE_GIT_BASH_PATH,
    (Join-Path $env:ProgramFiles 'Git\bin\bash.exe'),
    (Join-Path $env:LOCALAPPDATA 'Programs\Git\bin\bash.exe')
) | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
if (-not $bash) {
    Say (T 'Git for Windows is missing. Install it from https://git-scm.com/download/win and run Install.cmd again.' 'Falta Git para Windows. Instalalo desde https://git-scm.com/download/win y volvé a correr Instalar.cmd.') Red
    exit 1
}
# Hangar runs whichever coding agent the person already uses; it needs at least one.
$agents = 'claude', 'codex', 'opencode', 'gemini', 'qwen', 'kimi', 'aider', 'cursor-agent', 'copilot', 'goose', 'amp'
if (-not ($agents | Where-Object { Get-Command $_ -ErrorAction SilentlyContinue })) {
    Say (T 'No coding agent CLI was found (such as claude, codex, opencode or gemini). Hangar installs anyway,' 'No encontré la CLI de ningún agente de código (como claude, codex, opencode o gemini). Hangar se instala igual,') Yellow
    Say (T 'but its sessions need one: install a coding agent CLI and sign in to it.' 'pero sus sesiones necesitan una: instalá la CLI de un agente de código e iniciá sesión.') Yellow
}

# An upgrade: what runs from the folder being replaced has to stop first.
$daemon = Join-Path $Prefix 'bin\hangard.exe'
$ours = { param($name) Get-Process $name -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$Prefix\*" } }
$windows = & $ours 'hangar-next'
if ($windows) {
    $windows | Stop-Process -Force
    # A window's supervisor reopens it only after a crash and a pause, never after a stop; a
    # second pass still catches one started in between, so the files are free to replace.
    Start-Sleep -Milliseconds 1500
    & $ours 'hangar-next' | Stop-Process -Force
}
if ((Test-Path $daemon) -and (& $ours 'hangard')) {
    & $daemon stop
    if ($LASTEXITCODE -ne 0) {
        $answer = Read-Host (T 'Hangar sessions are open. Close them to upgrade? Their conversations stay. (y/n)' 'Hay sesiones de Hangar abiertas. ¿Las cierro para actualizar? Sus conversaciones quedan. (s/n)')
        if ($answer -notmatch '^[sSyY]') { Say (T 'Nothing was installed.' 'No instalé nada.') Yellow; exit 1 }
        & $daemon stop --force
    }
}

# Files from a downloaded zip are marked as coming from the internet, and Windows asks before
# running each one; the person already chose to install them.
Get-ChildItem -LiteralPath $here -Recurse -File | Unblock-File
New-Item -ItemType Directory -Force -Path $Prefix | Out-Null
for ($try = 0; ; $try++) {
    try {
        Copy-Item -Path (Join-Path $here 'bin') -Destination $Prefix -Recurse -Force
        break
    } catch {
        if ($try -ge 20) { throw }
        Start-Sleep -Milliseconds 500
    }
}
foreach ($file in 'uninstall.ps1', 'Desinstalar.cmd', 'Uninstall.cmd', 'LEEME.txt', 'README.txt', 'VERSION') {
    $from = Join-Path $here $file
    if (Test-Path $from) { Copy-Item -LiteralPath $from -Destination $Prefix -Force }
}
# The list of what this install put in $Prefix, which is all uninstall.ps1 deletes: -Prefix
# may name a folder that holds the person's own files too. An upgrade keeps the older entries,
# so files a newer zip no longer has are still removed.
$manifest = Join-Path $Prefix 'hangar-files.txt'
$files = @(if (Test-Path -LiteralPath $manifest) { Get-Content -LiteralPath $manifest })
$files += Get-ChildItem -LiteralPath (Join-Path $here 'bin') -Recurse -File |
    ForEach-Object { 'bin' + $_.FullName.Substring((Join-Path $here 'bin').Length) }
$files += 'uninstall.ps1', 'Desinstalar.cmd', 'Uninstall.cmd', 'LEEME.txt', 'README.txt', 'VERSION' |
    Where-Object { Test-Path -LiteralPath (Join-Path $here $_) }
$files | Where-Object { $_ } | Sort-Object -Unique | Set-Content -LiteralPath $manifest -Encoding UTF8
Say (T "Programs copied to $Prefix" "Programas copiados a $Prefix")

# The hooks that tell Hangar what each session is doing (docs/hooks.md).
$cli = Join-Path $Prefix 'bin\cli\hangar.exe'
$hookArgs = @('hooks', 'install')
if ($Settings) { $hookArgs += @('--settings', $Settings) }
& $cli @hookArgs
if ($LASTEXITCODE -ne 0) { Say (T 'Could not add the Claude Code hooks; Hangar works, but guesses session states.' 'No pude agregar los hooks de Claude Code; Hangar funciona igual, pero adivina los estados.') Yellow }

if ($FilesOnly) { Say (T 'Done (files only).' 'Listo (solo archivos).') Green; exit 0 }

# `hangar` and the session-name hook on the user's PATH, read from the registry so the
# variables in it stay unexpanded.
$key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
$path = [string]$key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
$parts = @($path -split ';' | Where-Object { $_ })
foreach ($folder in (Join-Path $Prefix 'bin\cli'), (Join-Path $Prefix 'bin')) {
    if ($parts -notcontains $folder) { $parts += $folder }
}
$key.SetValue('Path', ($parts -join ';'), 'ExpandString')
$key.Close()
# Setting a variable this way tells open programs that the environment changed.
[Environment]::SetEnvironmentVariable('HANGAR_HOME', $Prefix, 'User')

$shell = New-Object -ComObject WScript.Shell
$link = $shell.CreateShortcut((Join-Path ([Environment]::GetFolderPath('Programs')) 'Hangar.lnk'))
$link.TargetPath = Join-Path $Prefix 'bin\hangar-next.exe'
$link.WorkingDirectory = $HOME
$link.Save()
# hangard owns every session, so they outlive the window; it starts at every sign-in.
$launcher = Join-Path $Prefix 'bin\hangardw.exe'
$link = $shell.CreateShortcut((Join-Path ([Environment]::GetFolderPath('Startup')) 'hangard.lnk'))
$link.TargetPath = $launcher
$link.WorkingDirectory = $HOME
$link.Save()

if (-not (& $ours 'hangard')) { Start-Process -FilePath $launcher -WorkingDirectory $HOME }
Start-Sleep -Seconds 2
Start-Process -FilePath (Join-Path $Prefix 'bin\hangar-next.exe') -WorkingDirectory $HOME

Say ''
Say (T 'Hangar is installed.' 'Hangar quedó instalado.') Green
Say (T 'Open it from the Start menu by typing "Hangar". To uninstall it: Uninstall.cmd in' 'Lo abrís desde el menú Inicio, buscando "Hangar". Para desinstalarlo: Desinstalar.cmd en')
Say "$Prefix"
