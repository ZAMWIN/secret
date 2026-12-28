# Porting notes (Telegram Desktop -> Rust)

Both ports follow `rust-port`: the observable behavior was read from the C++
sources first, the tests were written before the implementation, and only the
behavior the client actually needs was carried over.

Ported C++ files:

- `Telegram/SourceFiles/ui/text/format_values.cpp` (`FormatDialogsDate`)
- `Telegram/SourceFiles/api/api_who_reacted.cpp` (`FormatReadDate`)
- `Telegram/SourceFiles/lang/lang_keys.cpp` (`langDayOfWeek`)
- `Telegram/SourceFiles/export/data/export_data_types.cpp` (`ParseText`)
- `Telegram/SourceFiles/export/output/export_output_html.cpp` (`FormatText`)

## Date formatting

### API mapping

| C++ | Rust |
|---|---|
| `Ui::FormatDialogsDate(const QDateTime &)` | `date_format::format_dialogs_date_at` / `format_dialogs_date` |
| `Api::FormatReadDate(TimeId, const QDateTime &)` | `date_format::format_date_at` / `format_date` |
| `QLocale().toString(time, QLocale::ShortFormat)` | `date_format::format_time` (`%H:%M`) |
| `Lang::langDayOfWeek(index)` | `date_format::weekday_name(NaiveDate)` |
| `QLocale().toString(date, QLocale::ShortFormat)` | `chrono::format("%d.%m.%Y")` |

### Test mapping

| Behavior in C++ | Rust test |
|---|---|
| Same date -> short time | `today_shows_local_hh_mm` |
| Next date -> yesterday phrase | `yesterday_shows_yesterday` |
| `daysTo` under 7 -> weekday | `this_week_shows_weekday`, `future_date_is_not_labelled_as_today` |
| Older -> short date | `older_date_shows_dd_mm_yyyy` |
| `secsTo` under 20h -> short time | `dialogs_date_keeps_the_twenty_hour_window` |
| Dialog weekday/date fallbacks | `dialogs_date_falls_back_to_weekday_and_date` |
| `!date` -> empty phrase | `missing_timestamp_has_no_label` |
| Local `QLocale` time | `time_is_rendered_in_the_local_timezone` |

### Deliberate differences

- The UI label uses date boundaries (today/yesterday) instead of the dialog
  list's absolute 20-hour window, because the requested bubble behavior names
  yesterday explicitly. The 20-hour rule is still ported as
  `format_dialogs_date_at` and is covered by its own test.
- tdesktop's `lng_mediaview_yesterday` phrase includes the time; this label is
  just `Вчера`, as specified for the bubble. Weekday and date names are fixed
  to Russian rather than taken from the language pack, which this client does
  not ship.
- `QDateTime` uses the platform locale for the short date; `%d.%m.%Y` pins the
  Russian numeric form required by the spec.
- A zero or out-of-range timestamp yields an empty string instead of Qt's
  invalid-date formatting.

### Preserved quirks

- `FormatDialogsDate` compares absolute time and day differences, so a future
  timestamp is treated like a past one; both are kept.
- Weekday lookup is one-based in tdesktop; the Rust table is Monday-first,
  matching `QDate::dayOfWeek()`.

## Text entities

### API mapping

| C++ | Rust |
|---|---|
| `Data::ParseText(MTPstring, QVector<MTPMessageEntity>)` | `text_parser::parse_entities` |
| `Data::TextPart` | `text_parser::TextPart` / `PartKind` |
| `FormatText` in `export_output_html.cpp` | `text_parser::to_markdown` |
| `MTPDmessageEntityBold` -> `<strong>` | `PartKind::Bold` -> `**...**` |
| `MTPDmessageEntityItalic` -> `<em>` | `PartKind::Italic` -> `_..._` |
| `MTPDmessageEntityCode` -> `<code>` | `PartKind::Code` -> `` `...` `` |
| `MTPDmessageEntityTextUrl` -> `<a href>` | `PartKind::Link` -> `[...](url)` |
| `MTPDmessageEntitySpoiler` -> hidden `<span>` | `PartKind::Spoiler` -> dimmed `<font color>` |
| `QString::mid(offset, length)` on UTF-16 | `byte_at` UTF-16 -> UTF-8 index |

### Test mapping

| Behavior in C++ | Rust test |
|---|---|
| Bold and custom URL become markup | `bold_and_text_url_become_slint_markdown` |
| UTF-16 offsets over emoji/surrogates | `entity_offsets_are_utf16_code_units` |
| Code and spoiler wrapping | `code_and_spoiler_get_distinct_markup` |
| Plain gaps and input order | `parse_entities_keeps_plain_gaps_and_input_order` |
| `start < offset`, `length <= 0`, out-of-range skip | `invalid_entities_are_skipped` |
| SerializeString escaping | `markdown_specials_in_plain_text_are_escaped` |
| `Type::Url` links its own text | `automatic_url_links_its_own_text` |
| Escaped link target | `link_target_is_escaped_for_markdown` |
| Unknown/custom-emoji entities stay plain | `unsupported_entity_kinds_stay_plain` |

### Deliberate differences

- The output is a Slint `StyledText` CommonMark string, not tdesktop's HTML
  export document. Slint parses `**`, `_`, `~~`, `` ` ``, links, `<u>` and
  `<font color>`; it has no spoiler widget, so spoilers are dimmed.
- `Pre` is rendered as inline code because Slint has no block-code style.
- Mentions use an external `https://t.me/` URL; tdesktop's export uses an
  internal `internal:` link handled in-app.
- Markdown metacharacters in message text are escaped, so a literal `*` is
  shown as text rather than starting emphasis. The C++ exporter instead
  escapes HTML with `SerializeString`.
- Link destinations are percent-escaped for `(`, `)`, spaces and angle
  brackets so Slint's link parser keeps the whole target.

### Preserved quirks

- Entities are consumed in server order with no sorting; later entities that
  overlap an already consumed range are dropped, exactly as `ParseText` does.
- Entity kinds tdesktop maps to `Type::Unknown` (formatted dates, diff
  entities, bank cards, Ton addresses, custom emoji) remain plain text.

### Verification

`cargo test --all` was run after each port and after UI integration: 83 tests
pass. `cargo build` and `cargo clippy --all-targets -- -D warnings` both pass.
The UI tests confirm that Slint accepts the generated Markdown and falls back
to plain text when markup is malformed.

## UI wiring

- `tg::client::message_info` builds the snapshot: it calls
  `date_format::format_date` for the timestamp and `text_parser::format_markdown`
  for the text plus its raw TL entities.
- `tg::client::list_dialogs` uses `date_format::format_dialogs_date` for the
  sidebar date, replacing the previous UTC-only clock.
- `ui::map_one_message` parses that Markdown into `slint::StyledText`; the
  bubble uses Slint's `StyledText` element, whose `link-color` follows the
  theme and which supports clickable links.
