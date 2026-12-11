# Enforce the ≤300-line file limit on Rust and QML sources.
# Windows twin of scripts/check-limits.sh; fails closed on a
# missing directory. Usage: check-limits.ps1 [dir...]
param([string[]]$Dirs = @("crates", "apps/gui", "apps/cli"))

$ErrorActionPreference = "Stop"
$bad = $false
foreach ($dir in $Dirs) {
    if (-not (Test-Path -LiteralPath $dir -PathType Container)) {
        Write-Host "check-limits: not a directory: $dir"
        exit 1
    }
    $files = Get-ChildItem -LiteralPath $dir -Recurse -File -Include *.rs, *.qml |
        Where-Object { $_.FullName -notmatch '\\(bin|target)\\' }
    foreach ($f in $files) {
        $n = (Get-Content -LiteralPath $f.FullName | Measure-Object -Line).Lines
        if ($null -eq $n) { $n = 0 }
        if ($n -gt 300) {
            Write-Host "too long ($n > 300): $($f.FullName)"
            $bad = $true
        }
    }
}
if ($bad) { exit 1 }
Write-Host "size limits ok"
