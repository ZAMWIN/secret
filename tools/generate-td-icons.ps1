<#
.SYNOPSIS
  Generate tinted PNG icon variants from the vendored Telegram Desktop
  icon resources (read-only reference/) into assets/icons-td/, plus the
  matching Rust loader table crates/tg-ui/src/icons_td_generated.rs.

.DESCRIPTION
  Port-plan slice 0.3 (see docs/DESIGN.md). Source icons are monochrome
  alpha masks (@2x PNGs); variants replace RGB with a fixed tint and
  keep alpha, mirroring how tdesktop tints by palette colour at draw
  time. Variants: light #f5f5f5, muted #8fa3b8, accent #6ab3f3, and
  bubble tints msgin #182533 / msgout #2b5278 (bubble_tail only, plus
  a horizontally flipped copy for incoming bubbles).

  Provenance: derived from reference/tdesktop/Telegram/Resources/icons
  under GPLv3 + OpenSSL exception; see assets/icons-td/NOTICE.md and
  PORTING.md. Re-running regenerates the same files deterministically
  (verify with git status afterwards).

.EXAMPLE
  powershell -File tools/generate-td-icons.ps1
#>
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$srcBase = Join-Path $root "reference/tdesktop/Telegram/Resources/icons"
$outDir = Join-Path $root "assets/icons-td"
New-Item -ItemType Directory -Force -Path $outDir | Out-Null

Add-Type -AssemblyName System.Drawing

$variants = @{
    light  = [System.Drawing.Color]::FromArgb(0xF5, 0xF5, 0xF5)
    muted  = [System.Drawing.Color]::FromArgb(0x8F, 0xA3, 0xB8)
    accent = [System.Drawing.Color]::FromArgb(0x6A, 0xB3, 0xF3)
    msgin  = [System.Drawing.Color]::FromArgb(0x18, 0x25, 0x33)
    msgout = [System.Drawing.Color]::FromArgb(0x2B, 0x52, 0x78)
}

# Manifest: "subdir/name" -> output base "<subdir>_<name>".
$manifest = @(
    "menu/saved_messages", "menu/settings", "menu/archive", "menu/chats",
    "menu/groups", "menu/profile", "menu/pin", "menu/unpin", "menu/mute",
    "menu/unmute", "menu/read", "menu/delete", "menu/info", "menu/search",
    "menu/lock", "menu/download", "menu/storage", "menu/stickers",
    "menu/emoji", "menu/faq", "menu/edit", "menu/night_mode",
    "menu/reply", "menu/copy", "menu/forward", "menu/link", "menu/select",
    "menu/add_account", "menu/calls_receive", "menu/phone",
    "settings/notifications", "settings/advanced", "settings/chat",
    "settings/folders", "settings/lock", "settings/battery",
    "settings/language", "settings/download", "settings/archive",
    "settings/account", "settings/user", "settings/sound",
    "settings/night", "settings/palette", "settings/pin",
    "settings/interface_scale",
    "folders/folders_all", "folders/folders_group",
    "folders/folders_channels", "folders/folders_bots",
    "folders/folders_book", "folders/folders_favorite",
    "folders/folders_custom", "folders/folders_cat",
    "dialogs/dialogs_menu", "dialogs/dialogs_pinned",
    "dialogs/dialogs_mute", "dialogs/dialogs_channel",
    "dialogs/dialogs_chat", "dialogs/dialogs_bot",
    "chat/input_attach", "chat/input_record"
)

function Tint-Bitmap([System.Drawing.Bitmap]$src, [System.Drawing.Color]$tint, [bool]$flip) {
    $w = $src.Width; $h = $src.Height
    # tdesktop icon PNGs are luminance masks: fully opaque, glyph
    # encoded as white-on-black luminance (alpha would tint the
    # whole square — the owner-screenshot white-box bug). When the
    # source is (near-)fully opaque, derive alpha from luminance;
    # genuinely transparent sources keep their alpha channel.
    $opaque = 0
    for ($y = 0; $y -lt $h; $y++) {
        for ($x = 0; $x -lt $w; $x++) {
            if ($src.GetPixel($x, $y).A -eq 255) { $opaque++ }
        }
    }
    $useLuminance = ($opaque -gt 0.9 * $w * $h)
    $dst = New-Object System.Drawing.Bitmap($w, $h, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    for ($y = 0; $y -lt $h; $y++) {
        for ($x = 0; $x -lt $w; $x++) {
            $sx = if ($flip) { $w - 1 - $x } else { $x }
            $p = $src.GetPixel($sx, $y)
            $alpha = $p.A
            if ($useLuminance) {
                $alpha = [int](0.2126 * $p.R + 0.7152 * $p.G + 0.0722 * $p.B)
            }
            $c = [System.Drawing.Color]::FromArgb($alpha, $tint.R, $tint.G, $tint.B)
            $dst.SetPixel($x, $y, $c)
        }
    }
    return $dst
}

$generated = @()
function Emit-Variant([string]$srcPath, [string]$outBase, [string]$variantName, [bool]$flip) {
    $bmp = [System.Drawing.Bitmap]::FromFile($srcPath)
    try {
        $tinted = Tint-Bitmap $bmp $variants[$variantName] $flip
        $outName = if ($outBase -match "flip$") { "${outBase}__${variantName}.png" } else { "${outBase}__${variantName}.png" }
        $tinted.Save((Join-Path $outDir $outName), [System.Drawing.Imaging.ImageFormat]::Png)
        $tinted.Dispose()
        $script:generated += $outName.Substring(0, $outName.Length - 4)
        Write-Output "generated $outName"
    }
    finally { $bmp.Dispose() }
}

foreach ($item in $manifest) {
    $src = Join-Path $srcBase ($item -replace "/", "\")
    $src2x = "${src}@2x.png"
    if (-not (Test-Path $src2x)) { throw "missing source icon: $src2x" }
    $base = ($item -replace "/", "_")
    foreach ($v in @("light", "muted")) {
        Emit-Variant $src2x $base $v $false
    }
}

# Bubble tails: tinted per bubble colour, plus flipped for incoming.
$tailSrc = Join-Path $srcBase "bubble_tail@2x.png"
Emit-Variant $tailSrc "bubble_tail" "msgout" $false
Emit-Variant $tailSrc "bubble_tail" "msgin" $false
Emit-Variant $tailSrc "bubble_tail_flip" "msgout" $true
Emit-Variant $tailSrc "bubble_tail_flip" "msgin" $true

$lines = @(
    "// @generated by tools/generate-td-icons.ps1 - do not edit by hand.",
    "match name {"
)
foreach ($g in ($generated | Sort-Object -Unique)) {
    $lines += "    `"$g`" => Some(iced::widget::image::Handle::from_bytes(&include_bytes!(`"../../../assets/icons-td/$g.png`")[..])),"
}
$lines += "    _ => None,"
$lines += "}"
$outRs = Join-Path $root "crates/tg-ui/src/icons_td_generated.rs"
[IO.File]::WriteAllLines($outRs, $lines)
Write-Output "wrote $outRs ($($generated.Count) variants)"
