# Backlog

The agent takes the top open item from this file. Order is owner-ordered and
must not be reshuffled by the agent. Statuses describe the last verified state;
only the owner marks an item "deferred" or "done" in [AUDIT.md](AUDIT.md) or here.
Process levels follow [AGENTS.md](../AGENTS.md): trivial (UI-only), normal
(tests first), risky (tg-core, read state, session or the update stream — owner
reviews the diff after the tests).

## Owner-directed

- **T0 - TDLib migration** (ADR 0009) - risky - In progress. `crates/td-core`
  has the tdjson update loop, sign-in driver and proxy; `TdTg` covers the whole
  `TgClient` boundary and is selected with `TG_BACKEND=tdlib`. Remaining:
  owner live verification, RSS/startup measurement, then removing grammers.
  Audit findings below still gate unrelated feature slices.

## Audit findings — owner-ordered High group

1. **A01 — read cursor can move backwards** — risky — Code fixed in commit
   `6b0c74d` (`ReadQueue::in_flight` is now a `HashMap<ChatId, MsgId>` and
   `push` ignores lower/equal targets). The original regression test was not
   changed; a new equal-target test was added. [AUDIT.md](AUDIT.md) still lists
   it as High/open, so the gate stays closed until the owner updates it.
2. **A02 — read errors discarded; badge clears without server receipt** — risky —
   Open. Reads from the open chat and live messages now go through
   `ReadQueue` + a spawned task, but `spawn_read` still drops the RPC result and
   `Delta::ChatRead` is still emitted locally before confirmation.
3. **A04 — persisted JSON has no version or struct defaults** — normal — Open.
   Drafts and preferences are still written by the atomic writer but a parse
   error silently falls back to defaults.
4. **A06 — intents can target the wrong chat** — normal — Open. `MarkRead` is
   chat-qualified now, but reply/retry/dismiss still carry only a message id,
   typing resolves the current selection, and forward still takes its source
   from the selected chat. AUDIT.md classifies A06 as Medium; the owner listed
   it in the High-first group, so its position here is unchanged.
5. **A07 — RPC 406 shown to the user** — risky — Open. No typed 406 suppression
   at the adapter boundary; the live delivery was never exercised.
6. **A08 — absolute paths in debug logs** — risky — Open. Download events and
   startup errors still carry paths into diagnostics.
7. **A09 — banner prints `TG_MT_PROXY_ADDR` verbatim** — normal — Open. A local
   in-flight fix was reverted before this docs-only steer; the banner still
   prints the raw configured value. AUDIT.md classifies A09 as Medium; the owner
   listed it in the High-first group, so its position here is unchanged.

## Next audit finding

8. **A05 — no selection epoch or cancellation** — normal — Open. Search is
   relevance-bound but late `Delta::Search` results are applied unconditionally
   by `Worker::handle`; there is no epoch guard for A→B→A. tdesktop keeps
   chat-list search and in-chat search as separate surfaces; see note below.

## ROADMAP slices

9. **S0–S12 — Phase A** — normal — Recorded complete in
   [PROGRESS.md](PROGRESS.md); not re-verified during this docs-only steer.
10. **Phase B — animated stickers, voice notes, video messages** — risky — Open.
    Gate on the v0.2 memory budget in [MVP.md](MVP.md); each kind stays lazy.
11. **Phase B stretch — lightbox zoom, multi-forward, mute, partial text
    selection** — trivial/normal — Open.
12. **Phase C — multi-account, secret chats, calls, i18n, WASM plugins, expanded
    Vim mode, theme editor, light theme** — risky — Open, v0.3 and later.
13. **IDEAS post-MVP backlog** — trivial/normal — Open; items and sources are in
    [IDEAS.md](IDEAS.md). No new items added here.

## Reactions follow-up (owner review of commit `99a3d17`)

14. **RX-1 — unknown reaction kinds** — normal — Open. Emoji reactions are
    parsed with `filter_map`, so unknown/custom kinds cannot panic, but there is
    no explicit test for an unknown variant.
15. **RX-2 — reactions event is a snapshot** — normal — Applied as a replacement
    in `Delta::Reactions` (idempotent); ordering comes from the TL list. Open:
    confirm chip order is stable and add a snapshot/idempotence test.
16. **RX-3 — optimistic send with rollback** — normal — Open. `React` awaits the
    RPC; on failure it shows a toast but never rolls back an optimistic chip.
17. **RX-4 — restricted reaction sets** — risky — Open. Server-side allowed
    reactions are not requested, so a restricted chat can reject a send; the
    error is surfaced but the restriction is not known in advance.

## Unverified during STEER-1

- PORTING.md has no search entry; the tdesktop sources keep chat-list search
  (`dialogs/dialogs_search_*`) separate from in-chat search compose
  (`history/view/controls/history_view_compose_search.*`). Whether the merged
  Ctrl+F surface in this client is a faithful port is unverified; RX/A05 work
  should settle it.
- No live RSS measurement with one chat open exists yet, so the v0.1 memory
  budget in [MVP.md](MVP.md) is still OWNER DECISION.
