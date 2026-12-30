# Run with powershell -NoProfile -File tools/xp/build.ps1 from an x64 MSVC
# developer shell. Requires 7z, curl, Python with pefile and stable Rust MSVC.
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path "$PSScriptRoot\..\..").Path
$work = "$root\target\xp52"
$payload = "$work\payload"
$dist = "$root\dist"
if ($env:VSCMD_ARG_TGT_ARCH -ne 'x64') { throw 'Use an x64 MSVC developer shell' }
New-Item -ItemType Directory -Force $payload, $dist | Out-Null
& "$PSScriptRoot\bootstrap.ps1" -Work $work

Push-Location $work
try {
    cl.exe /nologo /c /O2 /MD "$PSScriptRoot\idn.c"
    if ($LASTEXITCODE) { throw 'IDN adapter compilation failed' }
    link.exe "@$PSScriptRoot\td.rsp"
    if ($LASTEXITCODE) { throw 'TDLib link failed' }
    Copy-Item redist\Dlls\x64\msvcp140.dll, redist\Dlls\x64\ucrtbase.dll, LTL-LICENSE.txt $payload
    Copy-Item yy\LICENSE "$payload\YY-LICENSE.txt"
    Copy-Item nsis\nsis-3.13\COPYING "$payload\NSIS-COPYING.txt"
} finally { Pop-Location }

Push-Location $root
try {
    $env:TG_RS_GIT_HASH = git rev-parse --short HEAD
    if ($LASTEXITCODE) { throw 'Cannot determine source revision' }
    $ltl = "$work\ltl\TargetPlatform\5.2.3790.0\lib\x64"
    $yy = "$work\yy\objs\x64\YY_Thunks_for_WinXP.obj"
    cargo rustc --release --locked -j 2 -q --bin tg-rs -- -L "native=$ltl" -C "link-arg=$yy" `
        -C link-arg=/SUBSYSTEM:CONSOLE,5.02 -C link-arg=/OSVERSION:5.2 -C link-arg=/OPT:REF,ICF `
        -C link-arg=/DEPENDENTLOADFLAG:0 -C link-arg=/MAP:target/xp52/tg-rs.map
    if ($LASTEXITCODE) { throw 'Client build failed' }
    Copy-Item target\release\tg-rs.exe, LICENSE, NOTICE, tools\xp\XP-README.txt $payload
    python tools\xp\ole32.py "$payload\tg-rs.exe"
    if ($LASTEXITCODE) { throw 'COM allocator mapping failed' }
    $version = (Select-String -Path Cargo.toml -Pattern '^version = "([^"]+)"').Matches[0].Groups[1].Value
    $name = "tg-rs-$version-xp-x64-sp2-experimental-setup.exe"
    & "$work\nsis\nsis-3.13\Bin\makensis.exe" /V2 /INPUTCHARSET UTF8 "/DPAYLOAD=$payload" `
        "/DOUTPUT=$work\$name" "/DVERSION=$version" tools\xp\installer.nsi
    if ($LASTEXITCODE) { throw 'Installer build failed' }
    python tools\xp\check.py $payload $work "$work\$name"
    if ($LASTEXITCODE) { throw 'Unresolved XP dependencies' }
    & tools\xp\test-installer.ps1 "$work\$name" $payload
    Copy-Item "$work\$name" $dist
    $hash = (Get-FileHash "$dist\$name").Hash.ToLowerInvariant()
    Set-Content -Encoding ASCII "$dist\$name.sha256" "$hash  $name"
    Write-Host "$name SHA-256: $hash"
} finally { Pop-Location }
