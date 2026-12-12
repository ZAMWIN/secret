# Design — converging on the familiar Telegram Desktop look

Single home for visual parity facts. Palette/metrics sourced from the
vendored tdesktop tree + its shipped themes, not from taste; see
[PORTING.md](../PORTING.md) for provenance rules. Status words follow
[AGENTS.md](../AGENTS.md) conventions (`Auto` / `Manual-pending`).

Owner direction 2026-12-12: Phase B/C and ADR 0012 phase 2 (tray) are
**skipped for now**; design rework comes next. This file is the written
plan — no code changes until the owner says «погнали».

## References (looked at 2026-12-12)

| Ref | What it shows | Link |
| --- | --- | --- |
| Official Desktop page | Light UI in a laptop mock; wallpaper = patterned doodle background, white bubbles, composer `📎 … ☺ Send` | https://desktop.telegram.org/ (`/img/td_laptop.png`, downloaded to `docs/design-refs/01-official-td-laptop.png`, gitignored) |
| Wikimedia Commons, modern Desktop | Green doodle wallpaper, white bubbles with soft shadow, 34 px group avatars at the group's last bubble, coloured sender names, centred service pill («… joined the group»), ticks/views inside the bubble footer, reply quote bar inside bubble | https://commons.wikimedia.org/wiki/File:Telegram-on-Desktop-Screenshot.jpg |
| Wikimedia Commons, 2014 Desktop | Historical only (pre-folder, pre-night): proves wallpaper pattern + bottom composer shape are original, not new | https://commons.wikimedia.org/wiki/File:Telegram_Desktop_Screenshot.PNG |
| Solid Dark theme repo | Real tdesktop dark look: solid dark surfaces, outgoing bubbles lighter than incoming, green ticks, thin scrollbar, `📎 … ☺ 🎤/➤` composer row | https://github.com/MasterGroosha/telegram-soliddark-theme |
| Shipped night theme (local) | Source of truth for our palette, extracted from `reference/tdesktop/Telegram/Resources/night.tdesktop-theme` (`colors.tdesktop-theme` inside) | local read-only `reference/` |
| Theming reference (community) | Key→element map (`windowBg`, `msgInBg`, `dialogsBgActive`, …) for any future theme work | https://raw.githubusercontent.com/ZeusOfTheCrows/telegram-theming-reference/master/telegram-desktop-tdesktop-theme.md |

Wikimedia originals returned HTTP 429 to scripted downloads on
2026-12-12; they were viewed in the in-app browser instead. Local
copies, when present, live in `docs/design-refs/` and are gitignored
(reference material, not project assets).

## What already matches tdesktop (verified in code, do not churn)

- **Palette** (`crates/tg-ui/src/theme.rs` defaults): `windowBg #17212b`,
  `windowSubTextFg #708499`, `windowActiveTextFg #6ab3f3`,
  `msgInBg #182533`, `msgOutBg #2b5278`, `dialogsUnreadBg #4082bc`,
  `online #4dcd5e` — all equal to shipped `night.tdesktop-theme`.
- **Geometry**: dialog row 62 px / avatar 46 px
  (`layout-core::DIALOG_ROW_HEIGHT`, tdesktop `dialogsRowHeight`);
  bubbles max 430 / min 160, padding 11×8 (`ui/chat/chat.style`);
  group avatar 34 px; header 56 px; rail 60 px (configurable).

## Gaps — why it does not yet read as "that Telegram"

Ordered by visual weight. Each row: tdesktop → tg-rs today → file.

1. **Chat wallpaper.** tdesktop paints a subtle tiled doodle pattern
   over `historyBg` (`#0e1621` night); tg-rs feed is flat
   `chat_bg` → `crates/tg-ui/src/feed.rs`, shell chat container.
   This single flat field is the largest "not Telegram" signal.
2. **Selected dialog row is not highlighted.** tdesktop active row =
   `dialogsBgActive #2b5278` full-bleed; tg-rs `dialog_row` always
   paints `sidebar_bg` (selection invisible in the list) →
   `crates/tg-ui/src/sidebar.rs:284`.
3. **Folders are a left icon rail; tdesktop default is tabs.** Desktop
   folders sit as text tabs under the search field (left-rail mode is
   a settings option, icon+caption 60 px cells are our invention,
   closer to Telegram X). Active folder tab in tdesktop = bold text +
   underline accent, unread = small count next to the label →
   `crates/tg-ui/src/rail.rs`, `layout_config.rail_*`.
4. **Bubbles have no shadow and no real tail.** tdesktop: soft shadow
   (`msgOutShadow`/`msgInShadow`), tail notch on the group's last
   bubble, footer (time/ticks/views) inside the bubble at 12 px muted
   (`msgInDateFg #6d7f8f` / `msgOutDateFg #7da8d3`), sender name
   coloured per-peer at 13 px semibold. tg-rs: flat radius-16 box,
   4 px radius corner fake-tail, no shadow (Iced container shadow is
   available but unused on bubbles) → `theme.rs:90`, `feed.rs:862`.
5. **Composer is a flat bar, not the tdesktop pill.** tdesktop: input
   surface is a rounded field on the chat bg, emoji **inside-left**,
   attach **inside-right**, send/mic as a round accent button at the
   right edge. tg-rs: emoji (now text-presentation ☺︎) and paperclip
   are separate flat buttons on `header_bg`, send is a flat SVG →
   `crates/tg-ui/src/composer.rs`.
6. **Search field.** tdesktop: centred pill field, `windowBgOver`
   fill, magnifier left inside, clear × when non-empty, under the
   folder tabs. tg-rs: stock Iced `text_input` row with burger →
   `sidebar.rs:47`.
7. **Header chrome.** tdesktop: peer avatar 42 px at left of the
   title block, name 15 px semibold, status 13 px (blue when online),
   right icons phone/search/⋮, whole block opens the right profile
   panel. tg-rs: no avatar in header, name+status only, actions are
   text buttons → `shell.rs:2142` (`header`).
8. **Right profile panel missing as a surface.** In tdesktop clicking
   the header opens a 320-ish px right column (profile cover, info,
   shared media) that pushes/shrinks the chat; tg-rs has a profile
   overlay/panel launched from menus but no header avatar block →
   `shell.rs` profile panel.
9. **Menus/drawer.** tdesktop main menu = left drawer with cover
   header (avatar, name, phone), icon+label rows, Night-mode toggle
   pinned near the bottom, `menuBg #17212b`, soft shadow, 6 px radius,
   10 px item padding. tg-rs drawer exists (working actions only) but
   flat/unstyled rows → `shell.rs` (`drawer_panel`).
10. **Dialog-row micro-details.** tdesktop: name 15 px, preview
    14 px, date 12/13 px muted, unread badge = pill with 11 px text,
    muted chats get grey badge + bell glyph states, outgoing preview
    shows ✓/✓✓ ticks, verified badge after the name. tg-rs is close
    (13 px name) but badge is a square panel and ticks are absent →
    `sidebar.rs:191`.
11. **Scrollbar.** tdesktop `scrollBg` thumb appears on hover, 6 px,
    transparent track. tg-rs already themes this (`theme.rs:111`) —
    verify live, likely fine.
12. **Fonts.** No explicit family anywhere (`font_percent` scale only);
    both clients fall back to system UI fonts, so this is probably
    *not* a gap — do not touch unless screenshots say otherwise.

## Proposed slices (tests first, owner screenshot check after each)

1. **Feed wallpaper + bubble shadow/tail** — tile a generated subtle
   doodle pattern (drawn, not copied art; keep it a pure function of
   size, cache the raster) under the feed; add Iced shadow to bubble
   containers; footer colours split in/out (`#6d7f8f`/`#7da8d3`).
   Files: `feed.rs`, `theme.rs`. Test: pattern raster size/determinism,
   footer colour mapping. Risk: tiny-skia path — pattern must be a
   decoded raster/iced fill, never an undecodable handle (ADR 0011
   invariant).
2. **Selected-row highlight + badge pill** — active row bg
   `#2b5278`, badge pill radius, preview ticks for outgoing.
   Files: `sidebar.rs`, `theme.rs`. Test: row builder states.
3. **Composer pill** — rounded input surface `msgInBg`-raised on chat
   bg, emoji inside-left (SVG smiley asset instead of the ☺︎ glyph if
   one is vendored with provenance), attach inside-right, round send
   button appearing only with text, mic placeholder otherwise (honest:
   no recording in v0.1). Files: `composer.rs`.
4. **Folder tabs on top** — replace rail-as-default with horizontal
   tabs under search (All / Archived / folders, active = accent text +
   underline, unread count label); keep rail config as the alternate
   `rail_side` mode instead of deleting the layout config.
   Files: `rail.rs` → tabs view, `shell.rs` composition,
   `layout_config` defaults. This is the biggest structural slice —
   needs owner screenshot approval before merge.
5. **Header block + right profile panel** — avatar + semibold name +
   coloured status, click opens right-docked profile column.
   Files: `shell.rs`, `feed.rs` width interplay (chat shrinks).
6. **Drawer restyle** — cover header, icon rows, menu shadow.
   Files: `shell.rs`.

Explicitly **not** in this rework (owner said skip phases): tray/ADR
0012 phase 2, animated stickers, voice/video surfaces, stories/topics
bars, light theme, theme editor. Those return after parity.

## Open decisions for the owner

- Folder tabs on top (tdesktop default) vs keeping our left rail —
  slice 4 assumes tabs; rail stays available as a layout option.
- Wallpaper: generate a neutral doodle tile in-code, or ship a plain
  very-dark subtle gradient? (Generated tile recommended; copying
  tdesktop art needs provenance care per PORTING.md.)
- Composer send button: round accent circle (tdesktop) vs flat icon
  (current) — slice 3 assumes round accent.
