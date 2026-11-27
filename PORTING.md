# Upstream provenance

Telegram Desktop paths are relative to `reference/tdesktop/Telegram/SourceFiles/`.
That checkout is read-only. See [detailed port notes](src/utils/PORTING.md) for
behavioral comparisons and tests of the original ports.

| tg-rs module | Source | Port |
| --- | --- | --- |
| `src/utils/date_format.rs` | `ui/text/format_values.cpp` (`FormatDialogsDate`), `api/api_who_reacted.cpp` (`FormatReadDate`), `lang/lang_keys.cpp` (`langDayOfWeek`) | Date thresholds and weekday mapping |
| `src/utils/text_parser.rs` | `export/data/export_data_types.cpp` (`ParseText`) | Parsing Telegram UTF-16 ranges and text parts |
| `src/utils/text_parser/markdown.rs` | `export/output/export_output_html.cpp` (`FormatText`) | Entity-to-markup projection adapted to Slint |

| Existing raw Telegram calls | Adapter | Purpose |
| --- | --- | --- |
| `messages.getDialogFilters` | `src/tg/client.rs` | Fetch server-defined folders |
| `messages.sendMessage` | `src/tg/transport/real.rs` | Pass the Store's nonce and read `UpdateMessageID`; the grammers convenience method generates its own nonce |
