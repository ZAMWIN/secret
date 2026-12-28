# Design — converging on the familiar Telegram Desktop look

Single home for visual parity facts. Palette/metrics sourced from the
vendored tdesktop tree + its shipped themes, not from taste; see
[PORTING.md](../PORTING.md) for provenance rules. Status words follow
[AGENTS.md](../AGENTS.md) conventions (`Auto` / `Manual-pending`).

Owner direction 2026-12-12: Phase B/C and ADR 0012 phase 2 (tray) are
**skipped for now**; design rework comes next. This file is the written
plan — no code changes until the owner says «погнали».

> **Superseded (2026-12-13):** the owner directed "do all tracks, I
> will look later" — the port Tracks 0–4, light theme and tray phase 2
> are implemented (see status lines at «Proposed slices» and the
> corrected port plan). The 2026-12-12 deferral above is historical;
> live verification is Manual-pending (T14–T19, plus T20).

## Planned graphics settings

In Settings → Performance → Graphics, place **Renderer** above **Graphics API**.
Show the second control only for wgpu and list [platform options](ROADMAP.md#graphics-api-selection).
Label changes that require a restart. Show what is running now separately,
including the reason if the application fell back to software rendering.

## Owner screenshots — the exact target (2026-12-12, test/prod account)

Owner's own Telegram Desktop 7.5.3 x64, Night Mode, interface scale
125%, screenshots taken 23:03–23:06, placed by the owner in the
project `reference/` folder (`reference/Снимок экрана 2026-12-12
23*.png`; read-only tree, copies renamed
`docs/design-refs/owner-1..5.png`, gitignored). These are the
«точь-в-точь» target, ahead of any web reference below. The same
folder also holds two collected light-theme references:

| File | Screen | Exact facts taken from it |
| --- | --- | --- |
| `reference/preview.png` | Official Desktop promo shot (light, nebula wallpaper) | Header: bold name + grey member/online status, magnifier + ⋮ at right; bubbles white with soft shadow + tail notch at the group's last bubble, coloured sender name (semibold) inside, footer time bottom-right inside bubble; group avatar at bottom-left of the sender's bubble group; file bubble with big accent download circle; sticker inline with no bubble; composer = flat bar (attach left, muted placeholder, outline smiley + mic right), **not** a floating pill; selected dialog row full accent-blue, pin glyph bottom-right, group glyph before name, green `✓✓` before date on outgoing-read rows, blue sender/media prefixes in previews |
| `reference/image (1).png` | Live Desktop, light green doodle wallpaper | Far-left folder rail with icon+caption (confirms rail in current Desktop); selected row accent-blue; date pill centred («18 июля», muted pill); reactions pill attached under a bubble; outgoing bubble pale green; composer flat bar again (attach left, smiley/mic right) |

| File | Screen | Exact facts taken from it |
| --- | --- | --- |
| `owner-5.png` | Main window, no chat open | Left filter rail 72 px logical (`windowFiltersWidth` in tdesktop `window.style`): icon+caption cells, active cell `sideBarBgActive #25303e` with blue icon/label, inactive muted; search = inset pill, radius full, bg `#202b36`-ish, muted target/new-chat icon at right inside; dialog rows: name semibold, verified badge after name, date muted right, preview muted, `✓✓` + blue `Open` pill on the bot row; empty chat area = flat `sideBarBg #0e1621` (pixel-checked: 14,22,33 on ~99% of samples) with centred pill «Select a chat to start messaging» |
| `owner-1.png` / `owner-3.png` | Main menu drawer open | Drawer over the chat list, `mainMenuWidth 274px`: avatar + name + blue «Set Emoji Status» + chevron, account rows with grey-blue pill counters, `+ Add Account`, icon rows (My Profile … Night Mode + blue toggle), muted footer «Telegram Desktop / Version 7.5.3 x64 – About» |
| `owner-2.png` | Settings modal | Centred card (radius ~12, shadow, bg `windowBg`), header «Settings» + search/⋮/× icons, profile block (72 px avatar, name, muted phone/@, blue QR icon), icon rows, dividers, blue «English» value, interface-scale slider (blue knob/track, «125%» blue) with blue toggle, Premium/Stars/Business/Gift rows |
| `owner-4.png` | Proxy settings modal | Centred card, blue filled checkbox (rounded, white ✓), radio rings with blue dot for the active route, muted info block, per-row ⋮, blue «online» / muted «checking…» status lines, thin scrollbar, footer text buttons «Close» / «Add proxy» in accent blue |

Owner decisions recorded 2026-12-12: **keep the left folder rail**
(also matches 7.5.3 default, see above — the earlier «tabs on top»
assumption is superseded); composer = pill + round accent send
button. Wallpaper: generated doodle was picked before these
screenshots were reviewed — the owner's night screenshots prove the
target background is flat `#0e1621`, so the doodle slice is
**cancelled unless the owner re-confirms it** (flat already matches).

| `owner-6.png` (`reference/…231518.png`, added by owner minutes later) | Night, Saved Messages open | Header bar `windowBg`, semibold title left, muted magnifier/panel/⋮ right (no avatar for Saved); chat bg flat `#0e1621`; date = centred pill («December 12», `#1b2734` bg, muted 12–13 px text); outgoing bubbles `msgOutBg` with a real tail notch on the group's last bubble bottom-right, footer inside: time `msgOutDateFg #7da8d3` + blue double tick; **composer = flat bar** `windowBg` with top divider: ghost paperclip left inside the bar, muted «Write a message…», ghost smiley + ghost mic right — no pill field, no boxed buttons. Selected sidebar row `dialogsBgActive` with lightened preview; bot row shows glyph + `✓✓` + blue «Open» pill |

All feed/composer references are now present (night owner shot +
light geometry refs). Composer decision resolved by evidence:
**flat bar**, ghost icons; the round accent send button replaces
the mic only when text is present (tdesktop behaviour; not visible
in the empty-composer shot — verify live in slice 3).

Our current app for comparison (`ours-compare-2118.png`, 21:18):
square grey search field touching edges, 60 px rail with loud solid
accent active cell, no selected-row highlight, 13 px dialog names,
square unread badge, no verified badge, header without avatar,
flat square composer (attach box / grey field / colour-emoji button /
square send), date as bare text. Each maps to a gap below.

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
  group avatar 34 px; header block with peer avatar 42; rail 72 px
  default (configurable, tdesktop `windowFiltersWidth`).

## Gaps — why it does not yet read as "that Telegram"

> **Historical (2026-12-12):** the numbered list below was written
> before the port tracks. Items 2, 3, 6, 7, 8, 9, 10 landed via
> Tracks 0–2 (selected-row highlight, 72 px rail, search pill, header
> avatar block, right-docked profile, drawer restyle, verified badge +
> preview ticks); item 4's tail landed (0.4), shadow remains partial.
> Current remaining gaps are listed at the end of this section.

Ordered by visual weight. Each row: tdesktop → tg-rs today → file.

1. **Chat wallpaper — already exact in night.** Owner's 7.5.3 night
   screenshots: flat `#0e1621` (matches the shipped 1×1
   `background.png`); doodle patterns belong to light/custom
   backgrounds. tg-rs `chat_bg #0e1621` already matches — do not
   churn. (Earlier doodle pick superseded by owner screenshots.)
2. **Selected dialog row is not highlighted.** tdesktop active row =
   `dialogsBgActive #2b5278` full-bleed; tg-rs `dialog_row` always
   paints `sidebar_bg` (selection invisible in the list) →
   `crates/tg-ui/src/sidebar.rs:284`.
3. **Folder rail styling/width.** 7.5.3 default *is* the left rail
   (owner chose to keep it), but ours is 60 px with a loud solid
   accent active cell; tdesktop: 72 px (`windowFiltersWidth`),
   active cell `sideBarBgActive #25303e`, blue icon+label, inactive
   muted, icon 22 px + caption below →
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

Status 2026-12-12: slices 1–5 implemented (`c4a6b72`, `0523c23`,
`2004c5c`, `8898fd7`, `366fbae`); owner screenshot check on test DC
is Manual-pending. Proxy modal card and drawer cover identity were
cut for lack of honest data surfaces (see PROGRESS).
Status 2026-12-13: the corrected port plan below superseded the
M-ordering for execution — Tracks 0–3 implemented, Track 4 light
theme + tray implemented, remaining gated items listed at the end
of the port-plan section; owner live checks T14–T19 pending.

1. **Rail + search pill + selected row** (owner-5 exact) — rail
   60→72 px default, active cell `#25303e` + blue icon/label, search
   as inset pill (radius full, `#202b36`, target icon right inside),
   selected dialog row `dialogsBgActive #2b5278`, badge pill
   (`dialogsUnreadHeight 19`/padding 5), dialog name 15 px.
   Files: `rail.rs`, `sidebar.rs`, `theme.rs`, `layout_config.rs`.
   Tests: token/builders for active vs inactive states.
2. **Bubble shadow/tail + footer colours** — Iced shadow on bubble
   containers, footer colours split in/out
   (`msgInDateFg #6d7f8f` / `msgOutDateFg #7da8d3`, 13 px), date pill
   as a centred pill (`#1b2734`, radius full), blue double tick in
   the outgoing footer (owner-6). Files: `feed.rs`, `theme.rs`.
3. **Composer flat bar** (owner-6 exact) — bar `windowBg` with top
   divider on the chat bg, ghost paperclip left, transparent input,
   ghost smiley + mic right; mic becomes the round accent send
   button only with text. Files: `composer.rs`. (Earlier pill pick
   superseded by owner screenshots.)
4. **Drawer + Settings/Proxy modal cards** (owner-1/2/4 exact) —
   drawer 274 px restyle (account rows, icon rows, toggle, footer
   version/About); Settings and Proxy as centred radius-12 shadow
   cards with the observed rows (functional subset only: existing
   settings/proxy actions, no decorative dead rows). Files:
   `shell.rs`, `theme.rs` (card style + toggle/slider styles).
5. **Header block + right profile panel** — avatar + semibold name +
   coloured status, click opens right-docked profile column.
   Files: `shell.rs`, `feed.rs` width interplay (chat shrinks).

Explicitly **not** in this rework (owner said skip phases): tray/ADR
0012 phase 2, animated stickers, voice/video surfaces, stories/topics
bars, light theme, theme editor. Those return after parity.

> Superseded 2026-12-13: tray phase 2 and light theme landed under the
> owner's all-tracks direction (live Manual-pending). Animated
> stickers/in-app playback still need a dep-policy decision; theme
> editor remains Phase C.

## Decisions

- Folders: **keep left rail** (owner, 2026-12-12) — also the 7.5.3
  default in the owner's screenshots.
- Composer: **flat bar + round accent send when text present**
  (owner-6 night screenshot; earlier pill pick superseded).
- Wallpaper: **flat `#0e1621`** per owner's night screenshots
  (doodle pick superseded; revisit only for a future light theme).

Open: none for design facts — owner night open-chat shot is in
`reference/` (owner-6). The slice order in «Proposed slices» and the
corrected port plan were executed 2026-12-13 (Tracks 0–4 in code);
owner live verification (T14–T20) and screenshot diffs are
Manual-pending. Remaining visual gaps are listed after the port plan.

## Can the tdesktop design be imported wholesale?

No direct import exists: Telegram Desktop is Qt/C++ with custom
widgets and its own renderer; tg-rs is Iced/Rust with a different
widget tree, text stack and retained-mode model. Nothing from
tdesktop links or embeds into this client. What *can* be ported —
and is the executed route since slice 1 — is systematic and
verifiable against the read-only `reference/tdesktop` tree:

- **Tokens**: colours from the shipped `.tdesktop-theme` palettes
  (`night.tdesktop-theme` is already the source of
  `theme.rs` defaults; a generator script could pin them instead of
  hand copies).
- **Metrics**: sizes/spacing from the `.style` files (62 px rows,
  72 px filters, 274 px menu, 19 px badges, …).
- **Structure**: three-column layout, modal cards with back-arrow
  page stacks, menus anchored to their buttons — reimplemented as
  Iced views, checked screenshot-by-screenshot against the owner's
  7.5.3 captures.
- **Icons**: a subset of glyphs ported with provenance recorded in
  [PORTING.md](../PORTING.md) (GPLv3 + OpenSSL-exception terms);
  today the set is Runeicons (Apache-2.0) plus one hand-drawn
  smiley, which already diverges from tdesktop's icon art.

«Полный дизайн» therefore means finishing this port surface by
surface (the modal slices below), not importing the Qt UI.

## Modal windows like the original (owner direction 2026-12-13)

Owner screenshots of 7.5.3: header ⋮ menu (icon rows, anchored
top-right), Settings → Advanced and Settings → Notifications and
Sounds as centred modal cards with a back arrow, section headers in
accent blue, icon+label rows with a value/toggle/slider/checkbox at
the right edge. Our panels today are flatter (text rows, one page).
Plan, tests first, one commit per slice, owner screenshot check
after each; only backed functionality gets rows (honesty rule):

- **M1 — common controls**: pill toggle switch, slider and checkbox
  widgets matching the owner screenshots (blue when on), plus a
  `modal_card` scaffold (back arrow + title + ×). Files:
  `theme.rs`/`shell.rs` helpers. No behaviour change.
- **M2 — multi-page Settings modal**: root page (profile-less
  header, rows into pages) → Notifications and Sounds (only our
  real notification-adjacent prefs, honestly labelled), Chat
  Settings (font scale slider, send-by-enter, sender avatars, view
  counters — existing prefs), Advanced (connection type → proxy
  modal via `get_proxies`/`edit_proxy`/`remove_proxy` from the
  pinned schema, storage cap + measured sizes, auto-download
  toggles). Files: `shell.rs` settings rework, `td_real` proxy
  calls + cookbook rows in the same change.
- **M3 — Folders window**: rail Edit opens a manager over
  `State.folders` (create/edit/delete/reorder via
  `create_chat_folder`/`edit_chat_folder`/`delete_chat_folder`/
  `reorder_chat_folders`, counts via `get_chat_folder_chat_count`),
  replacing the current «not available yet» notice. Folder CRUD is
  account-mutating: implement behind the modal with confirmations,
  live-verify Manual-pending (owner operates on test DC first).
- **M4 — header ⋮ menu parity + pinned-message bar**: add backed
  original items (Clear history via `delete_chat_history`, Delete
  chat via `delete_chat`, both behind confirm modals, danger-red
  row) and the pinned-message strip under the header
  (`get_chat_pinned_message`; pin/unpin from the message menu via
  `pin_chat_message`/`unpin_chat_message`). Post Story / polls /
  wallpaper / export stay out until backed.
- **M5 — About/Search as modal cards**: About becomes a centred
  card (investigate the 0 B sizes in the owner screenshot —
  `measure_files_bytes` on the test-DC dirs; possibly stale task
  result), in-chat search panel restyled from the plain grey box
  to a card row.

Explicitly not in M1–M5: tray/notifications surfaces (ADR 0012
phase 2 still owner-gated), stories, polls, calls, light theme.

## Porting tdesktop code module-by-module — feasibility (2026-12-13)

Owner question: take the original code and rewrite/port it under
our architecture? Verdict: **yes — that is the only way, and it is
what the existing slices already do.** A line-by-line translation
does not exist: tdesktop widgets are Qt objects with
`paintEvent`/`resizeEvent` lifecycles, a custom painter/renderer
and an animation framework; Iced widgets are retained-mode
declarative views with tiny-skia/wgpu underneath. What transfers
faithfully is everything *except* the widget code itself:

**Measured scale** (read-only tree, 2026-12-13):
tdesktop UI areas total ~470k lines (`history/` 169k, `boxes/`
123k, `ui/` 93k, `info/` 65k, `settings/` 45k, `window/` 36k,
`dialogs/` 34k, `chat_helpers/` 27k, `media/` 58k, `calls/` 38k —
the last two largely out of v0.1 scope) plus `lib_ui` 81k lines of
base widgets, and 76 `.style` files (19k lines) that code-generate
every metric. Our entire `tg-ui` is 14 files / 7.8k lines. A
full-surface port is therefore a person-months rewrite of the
needed subset, done slice-by-slice with screenshot diffs — not a
one-shot conversion. The daily-driver core already built is the
small centre; the long tail is settings/info/boxes depth (M-slices
above).

| tdesktop layer | Transfers to tg-rs as | Status |
| --- | --- | --- |
| `lib_ui/ui/colors.palette` + shipped `.tdesktop-theme` files | `theme.rs` tokens (colours already equal to night values) | Hand-copied; candidate P2 generator below |
| `*.style` structs (margins/pixels/fonts/icons) | Layout constants (`layout-core`, `layout_config`, feed/sidebar metrics) | Hand-transcribed per slice, cited in PORTING.md |
| Pure algorithms (`ui/text/format_values`, wrap/bubble geometry in `ui/chat`) | `layout-core` functions with tests | Already ported with citations (PORTING.md rows) |
| `lib_ui` widgets (`checkbox`, `buttons`, `dropdown_menu`, sliders) | Behaviour/state specs reimplemented as Iced widgets | M1 |
| `dialogs/`, `history/`, `window/` screens | Iced views (`sidebar`, `feed`, `composer`, `shell`) | Slices 1–5 done; details continue per screenshot diff |
| `Resources/icons` (2,807 tinted PNGs, 3 scales) | Tinted raster subsets generated per need (e.g. `bubble_tail` — see `chat_style.style` `historyBubbleTail*` icons tinted by bubble colour) | Candidate P3; Runeicons set in use today |
| `Resources/emoji` webp sprite sets + emoji data | Data port (sprite slicing by their index tables) | Phase C candidate; system-font emoji today |
| Qt platform/paint/animation (incl. rlottie `.tgs`) | Nothing — Iced/tiny-skia own this layer | Animated stickers stay Phase B with our own decoder |

Ranked first port candidates (small, visible, low risk):

- **P1 — real bubble tail**: tint `bubble_tail.png` (and its
  horizontal flip) per bubble colour and draw it at the group-last
  corner, replacing the radius-corner fake from slice 2. Asset
  provenance goes in PORTING.md/NOTICE (GPLv3 ported asset).
- **P2 — palette generator**: a `tools/` script that parses
  `lib_ui/ui/colors.palette` + `night.tdesktop-theme` and emits/
  checks `theme.rs` defaults, killing hand-copy drift. Test asserts
  generated == handwritten tokens.
- **P3 — tinted icon subsets**: a script generating tinted PNG
  variants (muted/accent/white) from `Resources/icons` alpha masks
  for the glyphs the M-slices need (menu/settings/folder icons),
  committed under `assets/` with NOTICE entries. Runeicons
  (Apache-2.0) stays where its glyphs already match.

License: ported code/assets remain GPLv3 + OpenSSL exception,
cited per-file in PORTING.md (owner-confirmed 2026-12-12); this
project's declared GPL-3.0-or-later text is unchanged.

## Corrected port plan (owner 2026-12-13: scale irrelevant — port by module)

Supersedes the M1–M5 ordering above. Principle: every slice names
the tdesktop source paths it ports, lands a PORTING.md row in the
same commit, asserts generated/transcribed values by test, and
passes an owner screenshot diff against the 7.5.3 night captures
in `reference/` (new captures requested when a screen is not yet
covered). Only backed functionality gets rows.

### Track 0 — foundation ports

- **0.1 Palette generator (P2)** — `tools/` script parses
  `lib_ui/ui/colors.palette` + shipped `night.tdesktop-theme` and
  emits/checks `theme.rs` token defaults; test pins generated ==
  handwritten. Kills hand-copy drift for every later slice.
- **0.2 Own-profile data** — `getMe` (api.tl:10505, generated
  `get_me`) at bootstrap → `Delta::Me` + `State.me` (name, username,
  phone, photo). Prerequisite for exact drawer cover and Settings
  root profile block; today State has no own-profile fields.
- **0.3 Icon tint pipeline (P3)** — script generates tinted PNG
  variants (muted/accent/white) from `Resources/icons` alpha masks
  into `assets/icons-td/` with NOTICE + PORTING rows; first batch:
  menu/settings/folder/chat glyphs the tracks below consume.
- **0.4 Bubble tail (P1)** — tinted `bubble_tail` (+flip) from
  `ui/chat/chat_style.style` `historyBubbleTail*` icons drawn at
  group-last corners in `feed.rs`; radius-corner fake removed.

### Track 1 — lib_ui widget ports (behaviour + metrics, reimplemented in Iced)

- **1.1 Buttons** (`lib_ui/ui/widgets/buttons.*`, `basic.styl`
  button styles) → shared icon/round button styles in `theme.rs`.
- **1.2 Checkbox + toggle** (`lib_ui/ui/widgets/checkbox.*` +
  tdesktop settings toggles) → Iced controls for all settings rows.
- **1.3 Sliders** (`lib_ui` sliders, `ui/widgets/continuous_sliders.*`)
  → font-scale and future volume sliders.
- **1.4 Dropdown menu** (`lib_ui/ui/widgets/dropdown_menu.*`) →
  anchored card menus (chat ⋮ done in slice 4-fix; message menu next).

### Track 2 — screens, ported by tdesktop module

- **2.1 `window/window_main_menu.*`** — drawer completion: cover
  with own avatar/name (0.2), ported icons (0.3), footer
  version/About. Multi-account rows stay out (Phase C); Night Mode
  row omitted (dark-only client — a dead row would lie).
- **2.2 `dialogs/*`** — row completion (verified badge, preview
  ticks, draft/mute states), search behaviour, folder icons from
  `ChatFolderInfo.icon` via 0.3, rail Edit → Track 3.
- **2.3 `history/*` + `chat_helpers/*`** — pinned-message bar
  (`getChatPinnedMessage`), service pills, reactions placement,
  message-menu backed subset, composer completion (emoji panel
  structure; sprite data is Track 4).
- **2.4 `settings/sections/*`** — multi-page modal ported section
  by section in 7.5.3 order: main (builder/root from
  `settings/settings_builder.*` + `settings/sections/`), Chat
  Settings, Notifications and Sounds (honest subset mapped to real
  prefs + ADR 0012 state), Advanced (connection/proxy box, storage,
  downloads). Back-arrow page stack scaffold from
  `settings/settings_intro.*` patterns.
- **2.5 `info/profile/*`** — right column port: cover, info rows
  (username/phone/bio already in `State.profile`), shared-media
  section honest-empty until Phase B media surfaces exist.
- **2.6 `boxes/*` used surfaces** — proxy settings box (owner-4
  shot; `getProxies`/`editProxy`/`removeProxy`), confirm boxes
  (clear-history/delete-chat from 2.3's menu), About as modal card
  (incl. fixing the 0 B sizes from the owner About screenshot).

### Track 3 — folders manager

`settings/settings_folders.*` + `ui/widgets/chat_filters_tabs_*`:
list/create/edit/delete/reorder custom folders
(`createChatFolder`/`editChatFolder`/`deleteChatFolder`/
`reorderChatFolders`/`getChatFolderChatCount`, cookbook candidates
table) in a modal window; rail Edit opens it. Account-mutating —
confirmations in-box, live verification Manual-pending on test DC.

### Track 4 — after core parity (owner-gated, existing phases)

Emoji sprite data port (`Resources/emoji` sets), media viewer and
animated stickers (Phase B), light theme via the P2 generator
(`day-blue` palette becomes nearly free), stories/topics/multi-
account/widgets from Phase C. Light theme and tray/notifications
(ADR 0012 phase 2) were implemented 2026-12-13 under the owner's
all-tracks direction; live verification Manual-pending.

### Remaining visual gaps (2026-12-13, current)

- Bubble tail: protruding tip fidelity pending owner screenshot diff.
- Verified badge for groups/channels needs full-info calls (today:
  user path only).
- Shared-media section in the profile dock (honest-empty until media
  surfaces exist).
- Message-menu dropdown port (Track 1.4) partial — menu is a backed
  subset beside the header, not the anchored dropdown.
- Service pills in the feed.
- Day-theme wallpaper (flat color today; optional, owner decision).
- Saved Messages monoforum sub-chats/preview («Open Chat» bar) and the
  global-search tabbed surface from the owner's 7.5.3 spec are not
  ported (current: flat Saved chat; merged Ctrl+F search — fidelity
  unverified, see PORTING.md).

Estimate honesty: Tracks 0–2 are the daily-driver surface and are
measured in slices, not a big-bang rewrite; each lands with tests
and a screenshot diff, so parity is always reviewable mid-track.
