<#
.SYNOPSIS
  Check (default) or emit Rust token lines for tg-ui ThemeTokens defaults
  from the shipped Telegram Desktop night theme.

.DESCRIPTION
  Source of truth, in order:
    reference/tdesktop/Telegram/Resources/night.tdesktop-theme
      colors.tdesktop-theme  (key: #RRGGBB[AA] or alias-of-key, resolved)
      background.png          (1x1 history background pixel -> chat_bg)
  Fallback palette reference/lib_ui/ui/colors.palette is not consulted:
  the shipped night theme already contains the resolved night values.

  Mapping (theme.rs field -> night theme key):
    window_bg, rail_bg, sidebar_bg, header_bg  -> windowBg / dialogsBg
    chat_bg                                    -> background.png pixel
    rail_active -> sideBarBgActive, search_bg -> dialogsBgOver,
    dialog_active -> dialogsBgActive, in_bubble -> msgInBg,
    out_bubble -> msgOutBg, msg_in_date -> msgInDateFg,
    msg_out_date -> msgOutDateFg, date_pill_bg -> historyPinnedBg,
    text -> windowFg, muted -> windowSubTextFg, link -> windowActiveTextFg,
    unread_badge -> dialogsUnreadBg
  Intentionally unmapped (tg-rs blends, kept hand-set in theme.rs):
    accent, danger, online.

  -Check compares every mapped field against the `color!(...)` literal
  in crates/tg-ui/src/theme.rs and exits 1 on any mismatch.
  -Emit prints `field: color!(0x.., ..),` lines for mapped fields.

.EXAMPLE
  powershell -File tools/generate-theme-tokens.ps1
  powershell -File tools/generate-theme-tokens.ps1 -Emit
#>
param([switch]$Emit, [switch]$Day)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot

Add-Type -AssemblyName System.IO.Compression.FileSystem
$themeFile = if ($Day) { "day-blue.tdesktop-theme" } else { "night.tdesktop-theme" }
$themePath = Join-Path $root "reference/tdesktop/Telegram/Resources/$themeFile"
$zip = [IO.Compression.ZipFile]::OpenRead($themePath)
try {
    $colorEntry = $zip.Entries | Where-Object { $_.FullName -eq "colors.tdesktop-theme" }
    $reader = New-Object IO.StreamReader($colorEntry.Open())
    $colorText = $reader.ReadToEnd()
    $reader.Dispose()
    $bgEntry = $zip.Entries | Where-Object { $_.FullName -eq "background.png" }
    $bgStream = $bgEntry.Open()
    $bgTmp = Join-Path $env:TEMP "tg-night-bg-pixel.png"
    $fs = [IO.File]::Create($bgTmp)
    $bgStream.CopyTo($fs)
    $fs.Dispose()
    $bgStream.Dispose()
}
finally { $zip.Dispose() }

$raw = @{}
foreach ($line in ($colorText -split "`r?`n")) {
    $t = ($line -split "//")[0].Trim()
    if ($t -match "^([A-Za-z0-9_]+):\s*(#[0-9a-fA-F]{6,8}|[A-Za-z0-9_]+)\s*;$") {
        $raw[$Matches[1]] = $Matches[2]
    }
}

# Fallback palette (lib_ui colors.palette) for keys the shipped
# theme leaves to fallbacks (day themes do this for several keys).
$palette = @{}
$palettePath = Join-Path $root "reference/lib_ui/ui/colors.palette"
foreach ($line in (Get-Content $palettePath)) {
    $t = ($line -split "//")[0].Trim()
    if ($t -match "^([A-Za-z0-9_]+):\s*(#[0-9a-fA-F]{6,8}|[A-Za-z0-9_]+)\s*;$") {
        $palette[$Matches[1]] = $Matches[2]
    }
}

function Resolve-Color([string]$key) {
    $v = $raw[$key]
    if (-not $v) { $v = $palette[$key] }
    if (-not $v) { throw "theme key missing in theme and palette: $key" }
    if ($v -like "#*") { return $v.Substring(0, 7).ToUpperInvariant() }
    if ($raw.ContainsKey($v)) { return Resolve-Color $v }
    $pv = $palette[$v]
    if ($pv -like "#*") { return $pv.Substring(0, 7).ToUpperInvariant() }
    return Resolve-Color $v
}

Add-Type -AssemblyName System.Drawing
$bmp = [System.Drawing.Bitmap]::FromFile($bgTmp)
$px = $bmp.GetPixel(0, 0)
$bmp.Dispose()
$bgHex = "#{0:X2}{1:X2}{2:X2}" -f $px.R, $px.G, $px.B

$map = [ordered]@{
    window_bg     = (Resolve-Color "windowBg")
    chat_bg       = $bgHex
    rail_bg       = (Resolve-Color "windowBg")
    rail_active   = (Resolve-Color "sideBarBgActive")
    search_bg     = (Resolve-Color "dialogsBgOver")
    dialog_active = (Resolve-Color "dialogsBgActive")
    sidebar_bg    = (Resolve-Color "dialogsBg")
    header_bg     = (Resolve-Color "windowBg")
    in_bubble     = (Resolve-Color "msgInBg")
    out_bubble    = (Resolve-Color "msgOutBg")
    msg_in_date   = (Resolve-Color "msgInDateFg")
    msg_out_date  = (Resolve-Color "msgOutDateFg")
    date_pill_bg  = (Resolve-Color "historyPinnedBg")
    text          = (Resolve-Color "windowFg")
    muted         = (Resolve-Color "windowSubTextFg")
    link          = (Resolve-Color "windowActiveTextFg")
    unread_badge  = (Resolve-Color "dialogsUnreadBg")
}

if ($Emit) {
    foreach ($k in $map.Keys) {
        $hex = $map[$k]
        $r = $hex.Substring(1, 2); $g = $hex.Substring(3, 2); $b = $hex.Substring(5, 2)
        Write-Output ("            {0}: color!(0x{1}, 0x{2}, 0x{3})," -f $k, $r.ToLower(), $g.ToLower(), $b.ToLower())
    }
    exit 0
}

$themeRs = Get-Content (Join-Path $root "crates/tg-ui/src/theme.rs") -Raw
$fail = 0
foreach ($k in $map.Keys) {
    $expected = $map[$k]
    if ($themeRs -match "(?m)^\s*$k`: color!\(0x([0-9a-fA-F]+),\s*0x([0-9a-fA-F]+),\s*0x([0-9a-fA-F]+)\)") {
        $actual = "#{0}{1}{2}" -f $Matches[1].PadLeft(2, "0"), $Matches[2].PadLeft(2, "0"), $Matches[3].PadLeft(2, "0")
        $actual = $actual.ToUpperInvariant()
        if ($actual -ne $expected) {
            Write-Output "MISMATCH $k theme.rs=$actual night=$expected"
            $fail = 1
        } else {
            Write-Output "OK $k $actual"
        }
    } else {
        Write-Output "MISSING $k (no color! literal in theme.rs)"
        $fail = 1
    }
}
Write-Output "UNMAPPED (hand-set in theme.rs): accent, danger, online"
exit $fail
