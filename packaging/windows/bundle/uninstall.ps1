# Removes Hangar for the current user: its programs, PATH entries, shortcuts and Claude Code
# hooks. Keeps the configuration, the sessions' state and every conversation. Desinstalar.cmd,
# installed beside it, runs it.
#
#   -FilesOnly   remove the programs and the hooks, nothing else: the counterpart of
#                install.ps1 -FilesOnly
param(
    [string]$Prefix = (Join-Path $env:LOCALAPPDATA 'Programs\Hangar'),
    [string]$Settings,
    [switch]$FilesOnly
)
$ErrorActionPreference = 'Stop'
function Say([string]$text, [string]$color = 'Gray') { Write-Host $text -ForegroundColor $color }
# Messages follow the Windows display language: Spanish when it is Spanish, else English.
$es = (Get-UICulture).TwoLetterISOLanguageName -eq 'es'
function T([string]$en, [string]$sp) { if ($es) { $sp } else { $en } }

$daemon = Join-Path $Prefix 'bin\hangard.exe'
if (-not (Test-Path $daemon)) { Say (T "No Hangar is installed in $Prefix." "No hay un Hangar instalado en $Prefix.") Red; exit 1 }
$ours = { param($name) Get-Process $name -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$Prefix\*" } }

& $ours 'hangar-next' | Stop-Process -Force
if (& $ours 'hangard') {
    & $daemon stop
    if ($LASTEXITCODE -ne 0) {
        $answer = Read-Host (T 'Hangar sessions are open. Close them? Their conversations stay. (y/n)' 'Hay sesiones de Hangar abiertas. ¿Las cierro? Sus conversaciones quedan. (s/n)')
        if ($answer -notmatch '^[sSyY]') { Say (T 'Nothing was uninstalled.' 'No desinstalé nada.') Yellow; exit 1 }
        & $daemon stop --force
    }
}

$hookArgs = @('hooks', 'remove')
if ($Settings) { $hookArgs += @('--settings', $Settings) }
& (Join-Path $Prefix 'bin\cli\hangar.exe') @hookArgs

if (-not $FilesOnly) {
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
    $path = [string]$key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
    $gone = (Join-Path $Prefix 'bin\cli'), (Join-Path $Prefix 'bin')
    $parts = @($path -split ';')
    if (@($parts | Where-Object { $gone -contains $_ }).Count -gt 0) {
        $kept = $parts | Where-Object { $_ -and $gone -notcontains $_ }
        $key.SetValue('Path', ($kept -join ';'), 'ExpandString')
    }
    $key.Close()
    if ([Environment]::GetEnvironmentVariable('HANGAR_HOME', 'User') -eq $Prefix) {
        [Environment]::SetEnvironmentVariable('HANGAR_HOME', $null, 'User')
    }
    # Only the shortcuts that open this install: an older Hangar may own one with the same name.
    $shell = New-Object -ComObject WScript.Shell
    foreach ($link in (Join-Path ([Environment]::GetFolderPath('Programs')) 'Hangar.lnk'),
                      (Join-Path ([Environment]::GetFolderPath('Startup')) 'hangard.lnk')) {
        if ((Test-Path $link) -and $shell.CreateShortcut($link).TargetPath -like "$Prefix\*") {
            Remove-Item -LiteralPath $link
        }
    }
}

Say (T 'Hangar was uninstalled.' 'Hangar quedó desinstalado.') Green
Say (T 'Your settings and sessions stay in ~\.config\hangar and ~\.local\state\hangar in case you' 'Tu configuración y tus sesiones siguen en ~\.config\hangar y ~\.local\state\hangar, por si lo')
Say (T 'install it again. Delete them by hand if you do not want them.' 'volvés a instalar. Borralas a mano si no las querés.')
if (-not $env:HANGAR_UNINSTALL_NO_WAIT) { Read-Host (T 'Press Enter to close' 'Enter para cerrar') | Out-Null }

# Only the files install.ps1 listed, then the folders they leave empty: -Prefix may name a
# folder that also holds the person's own files. An install older than that list gets the
# files every Hangar zip has.
$manifest = Join-Path $Prefix 'hangar-files.txt'
$files = if (Test-Path -LiteralPath $manifest) { @(Get-Content -LiteralPath $manifest) + 'hangar-files.txt' } else {
    'bin\hangard.exe', 'bin\hangardw.exe', 'bin\hangar-next.exe', 'bin\hangar-view.exe',
    'bin\WebView2Loader.dll', 'bin\conpty.dll', 'bin\OpenConsole.exe', 'bin\cli\hangar.exe',
    'bin\cli\hangar-session-name', 'bin\cli\hangar-session-name.py',
    # Where zips up to 2026-11-30 put the session-name hook.
    'bin\hangar-session-name', 'bin\hangar-session-name.py', 'uninstall.ps1',
    'Desinstalar.cmd', 'Uninstall.cmd', 'LEEME.txt', 'README.txt', 'VERSION'
}
# Entries that are rooted, unreadable as a path, or reach outside $Prefix, such as ..\x, are
# dropped one by one, so a bad line never stops the rest of the cleanup.
$root = [IO.Path]::GetFullPath($Prefix).TrimEnd('\') + '\'
$paths = @($files | Where-Object { $_ } | ForEach-Object {
        try {
            if (-not [IO.Path]::IsPathRooted($_)) { [IO.Path]::GetFullPath((Join-Path $Prefix $_)) }
        } catch { }
    } | Where-Object { $_ -and $_.StartsWith($root, [StringComparison]::OrdinalIgnoreCase) } | Sort-Object -Unique)
# Every folder those files sit in up to $Prefix itself, deepest first, removed only when empty.
$folders = @($paths | ForEach-Object {
        $dir = Split-Path $_
        while ($dir.Length -ge $root.Length - 1) { $dir; $dir = Split-Path $dir }
    } | Sort-Object -Unique | Sort-Object Length -Descending)
$quote = { param($text) "'" + $text.Replace("'", "''") + "'" }
$cleanup = @('Start-Sleep -Seconds 2') +
    @($paths | ForEach-Object { "Remove-Item -LiteralPath $(& $quote $_) -Force -ErrorAction SilentlyContinue" }) +
    @($folders | ForEach-Object { "if (-not (Get-ChildItem -LiteralPath $(& $quote $_) -Force -ErrorAction SilentlyContinue)) { Remove-Item -LiteralPath $(& $quote $_) -ErrorAction SilentlyContinue }" })
$cleanup = $cleanup -join "`n"
if ($env:HANGAR_UNINSTALL_PRINT_CLEANUP) { $cleanup; exit 0 }
# This script may run from the folder it removes, so a separate process deletes it after.
$encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($cleanup))
Start-Process -WindowStyle Hidden -FilePath powershell.exe -ArgumentList '-NoProfile', '-EncodedCommand', $encoded
