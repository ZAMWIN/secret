# Exercise the installed files on the build host. Never launch a real account.
param([Parameter(Mandatory)][string]$Setup, [Parameter(Mandatory)][string]$Payload)
$ErrorActionPreference = 'Stop'
$setup = (Resolve-Path $Setup).Path
$payload = (Resolve-Path $Payload).Path
$work = Join-Path ([IO.Path]::GetTempPath()) ('tg-rs xp ' + [guid]::NewGuid())
$dest = "$work\installed"
$menu = Join-Path ([Environment]::GetFolderPath('Programs')) 'tg-rs XP x64 (experimental)'
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\tg-rs-xp-x64'
if ((Test-Path $menu) -or (Test-Path $key)) { throw 'Existing XP installation; refusing test' }

function Run-Setup($expected) {
    $p = Start-Process $setup -ArgumentList "/S /D=$dest" -PassThru -Wait
    if ($p.ExitCode -ne $expected) { throw "Setup returned $($p.ExitCode), expected $expected" }
}

New-Item -ItemType Directory $work | Out-Null
Run-Setup 0
try {
    foreach ($file in Get-ChildItem $payload -File) {
        if ((Get-FileHash "$dest\$($file.Name)").Hash -ne (Get-FileHash $file.FullName).Hash) {
            throw "Installed file differs: $($file.Name)"
        }
    }
    $shell = New-Object -ComObject WScript.Shell
    $demo = $shell.CreateShortcut("$menu\Demo (offline).lnk")
    if ($demo.TargetPath -ne "$dest\tg-rs.exe" -or $demo.Arguments -ne '--mock') { throw 'Wrong demo shortcut' }
    if ((Get-ItemProperty $key).UninstallString -ne "`"$dest\Uninstall.exe`"") { throw 'Wrong uninstall command' }
    Run-Setup 3
    Set-Content "$dest\keep.txt" 'unrelated file'
    $env:ICED_BACKEND = 'tiny-skia'
    $env:TG_RS_START_MINIMIZED = '0'
    $p = Start-Process $demo.TargetPath -ArgumentList '--mock --smoke' -WorkingDirectory $dest `
        -RedirectStandardError "$work\stderr.txt" -RedirectStandardOutput "$work\stdout.txt" -PassThru
    # Keep a process handle for ExitCode on Windows PowerShell 5.1.
    $null = $p.Handle
    if (!$p.WaitForExit(45000)) { $p.Kill(); $p.WaitForExit(); throw 'Smoke timed out' }
    $p.WaitForExit()
    if ($p.ExitCode -ne 0) { throw "Smoke exit code: $($p.ExitCode)" }
    if (!(Select-String -Path "$work\*.txt" -Pattern '^renderer active: tiny-skia' -Quiet)) {
        throw 'No software renderer reported'
    }
    Write-Host 'Install, hashes, demo shortcut, duplicate guard and --mock --smoke OK'
} finally {
    Copy-Item "$dest\Uninstall.exe" "$work\remove.exe"
    $p = Start-Process "$work\remove.exe" -ArgumentList "/S _?=$dest" -Wait -PassThru
    if ($p.ExitCode -ne 0 -or (Test-Path $menu) -or (Test-Path $key)) { throw 'Uninstall failed' }
}
if ((Get-Content "$dest\keep.txt") -ne 'unrelated file' -or @(Get-ChildItem $dest -Force).Count -ne 1) {
    throw 'Uninstall left installed files or removed unrelated data'
}
Remove-Item "$dest\keep.txt", "$work\remove.exe", "$work\stderr.txt", "$work\stdout.txt"
[IO.Directory]::Delete($dest)
[IO.Directory]::Delete($work)
Write-Host 'Uninstall and preservation of unrelated data OK'
