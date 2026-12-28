# Upstream provenance

Telegram Desktop paths are relative to `reference/tdesktop/Telegram/SourceFiles/`.
That checkout is read-only. See [detailed port notes](docs/research/PORTING-details.md) for
behavioral comparisons and tests of the original ports.

## License note (settled 2026-12-12)

Ported tdesktop code is GPLv3 with the OpenSSL exception and **no
“or later”**, cited per-file in the table below. This project's declared
text is **GPL-3.0-or-later** — confirmed by the owner 2026-12-12 (keep the
declared text; no relicensing claim over upstream code). `LICENSE`/`NOTICE`
texts are unchanged by this decision.

## TDLib stack (default backend; extracted read-only from the adapter)

tg-rs is an independent client, not a fork: Rust owns UI/app/state, the
protocol is TDLib (C++, `reference/td`, read-only) reached through the
vendored `tdlib-rs` 1.4.0 (version `1.4.0+td1.8.61.tg.1`) + tdjson
1.8.61. The vendor row below plus
[vendor/README.md](vendor/README.md) record provenance and the checksum
pin; current library state is single-sourced in
[docs/TDLIB_RS_VENDOR.md](docs/TDLIB_RS_VENDOR.md). The
`gift.background` fix is now a "may be null" doc-fix (Option field),
not a removed field; tdjson 1.8.61 omits the
field while the generator emits struct-typed fields verbatim (schema
drift — a newer tdjson sending the field is fine, serde ignores it).

| tg-rs module | TDLib surface | Role |
| --- | --- | --- |
| `crates/td-core/src/lib.rs` | `tdjson` client lifecycle, `receive` fan-out, `set_tdlib_parameters`, `add_proxy`/`disable_proxy`, `get_option("version")` pinned-version gate, `log_out`, `call` panic containment | Transport + containment only; no mapping, no UI types |
| `crates/td-core/src/session.rs` | `updateAuthorizationState` state machine; `set_log_verbosity_level(1)`, phone/code/password submits, `get_authorization_state` kick (response discarded) | Sign-in driver |
| `crates/tg-app/src/td_real.rs` (`TdTg`) | `load_chats`/`get_chats`/`get_chat`, `get_chat_folder`, `get_chat_history`, `get_message`, `search_messages`/`search_chat_messages`, `send_message`/`edit_message_text`/`delete_messages`/`view_messages`/`send_chat_action`/`forward_messages`, `add_message_reaction`/`remove_message_reaction`, `toggle_chat_is_pinned`, `add_chat_to_list`, `open_chat`/`close_chat`, `download_file`, `optimize_storage` (clear-to-zero + `storage_plan` periodic), `get_stickers`, `get_user`/`get_user_full_info`, `set_chat_notification_settings` | Whole `TgClient` boundary (see [tdlib-cookbook.md](docs/tdlib-cookbook.md) for the per-call table) |
| `crates/tg-app/src/td_live.rs` | `Update` variants → `LiveEvent` (new/edited/deleted, send succeeded/failed via ack registry + early-ack buffer, positions, reactions, interaction-info views, typing, presence, file completion) | Live bridge; detached fetches log by error class |
| `crates/tg-app/src/td_markup.rs` | `FormattedText` entity ↔ app markup projection (UTF-16 offsets) — no `td_execute` in tdlib-rs | Markup conversion in Rust |

`getMessageAvailableReactions` is used by the RX-4 picker precheck
(FINISH-1 item 4; rejection rolls back with a toast, live error codes
Manual-pending). Port-slice calls added 2026-12-13 (all typed, via
`td_core::call`, cookbook rows in the same commits): `getMe`
(own-profile cover), `getChatPinnedMessage`/`pinChatMessage`/
`unpinChatMessage` (pinned bar, 2.3a), `getProxies`/`addProxy`/
`editProxy`/`disableProxy`/`removeProxy` (proxy manager, 2.4a),
`createChatFolder`/`editChatFolder`/`deleteChatFolder`/
`reorderChatFolders` (folders manager, Track 3),
`setMessageSenderBlockList` (block/unblock, 2.5),
`deleteChatHistory`/`deleteChat` (confirm-box destructive actions,
2.6).

| tg-rs module | Source | Port |
| --- | --- | --- |
| `crates/tg-core/src/utils/date_format.rs` | `ui/text/format_values.cpp` (`FormatDialogsDate`), `api/api_who_reacted.cpp` (`FormatReadDate`), `lang/lang_keys.cpp` (`langDayOfWeek`) | Date thresholds and weekday mapping (preserved from the Slint tree) |
| `crates/tg-core/src/utils/text_parser.rs` | `export/data/export_data_types.cpp` (`ParseText`) | Parsing Telegram UTF-16 ranges and text parts (preserved) |
| `crates/tg-core/src/utils/text_parser/markdown.rs` | `export/output/export_output_html.cpp` (`FormatText`) | Entity-to-markup projection; the Slint-specific renderer lives only on `slint-version` |
| `crates/layout-core/src/date.rs` | `ui/text/format_values.cpp` (`Ui::FormatDialogsDate`) | UTC thresholds, weekday table and `DD.MM.YY` fallback; extended with an explicit local UTC offset |
| `crates/layout-core/src/wrap.rs` | `docs/history/bakeoff/hy4flash.rs` (bake-off winner) + `docs/history/bakeoff/iceman.rs` (long-word flow) | Greedy wrap, cached word widths, char-boundary breaking |
| `crates/layout-core/src/bubble.rs` | `docs/history/bakeoff/hy4flash.rs` (`bubble_width`) | Bubble cap/floor, padding and saturating arithmetic |
| `vendor/tdlib-rs/` | crates.io `tdlib-rs 1.4.0` (checksum `22b81aaf77a285bb07e6e5f53d5309964af5a79d2e70fc3d03300a6ae1db4da7`) | Vendored copy with local patches (see [vendor/README.md](vendor/README.md) and root `NOTICE`); build downloads SHA-256-pinned tdjson 1.8.61 into a per-user cache |

| Existing raw Telegram calls (**frozen/legacy grammers path**) | Adapter | Purpose |
| --- | --- | --- |
| `messages.getDialogFilters` | `crates/tg-core/src/tg/client.rs` | Fetch server-defined folders |
| `messages.sendMessage` | `crates/tg-core/src/tg/text_send.rs` | Pass a caller-provided `random_id` and read `UpdateMessageID`; the grammers convenience method generates its own nonce |

The table above is the frozen escape hatch only (ADR 0010); new protocol
work lands on the TDLib stack above, never here.

| Area | Upstream tdesktop | tg-rs | Fidelity |
| --- | --- | --- | --- |
| Search | Dialog-list search (`dialogs/dialogs_search_*`) kept separate from in-chat compose search (`history/view/controls/history_view_compose_search.*`) | One merged Ctrl+F surface over TDLib `search_messages` + `search_chat_messages` with query/selection epochs | **Port fidelity unverified** — do not claim an exact port; settling this is open work (see BACKLOG.md §Unverified) |
| Theme palette | `lib_ui/ui/colors.palette` (fallbacks) overridden by shipped `Telegram/Resources/night.tdesktop-theme` | `crates/tg-ui/src/theme.rs` `ThemeTokens::default()` | Values equal to night theme for mapped keys (pinned by unit tests); generator/check script is port-plan slice 0.1 in [DESIGN.md](docs/DESIGN.md) |
| Bubble tail | `ui/chat/chat_style.style` `historyBubbleTail*` icons (`Resources/icons/bubble_tail.png`, tinted by bubble colour) | Tinted `bubble_tail__msgin/msgout` (+flip) generated into `assets/icons-td/`, overlaid at group-last corners in `feed.rs` over the 4px radius corner | Ported slice 0.4 (asset tint pipeline slice 0.3); protruding-tip fidelity pending owner screenshot |
| Interface icons | `Telegram/Resources/icons/**` (2,807 tinted PNGs, palette-tinted at draw time) | Runeicons subset in `assets/icons/` (Apache-2.0) + hand-drawn `smile.svg` in use; tinted tdesktop subsets generated into `assets/icons-td/` (light/muted/accent) by `tools/generate-td-icons.ps1`, loaded via `icons::td_handle` | Pipeline ported slice 0.3; screens adopt glyphs in Track 2 slices |

## Design port track (owner-directed 2026-12-13)

The UI is ported module-by-module from the original code under our
Iced architecture (Qt widget code itself does not transfer;
palettes, `.style` metrics, pure algorithms, widget behaviour
specs and tinted assets do). The full feasibility analysis and
slice plan (Track 0 foundation → Track 1 lib_ui widgets → Track 2
screens by tdesktop module → Track 3 folders manager → Track 4
gated extras) live in [docs/DESIGN.md](docs/DESIGN.md) §«Corrected
port plan»; [docs/ROADMAP.md](docs/ROADMAP.md) records the same
order for status. Every port slice adds a row above (or in the
module tables) in the same commit, with the upstream path and
function named here.

Recorded port slices (evidence in PROGRESS.md; live checks
Manual-pending T14–T19):

| Slice | Upstream source | tg-rs surface |
| --- | --- | --- |
| 0.1 palette generator | `lib_ui/ui/colors.palette` + `Telegram/Resources/night.tdesktop-theme` / `day-blue.tdesktop-theme` | `tools/generate-theme-tokens.ps1` → `theme.rs` `ThemeTokens` (dark + day); values pinned by tests |
| 0.2 own profile | TDLib `getMe` (api.tl pinned schema) | `Delta::Me`/`State.me`, drawer cover |
| 0.3 tinted icons | `Telegram/Resources/icons/**` luminance masks | [Editable alpha masks and SVGs](assets/app-icons/README.md) → `tools/generate-td-icons.ps1` → `assets/icons-td/`, one `from_bytes` handle per tint |
| Context menu references | `history/view/history_view_context_menu.cpp` (`FillContextMenu`, `AddTopMessageActions`, `AddMessageActions`), `lib_ui/ui/widgets/widgets.style` (`menuWithIcons`), `Telegram/Resources/icons/menu/{reply,copy,forward,link,select}@2x.png` | `message_menu.rs` action ordering, insets and tinted glyphs. Owner screenshot comparison Manual-pending. |
| 0.4 bubble tail | `ui/chat/chat_style.style` `historyBubbleTail*` | tinted overlay at group-last corners in `feed.rs` |
| Track 1 controls | `lib_ui/ui/widgets/checkbox.*`, settings toggles/sliders | `crates/tg-ui/src/controls.rs` (pill toggle, checkbox, percent slider) |
| Track 2 screens | `window/window_main_menu.*`, `dialogs/*`, `history/*`, `settings/sections/*`, `info/profile/*`, `boxes/*` | drawer, dialogs, pinned bar, multi-page Settings, proxy page, profile dock, confirm boxes, About card |
| Track 3 folders | `settings/settings_folders.*`, chat-filter tabs | Settings → Chat Folders CRUD page |
| Track 4a light theme | `day-blue.tdesktop-theme` via `colors.palette` aliases | `ThemeTokens::day()`, `ThemePref` (dark default) |
| Track 4b tray | ADR 0012 phase 2 Win32 tray behaviour (no tdesktop code) | `crates/tg-ui/src/tray.rs`, balloons, `show_tray_icon` preference |
