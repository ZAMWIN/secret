# Editable app icons

Replace a file in place. Keep its name, canvas size, padding and transparent background.

| Where to start | Source files |
| --- | --- |
| Message menu | `png/menu_reply.png`, `menu_copy.png`, `menu_forward.png`, `menu_select.png`, `menu_link.png`, `menu_edit.png`, `menu_delete.png` |
| Chat menu | `png/menu_profile.png`, `menu_read.png`, `menu_pin.png`, `menu_unpin.png`, `menu_mute.png`, `menu_unmute.png`, `menu_archive.png`, `menu_storage.png` |
| Folders, chat list and settings | `png/folders_folders_*.png`, `png/dialogs_dialogs_*.png`, `png/settings_*.png` |
| Message composer | `svg/send.svg`, `svg/mic.svg`, `svg/paperclip.svg`, `svg/smile.svg` |
| Header and navigation | `svg/search.svg`, `svg/info.svg`, `svg/menu.svg`, `svg/pencil.svg` |

PNG files cover the full tint table, including spare glyphs. Draw one shape using alpha for coverage. The generator supplies the colours and mirrors `bubble_tail.png`. SVGs keep their `viewBox`. Some controls apply a theme colour. A `-fill` suffix marks an active variant.

From the repository root, run

```powershell
powershell -ExecutionPolicy Bypass -File tools/generate-td-icons.ps1
cargo run -- --mock
```

The generator reads this directory and writes the [tinted variants](../icons-td/) and Rust table. Existing SVG edits need only a rebuild. Both formats ship inside the executable.

The starting PNGs are alpha masks derived from Telegram Desktop [with attribution](../icons-td/NOTICE.md). For the SVG sources see the [Runeicons notice](../icons/NOTICE.md).
