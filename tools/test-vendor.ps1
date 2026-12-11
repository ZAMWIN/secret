# Run the vendored tdlib-rs unit tests.
#
# The vendored crate is not a workspace member, so `cargo test --all`
# never runs its tests. This script copies it to a temp dir (with an
# empty [workspace] table so it can stand alone), then runs its lib
# tests with the download feature (the tdjson archive comes from the
# verified per-user cache, so this also exercises the hash pin).
# API_ID/API_HASH below are compile-time placeholders for the upstream
# examples only; no real credentials are used or needed for --lib tests.
$ErrorActionPreference = "Stop"

$src = Join-Path $PSScriptRoot "..\vendor\tdlib-rs"
$dst = Join-Path $env:TEMP "tdlib-rs-test"

if (Test-Path $dst) { Remove-Item $dst -Recurse -Force }
Copy-Item $src $dst -Recurse -Force
Add-Content "$dst\Cargo.toml" "`n[workspace]`n"

$env:API_ID = "1"
$env:API_HASH = "x"
cargo test --manifest-path "$dst\Cargo.toml" --features download-tdlib --lib
exit $LASTEXITCODE
