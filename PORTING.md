# Upstream provenance

Telegram Desktop paths are relative to `reference/tdesktop/Telegram/SourceFiles/`.
That checkout is read-only. See [detailed port notes](docs/PORTING-details.md) for
behavioral comparisons and tests of the original ports.

| tg-rs module | Source | Port |
| --- | --- | --- |
| `crates/tg-core/src/utils/date_format.rs` | `ui/text/format_values.cpp` (`FormatDialogsDate`), `api/api_who_reacted.cpp` (`FormatReadDate`), `lang/lang_keys.cpp` (`langDayOfWeek`) | Date thresholds and weekday mapping (preserved from the Slint tree) |
| `crates/tg-core/src/utils/text_parser.rs` | `export/data/export_data_types.cpp` (`ParseText`) | Parsing Telegram UTF-16 ranges and text parts (preserved) |
| `crates/tg-core/src/utils/text_parser/markdown.rs` | `export/output/export_output_html.cpp` (`FormatText`) | Entity-to-markup projection; the Slint-specific renderer lives only on `slint-version` |
| `crates/layout-core/src/date.rs` | `ui/text/format_values.cpp` (`Ui::FormatDialogsDate`) | UTC thresholds, weekday table and `DD.MM.YY` fallback; extended with an explicit local UTC offset |
| `crates/layout-core/src/wrap.rs` | `docs/history/bakeoff/hy4flash.rs` (bake-off winner) + `docs/history/bakeoff/iceman.rs` (long-word flow) | Greedy wrap, cached word widths, char-boundary breaking |
| `crates/layout-core/src/bubble.rs` | `docs/history/bakeoff/hy4flash.rs` (`bubble_width`) | Bubble cap/floor, padding and saturating arithmetic |
| `vendor/tdlib-rs/` | crates.io `tdlib-rs 1.4.0` (checksum `22b81aaf77a285bb07e6e5f53d5309964af5a79d2e70fc3d03300a6ae1db4da7`) | Vendored copy with local patches (see [vendor/README.md](vendor/README.md) and root `NOTICE`); build downloads SHA-256-pinned tdjson 1.8.61 into a per-user cache |

| Existing raw Telegram calls | Adapter | Purpose |
| --- | --- | --- |
| `messages.getDialogFilters` | `crates/tg-core/src/tg/client.rs` | Fetch server-defined folders |
| `messages.sendMessage` | `crates/tg-core/src/tg/text_send.rs` | Pass a caller-provided `random_id` and read `UpdateMessageID`; the grammers convenience method generates its own nonce |
