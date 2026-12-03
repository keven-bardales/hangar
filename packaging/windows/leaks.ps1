# Lists the files under -Folder that contain any of -Words (separated by commas), ignoring case, read both as bytes
# and as UTF-16, the way Windows stores text in programs. Exits 1 when it lists any.
# bundle.sh runs it before zipping: grep aborts on some of these programs.
param([Parameter(Mandatory)][string]$Folder, [Parameter(Mandatory)][string]$Words)
$latin = [Text.Encoding]::GetEncoding(28591)
$found = $false
foreach ($file in Get-ChildItem -LiteralPath $Folder -Recurse -File) {
    $bytes = [IO.File]::ReadAllBytes($file.FullName)
    # UTF-16 text can start at an odd byte, so it is read from both.
    $texts = @($latin.GetString($bytes), [Text.Encoding]::Unicode.GetString($bytes))
    if ($bytes.Length -gt 1) { $texts += [Text.Encoding]::Unicode.GetString($bytes, 1, $bytes.Length - 1) }
    foreach ($word in $Words -split ',' | Where-Object { $_ }) {
        if ($texts | Where-Object { $_.IndexOf($word, [StringComparison]::OrdinalIgnoreCase) -ge 0 }) {
            Write-Output "$($file.FullName): $word"
            $found = $true
            break
        }
    }
}
if ($found) { exit 1 }
