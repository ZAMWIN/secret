# PACK-1: build a release zip with the exe and its tdjson DLLs side by side.
#
# The build still copies DLLs into ~/.cargo/bin (upstream behaviour);
# this script packages them next to the exe so the release runs anywhere.
# Output: dist/tg-rs-<version>-windows-x86_64.zip (dist/ is gitignored).
$ErrorActionPreference = "Stop"

$root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
Set-Location $root

$versionLine = Get-Content (Join-Path $root "Cargo.toml") | Where-Object { $_ -match '^version\s*=' } | Select-Object -First 1
if ($versionLine -notmatch '"([^"]+)"') { throw "cannot parse version from Cargo.toml" }
$version = $Matches[1]

# Stamp the About panel with the source commit (build-time only).
$gitHash = git rev-parse --short HEAD 2>$null
if ($gitHash) { $env:TG_RS_GIT_HASH = $gitHash.Trim() }

Write-Host "==> cargo build --release"
cargo build --release
if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed" }

# Newest extracted tdlib bin dir (release first, then debug).
$dllDir = $null
foreach ($profile in @("release", "debug")) {
    $candidates = Get-ChildItem (Join-Path $root "target/$profile/build") -Directory -Filter "tdlib-rs-*" -ErrorAction SilentlyContinue |
        ForEach-Object { Join-Path $_.FullName "out/tdlib/bin" } |
        Where-Object { Test-Path (Join-Path $_ "tdjson.dll") } |
        Sort-Object { (Get-Item $_).LastWriteTime } -Descending
    if ($candidates) { $dllDir = $candidates[0]; break }
}
if (-not $dllDir) { throw "tdjson.dll not found under target/*/build/tdlib-rs-*/out/tdlib/bin" }
Write-Host "==> DLLs from $dllDir"

$stage = Join-Path $root "dist/tg-rs-$version"
if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
New-Item -ItemType Directory -Force $stage | Out-Null

Copy-Item (Join-Path $root "target/release/tg-rs.exe") $stage
foreach ($dll in @("tdjson.dll", "libcrypto-3-x64.dll", "libssl-3-x64.dll", "zlib1.dll")) {
    Copy-Item (Join-Path $dllDir $dll) $stage
}
Copy-Item (Join-Path $root "LICENSE") $stage
Copy-Item (Join-Path $root "NOTICE") $stage

$firstRun = @"
tg-rs $version — first run
==========================

Keep tg-rs.exe and the four DLLs (tdjson.dll, libcrypto-3-x64.dll,
libssl-3-x64.dll, zlib1.dll) in the same folder.

1. Get your Telegram API credentials at https://my.telegram.org/apps
   (api_id and api_hash). They are stored only in environment variables,
   never in files shipped here.

2. Set them for your PowerShell session (or permanently with setx):

     `$env:TG_API_ID = "<your-api-id>"
     `$env:TG_API_HASH = "<your-api-hash>"

3. Optional proxy routes:
   - Direct/VPN: nothing to set (default).
   - MTProto proxy (e.g. tg-ws-proxy):  `$env:TG_MT_PROXY_SECRET = "dd<32 hex chars>"`
     `$env:TG_MT_PROXY_ADDR = "127.0.0.1:1443"` (your proxy host:port)
   - SOCKS5 bridge:  `$env:TG_PROXY_URL = "socks5://host:port"`

4. Run:  .\tg-rs.exe
   Sign in with phone, code and 2FA password when prompted.

Optional: `$env:TG_TD_USE_TEST_DC = "1"` switches to Telegram's isolated
test servers (separate tdlib-test data; banner shows dc=test) — useful to
try login/flows without touching your real account. Unset to return.

Data lives under %APPDATA%\tg-rs (tdlib database and downloaded files).
The files cache is capped in Settings (default 1 GiB).

Smoke test without an account:  .\tg-rs.exe --mock --smoke

Renderer: tiny-skia by default (light). Force wgpu with
`$env:ICED_BACKEND = "wgpu"` or the Settings preference.
"@
Set-Content (Join-Path $stage "FIRST_RUN.txt") $firstRun -Encoding UTF8

$sumLines = Get-ChildItem $stage -File | Sort-Object Name | ForEach-Object {
    $hash = (Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
    "$hash  $($_.Name)"
}
Set-Content (Join-Path $stage "SHA256SUMS") ($sumLines -join "`n") -Encoding UTF8

$zip = Join-Path $root "dist/tg-rs-$version-windows-x86_64.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
Compress-Archive -Path (Join-Path $stage "*") -DestinationPath $zip
$zipHash = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLowerInvariant()
Write-Host "==> $zip"
Write-Host "    sha256: $zipHash"
