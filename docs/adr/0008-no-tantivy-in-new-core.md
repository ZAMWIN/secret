# ADR 0008 — No Tantivy in the new app core

- Status: accepted, 2026-11-29.

## Context
The legacy client embeds an in-memory Tantivy index for local chat search. The
mission's dependency whitelist excludes it from new code.

## Options
1. Carry the Tantivy index into `tg-app`.
2. Search the in-memory cache (scan + simple ranking in `search.rs`) and ask
   Telegram through `messages.search` for server hits, merging by message id.

## Decision and trade-off
Option 2. `tg-app` uses a bounded linear scan over loaded messages and chats;
the real adapter calls server search, and `search::merge` gives server results
priority. This removes an index build step and a large dependency at the cost
of O(n) scans over at most 500 loaded messages per chat. The legacy index is
deleted with the Slint stack at S12.
