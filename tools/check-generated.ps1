# Guard: generated tdlib-rs code must contain no decode unwraps.
# Finds the newest generated.rs under target/**/build/tdlib-rs-*/out/
# and fails if any `from_value(response).unwrap()` survived the
# build.rs post-processing (TDRS-2 hardening).
$ErrorActionPreference = "Stop"

$root = Join-Path $PSScriptRoot ".."
$generated = Get-ChildItem (Join-Path $root "target") -Recurse -Filter "generated.rs" -ErrorAction SilentlyContinue |
    Where-Object { $_.FullName -match "tdlib-rs-" } |
    Sort-Object LastWriteTime -Descending |
    Select-Object -First 1

if (-not $generated) {
    Write-Error "no generated.rs found under target/; run cargo build first"
    exit 1
}

$count = (Select-String -Path $generated.FullName -Pattern 'from_value\(response\)\.unwrap\(\)' -AllMatches | Measure-Object).Count
if ($count -gt 0) {
    Write-Error "generated.rs still contains $count decode unwrap(s): $($generated.FullName)"
    exit 1
}

Write-Output "generated.rs clean (0 decode unwraps): $($generated.FullName)"
