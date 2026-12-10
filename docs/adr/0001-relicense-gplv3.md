# ADR 0001: License tg-rs under GPLv3 or later

- Status: accepted, 2026-11-28.

The repository already has ports of Telegram Desktop date and entity algorithms
and will use Telegram Desktop as a behavioral reference during the rewrite.
Keeping the previous permissive license would require excluding any GPL-derived
implementation and independently replacing the existing ports. The project owner
chose `GPL-3.0-or-later` and Slint's GPLv3 option so those ports can remain.

The root `LICENSE` is the GPLv3 text from the reference checkout with the
Telegram Desktop-specific OpenSSL exception removed. Preserve upstream notices
and follow upstream terms for any port; this decision grants no additional
rights over third-party code. Track exact provenance in `../../PORTING.md`.
