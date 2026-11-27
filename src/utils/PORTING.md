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

Filled in by the next port.
