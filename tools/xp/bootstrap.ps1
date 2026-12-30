# Standalone build inputs. No system install, PATH changes or runtime downloads.
param([Parameter(Mandatory)][string]$Work)
$ErrorActionPreference = 'Stop'

function Fetch($name, $url, $hash, $directory) {
    $file = Join-Path $Work $name
    if (!(Test-Path $file)) {
        curl.exe -fsSL --retry 2 --proto '=https' -o "$file.part" $url
        if ($LASTEXITCODE) { throw "Download failed: $name" }
        Move-Item "$file.part" $file
    }
    if ((Get-FileHash $file).Hash -ne $hash) { throw "SHA-256 mismatch: $name" }
    if ($directory) {
        7z x "-o$Work\$directory" $file -y -bso0
        if ($LASTEXITCODE) { throw "Extraction failed: $name" }
    }
}

$ltl = 'https://github.com/Chuyu-Team/VC-LTL5/releases/download/v5.3.1'
Fetch 'ltl.7z' "$ltl/VC-LTL-Binary.7z" '7a18799ed3aa84a225610a5447a56bc534c5c98ccb8dec05caba0e3f633431ad' 'ltl'
Fetch 'redist.zip' "$ltl/VC-LTL.Redist.Dlls.zip" 'e4206e62d66e105ca6703a264dee45cb49a1ea36af0ec69efbcfb76f5bc6f05d' 'redist'
Fetch 'LTL-LICENSE.txt' 'https://raw.githubusercontent.com/Chuyu-Team/VC-LTL5/v5.3.1/LICENSE' `
    '84c677edb6b15ac6485a5352128787771ebbf740cf4b232987c99b9048931ff9'
Fetch 'yy.zip' 'https://github.com/Chuyu-Team/YY-Thunks/releases/download/v1.2.3/YY-Thunks-Objs.zip' `
    '4dc68ec8784e0afed7284e4393aec672873608161c3a5ae52faf618875d95b81' 'yy'
Fetch 'nsis.zip' 'https://downloads.sourceforge.net/project/nsis/NSIS%203/3.13/nsis-3.13.zip' `
    'ba63dffc4410ee89193e1cb5a41989991bd77c61068da17e3156d136b7b0b3d8' 'nsis'
$archive = 'tdlib-1.8.61-windows-x86_64.zip'
$pin = Get-Content "$PSScriptRoot\..\..\vendor\tdlib-rs\tdjson.sha256" | Where-Object { $_.EndsWith("  $archive") }
if (!$pin) { throw 'No pinned Windows TDLib archive' }
Fetch 'td.zip' "https://github.com/FedericoBruzzone/tdlib-rs/releases/download/v1.4.0/$archive" ($pin -split ' ')[0] 'td'
