# Handoff — tg-rs state on 2026-12-13 (post docs-polish-3)

Written for the next agent session. Single-source docs still govern:
MVP.md (gates), BACKLOG.md (order), PROGRESS.md (evidence),
ARCHITECTURE.md (invariants), DESIGN.md (visual parity), DECISIONS.md
(registry). This file is a snapshot, not a new source of truth.

## Product in one paragraph

tg-rs is an independent native Telegram client for Windows (Rust/Iced),
not a fork of Telegram Desktop. TDLib (vendored tdlib-rs + pinned
tdjson 1.8.61) is the default backend; the grammers path is frozen
(ADR 0010) and retires only after the owner live-smoke gate. tiny-skia
is the default renderer (ADR 0011), wgpu opt-in. Dark theme is default;
day-blue light theme landed 2026-12-13. The interface is being ported
module-by-module from tdesktop 7.5.3 (Tracks 0-4 in code; owner live
checks Manual-pending). License: GPL-3.0-or-later (owner-confirmed).
Memory budget: Private Working Set <=200 MB, release GUI, after-scroll,
default renderer (sample still Manual-pending).

## Repo state

- Branch `main`, local only, ahead of origin; nothing pushed.
- Latest slices: docs-polish-3 (`48f52f0`, `a009aba`), T20 lag fixes
  (`cabbf26` resync, `1fe0392` buffers/coalescing), T20 probes
  (`28b367d`, `61db6ef` — temporary [T20PROBE] counters, since removed
  in code by the order-bump fix below), order-bump fix (see PROGRESS
  tail for its hash).
- Local git bundle refreshed after each batch (verify before trusting).
- Owner's `.obsidian/graph.json` modification is theirs; leave it.
- `dist/` holds a stale PACK-1 zip from 2026-12-11; rebuild from
  current code when the owner wants a fresh package.

## Active issue: T20 production freeze (dialogs stuck at Friday state)

Owner report: launching the production account after days offline shows
dialog rows frozen at their Friday state. Three rounds so far:

1. Resync on lag (`cabbf26`): td-core `recv` surfaces `Err(Lagged)`,
   bridge emits `LiveEvent::Resync`, worker refetches dialogs+folders+
   open chat. Owner rerun: still Friday. Log showed worker-layer lag
   `skipped=833` within ~1 s — the refetch raced the still-running
   tdjson sync and returned the pre-sync snapshot.
2. Burst absorption (`1fe0392`): both broadcast buffers 256 -> 8192;
   bridge loop never awaits RPC/decode inline (NewMessage naming,
   send-failed fallback, file finish off-loop); chat upserts coalesce
   per chat (`UpsertCoalescer` in td_live.rs). Owner rerun: no lag
   lines, no upsert failures, still Friday rows.
3. Probes (owner prod runs, [T20PROBE] counters, now removed):
   bridge received 3000+ updates in ~1 s (preload burst incl.
   chat_position/chat_last_message); upserts emitted 1000+; worker
   applied 1000+; bootstrap snapshot n=316, newest_date = launch
   second. Shell probe: shell-state `newest_date` = launch second
   (fresh dates DO reach the shell) while `top_date` stayed fixed
   across 500->1000 deltas. Conclusion: data flows end to end; the
   broken bit is ordering — the worker's NewMessage handler refreshed
   preview/date but kept the stale server `order`, so fresh chats
   never moved above Friday-ordered rows (tdjson sync arrivals may
   not come with a ChatPosition update).
4. Order-bump fix (current HEAD slice): on a live new message, a
   non-pinned row's order is bumped above the current non-pinned max
   (a later server ChatPosition upsert overwrites with the real
   order). Regression test:
   `a_new_message_moves_its_chat_above_friday_ordered_rows`.
   All [T20PROBE] instrumentation removed in the same slice
   (`rg T20PROBE crates/` is clean; PROGRESS mentions are history).

**Owner verification next (T20 in MANUAL_TESTS.md):** rebuild
(`cargo run`), launch production account, confirm rows converge to the
true latest within seconds and a phone-sent message arrives live and
bumps its chat to the top. If still Friday: capture log lines around
`lagged`, `upsert`, `resync` and re-probe at the shell seam — remaining
suspects are tdjson emitting no position/message updates for
sync-period arrivals at all (then a post-Ready delayed refetch is the
next lever) or sidebar folder filtering hiding fresh rows.

## Verification state

- FINISH-1 items 0-10 complete in code (incl. ADR 0012 tray phase 2);
  PACK-1 done offline. Remaining gates are owner-live: MANUAL_TESTS
  T1-T20 (T14-T19 port checks, T20 above), after-scroll memory sample,
  device matrix sample.
- Automated gates (all exit-captured, no pipe masking): fmt check,
  clippy -D warnings, full cargo test, --mock --smoke, doc-links.
  `just` is absent from the agent shell PATH — run underlying tools
  directly and record the gap.
- Agents never exercise a real account; live checks are owner-only,
  mutating ones in Saved Messages; destructive features verified on
  the test DC first (`TG_TD_USE_TEST_DC=1`, banner `dc=test`).

## Open decisions (recorded in DECISIONS.md, not agent-decidable)

- Consolidate Windows unsafe (links/mem/taskbar/tray) into one
  `windows` module — deferred, revisit candidate now tray exists.
- Self-built tdjson upgrade (tdlib-rs review option C) — crates.io
  latest equals vendored 1.4.0; upgrade means self-building tdjson.
- Phase B dep policy: audio playback / Lottie crates are outside the
  allowed stack; needs an owner decision like `qrcode` got.
- Emoji sprite port go/no-go (system-font emoji renders today).
- Day-theme wallpaper (flat color today).
- Cargo profile advice on record (PROGRESS): `strip=true` candidate
  now; `panic="abort"` rejected (td_core::call containment needs
  unwind); fat LTO no; edition-2024/lints/resolver only as a separate
  post-v0.1 slice. Not applied (docs/code hygiene slices pending).

## Hard constraints for the next session

- Read ARCHITECTURE.md invariants before touching the live path
  (bridge subscribe timing, lag/resync semantics, buffer sizing).
- Tests first; one commit per slice; PROGRESS entry with a
  Manual-pending line; gitleaks on staged commits; commits local.
- Update-stream/tg-core/read-state/session work is "risky": stop after
  the tests and leave the diff for owner review.
- Never read `.env*`, real sessions, tdlib db/files or logs. Directory
  inspection is sizes/counts only. Credentials never enter code/logs.
- BACKLOG order is owner-ordered: status syncs only, never reshuffle
  or mark done/deferred without the owner. PROGRESS is append-only.
