# STORAGE — TDLib on-disk storage investigation (STOR-1) + policy (STOR-2)

> **Status banner (2026-12-12 docs-polish-2):** §§1–7 are the STOR-1
> analysis as written 2026-12-11 — historical evidence, kept verbatim in
> substance. The **current policy is the “Implemented (STOR-2)” section at
> the end**, plus this banner: default cap 1 GiB (500 MiB/1/2/5 GiB
> options), TTL 14 days, immunity 3600 s, periodic `optimizeStorage`
> (first run ~60 s after bootstrap, then every 6 h, cancelled on logout).
> Where §1–§7 say “nothing bounds it” / “cap 200 MiB proposed”, read them
> as the pre-STOR-2 state. The 200 MiB figure belongs only to the frozen
> grammers cache (`DISK_LIMIT` 200 / `COMPLETED_LIMIT` 152); it is not
> the TDLib policy and no absolute “files/ ≤ cap” is promised — see the
> spared-types/immunity nuance under “Implemented”.

STOR-1 was analysis only. Every claim below is
tied to a `file:line` reading of the code or of the generated `tdlib-rs`
schema; anything not verifiable locally is marked **Unverified**.
Rules honoured: no `.env*`, session or log contents were read; the TDLib
data directory was measured by size/count only
(`Get-ChildItem -Recurse -File | Measure-Object Length -Sum`), never by
listing or reading its contents.

Context read first: `AGENTS.md`, `docs/MEMORY.md` §2 (lines 52–107),
`docs/MVP.md` (media-cache claim at lines 92–93).

**Headline finding:** the documented 200 MiB media-cache cap is enforced
only for the frozen grammers-era cache directory. The TDLib-managed
`files` directory — where essentially all downloaded media actually
lands — has **no configured bound**: the only `optimizeStorage` call in
the codebase is the manual "Clear cache" action, which optimizes to
~0 bytes, and nothing runs it at startup, after downloads, or
periodically. Measured 2026-12-11 (re-confirmed in this pass, identical
to `docs/MEMORY.md:97-101`):

| Directory | Files | Bytes | MiB |
| --- | --- | --- | --- |
| `%APPDATA%\tg-rs\tdlib` | 773 | 3,402,130,143 | 3,244.52 |
| `…\tdlib\db` | 184 | 24,394,179 | 23.26 |
| `…\tdlib\files` | 589 | 3,377,735,964 | 3,221.26 |

`files` alone is ~16× the documented 200 MiB cap.

## 1. Where `optimize_storage` is called

Exactly one call site in `crates/` (`grep optimize_storage crates/`):

- `crates/tg-app/src/td_real.rs:1139-1152`, inside
  `TdTg::clear_cache` (`td_real.rs:1136-1155`).

Generated signature (`tdlib-rs` build output, e.g.
`target/debug/build/tdlib-rs-*/out/generated.rs:37847`; line number
varies by build-hash directory):

```
optimize_storage(size: i64, ttl: i32, count: i32, immunity_delay: i32,
  file_types: Vec<FileType>, chat_ids: Vec<i64>, exclude_chat_ids: Vec<i64>,
  return_deleted_file_statistics: bool, chat_limit: i32, client_id: i32)
```

Per the generated doc comment directly above it: `size` = limit on total
file size after deletion, bytes (`-1` = default limit); `ttl` = limit on
time since last access (`-1` = default); `count` = limit on total file
count (`-1` = default); `immunity_delay` = seconds after creation during
which a file cannot be deleted (`-1` = default); empty `file_types` =
all types except thumbnails, profile photos, stickers and wallpapers by
default; empty `chat_ids` = all chats (`0` = files belonging to no chat);
empty `exclude_chat_ids` = exclude none; `chat_limit` affects only the
returned statistics.

Arguments we pass (`td_real.rs:1140-1149`), mapped:

| Arg | Value | Meaning |
| --- | --- | --- |
| `size` | `1` | ~0-byte target (comment at `td_real.rs:1137-1138`: "Optimize to (almost) zero bytes") |
| `ttl` | `0` | no age-based retention |
| `count` | `0` | no file-count retention |
| `immunity_delay` | `0` | even just-created files may be deleted |
| `file_types` | `Vec::new()` | default TDLib file-type selection (see above) |
| `chat_ids` | `Vec::new()` | all chats |
| `exclude_chat_ids` | `Vec::new()` | exclude nothing — not even the open chat |
| `return_deleted_file_statistics` | `true` | stats count what was deleted |
| `chat_limit` | `100` | statistics only |
| `client_id` | `self.client.id()` | the tdjson client id — **not** a Telegram account id; this signature has no account-id parameter |

The returned deleted-file count is converted with
`usize::try_from(stats.count).unwrap_or_default()` (`td_real.rs:1154`).

**When it runs:** only on the manual user action. Chain:
"Clear cache" button `crates/tg-ui/src/shell.rs:1584-1592` →
`UserAction::ClearCache` (`crates/tg-app/src/action.rs:112`) →
`Worker` handler `crates/tg-app/src/worker.rs:437-443` (applies
`Delta::CacheCleared` + toast `Cache cleared: {count} files`) →
`TgClient::clear_cache` (`crates/tg-app/src/client.rs:184`) →
`TdTg::clear_cache` above. There is **no other call site**: not at
startup/bootstrap (the shell's `Message::Ready` handler,
`shell.rs:249-269`, only mirrors the auto-download preference,
restores unsent drafts and requests visible avatars), not after
downloads, and not on any timer. `grep get_storage_statistics crates/`
also finds nothing — we never even query current storage statistics
outside this one call's return value.

For contrast, the frozen grammers adapter's `clear_cache`
(`crates/tg-app/src/real.rs:1116-1120`) deletes files in its own cache
directory via `tg_core::tg::downloader::clear_media_cache()`.

## 2. TDLib's automatic storage optimizer option

Not set anywhere. Evidence:

- `grep -E 'set_option|storage_optimizer|setOption|SetOption' crates/`:
  **no matches**.
- The only `get_option` call in `crates/` reads `"version"` for the
  tdjson version check (`crates/td-core/src/lib.rs:193-198`).
- `TdClient::configure` (`crates/td-core/src/lib.rs:258-280`) passes
  only the fixed `set_tdlib_parameters` values: `use_test_dc=false`,
  database/files directories, empty encryption key (see §7),
  `use_file_database=true`, `use_chat_info_database=true`,
  `use_message_database=true`, `use_secret_chats=false`, plus api
  credentials (from runtime env, never recorded here), `"en"`,
  `"tg-rs"`, OS and crate version. `TdlibParameters`
  (`crates/td-core/src/lib.rs:81-90`) has no storage/optimizer fields
  at all.
- The sign-in driver (`crates/td-core/src/session.rs`) sets only
  `set_log_verbosity_level(1, …)` (`session.rs:127-131`) and calls
  `client.configure(...)` once at the Parameters step
  (`session.rs:199-203`); no option/download/storage calls.
- Searching the generated schema for `storage_optimizer` finds no
  function by that name (only `optimize_storage` itself).

**Unverified:** whether tdjson runs its own internal optimizer
periodically regardless of any option we set, and whether such an
optimizer has built-in default limits (the generated doc's
"`-1` to use the default limit" wording refers to the limits we pass
to an explicit `optimizeStorage` call). Whatever tdjson does
internally, the observed 3,221.26 MiB in `files` shows the outcome is
not bounded to 200 MiB today; no live experiment was run in this pass.

## 3. Auto-download settings and download triggers

### Our preference (on by default)

- Persisted preference `auto_download_media`, default `true`
  (`crates/tg-app/src/persist.rs:62,75`; older files that predate the
  field load as on, `persist.rs:59-62`).
- In-memory default also `true` (`crates/tg-app/src/delta.rs:44,57`),
  mirrored into `State.settings` at shell start
  (`crates/tg-ui/src/shell.rs:138`) and into the worker on ready
  (`shell.rs:249-255`). Toggle flips preference + state + worker and
  persists (`shell.rs:790-796`).

### The gate

`Worker::request_media` returns immediately when the id list is empty
**or the preference is off** (`crates/tg-app/src/worker.rs:1277-1285`),
and is covered by a dedicated test
(`worker.rs:2176-2192`, `disabling_auto_download_media_blocks_client_media_requests`).

### What triggers `request_media` (all through that gate)

- Explicit UI action `UserAction::RequestMedia` (`worker.rs:370-372`),
  sent by the shell for messages visible in the feed, only for the
  currently selected chat (`shell.rs:833-840`).
- Chat open / newest page: up to 8 most recent rows with media and no
  preview path (`worker.rs:594-611`).
- Jump-to-message: up to 32 (`worker.rs:653-661,679`).
- Load older: up to 32 (`worker.rs:697-705,719`); load newer: up to 32
  (`worker.rs:751-759,772`).
- Incoming live message while its chat is selected and it has media
  with no preview path (`worker.rs:1114-1120`).
- Own just-uploaded attachment finishing, if its chat is selected
  (`worker.rs:958-963`).

Per-page caps (8/32) bound a single batch only; over time (scrolling
many chats) the total is unbounded.

### Bypasses of the preference (still downloads)

- **Full photo:** `UserAction::RequestFullPhoto` calls
  `client.request_full_photo` directly (`worker.rs:373-384`) with no
  `auto_download_media` check. Adapter:
  `TdTg::request_full_photo` (`td_real.rs:958-977`).
- **Avatars:** `UserAction::RequestAvatars` → `Worker::request_avatars`
  (`worker.rs:385,1287-1295`) has no auto-download gate either.
  Adapter fetches only the small profile photo
  (`td_real.rs:979-1005`).

### TDLib-side download mechanics we control

- The single `download_file` call in `crates/` is in
  `TdTg::start_download` (`td_real.rs:89-100`):
  `download_file(file_id, 1, 0, 0, false, client_id)` — priority 1,
  offset 0, limit 0, **not** synchronous. The pending target is
  registered in the live bridge *before* the request
  (`td_real.rs:91`) so a fast completion update is not lost
  (also documented in `docs/tdlib-cookbook.md:73`).
- `TdTg::request_media` (`td_real.rs:926-956`) caps the batch at 32,
  re-reads each message via `get_message`, takes the preview file,
  skips file id 0 and unparsable messages.
- **No TDLib-side download settings are passed anywhere:** no
  `setOption`-style download configuration, no auto-download rules, no
  network-type setting (`grep` for `set_option`/`download.*option` in
  `crates/` finds nothing; `set_network_type` has no call sites either).
  Our `auto_download_media` preference is a purely local gate in the
  worker; TDLib itself is never told about it.

**Unverified:** whether `openChat`/`get_chat_history` cause tdjson to
download thumbnails/files internally (independent of our explicit
`download_file` calls). That was not tested live in this pass and the
`files` directory contents were not inspected, per the rules.

## 4. The documented 200 MiB cap vs. reality

### What the docs claim

- `docs/ARCHITECTURE.md:44-46`: "the disk media cache is bounded to
  200 MiB including in-flight reservations".
- `docs/MVP.md:92-93`: release gate — "Bounds recorded in
  ARCHITECTURE.md still hold: 500 history rows per chat, 1,000 loaded
  dialogs, 200 MiB media cache"; also `MVP.md:34` ("bounded …
  media cache").
- `docs/MANUAL_TESTS.md:45`: test 36, "Clear Cache — Disk cache drops
  to ≤200 MiB without losing messages", status **Manual-pending**.

### The grammers-era cache (where 200 MiB *is* enforced)

- Directory: `dirs::data_dir()/tg-rs/media`
  (`crates/tg-core/src/tg/downloader.rs:250-254`) — a different
  directory from TDLib's `…/tg-rs/tdlib/files`.
- Cap: `DISK_LIMIT = 200 * 1024 * 1024`
  (`crates/tg-core/src/tg/downloader/cache.rs:19`);
  `COMPLETED_LIMIT = DISK_LIMIT − 3 × 16 MiB = 152 MiB`
  (`cache.rs:20`, with `MAX_CONCURRENT_DOWNLOADS = 3` and
  `MAX_FILE_BYTES = 16 MiB` at `downloader.rs:45-46`) — i.e. 200 MiB
  including in-flight reservations, exactly as ARCHITECTURE.md
  describes.
- Enforcement: on every publish, least-recently-used eviction by
  modification time until under the limit, rejecting single files
  larger than the limit (`cache.rs:56-98`); startup preparation exists
  as `prepare_media_cache` (`downloader.rs:257-260`) but currently has
  **no caller** in `crates/` or the root binary — the publish-time
  eviction is the operative enforcement.
- This path is frozen (ADR 0010; `AGENTS.md:24-27`) and selected only
  with `TG_BACKEND=grammers` (`crates/tg-app/src/startup.rs:28-35`);
  TDLib is the default backend.

### The TDLib-managed files directory (where media actually lands now)

- `files_directory = <tdlib_path>/files` where
  `tdlib_path = dirs::data_dir()/tg-rs/tdlib`
  (`crates/tg-app/src/startup.rs:84`; wired at
  `crates/tg-app/src/td_real.rs:243-245`; passed to TDLib at
  `crates/td-core/src/lib.rs:262-264`).
- Nothing bounds it: no size/TTL/count is ever passed except the
  manual clear-to-~0 of §1; no TDLib storage-optimizer option is set
  (§2); downloads accumulate via §3. The cookbook already acknowledges
  the split — "`optimize_storage` | Backs `clear_cache` (TDLib owns
  file storage; the app's own bounds apply to decoded RAM)"
  (`docs/tdlib-cookbook.md:74`) — but ARCHITECTURE.md/MVP.md were
  never updated to say the 200 MiB bound does not apply to the TDLib
  path.
- Measured reality: `files` = 3,221.26 MiB (589 files), `db` =
  23.26 MiB — see table at the top. The database is small; the growth
  is downloaded files.

**Conclusion:** the 200 MiB claim is true of the grammers cache in
`tg-rs/media` and false (currently) of the default TDLib backend's
`tg-rs/tdlib/files`. The manual Clear Cache would trivially satisfy
MANUAL_TESTS #36 (it targets ~0 bytes, which is ≤200 MiB) but that
test is still Manual-pending — no live run is recorded, and the
directory regrows unbounded afterwards.

## 5. Files of closed chats

- The only `close_chat` call in `crates/` is in
  `TdTg::history` (`td_real.rs:564-588`): when the requested chat
  differs from the tracked open chat, the previous chat is closed
  (`close_chat(previous_id, …)`, `td_real.rs:577-581`, result ignored
  with `let _ =`) and the new one opened. Tracking state is
  `open_chat: Mutex<Option<ChatId>>` (`td_real.rs:39-40,56`).
- There is **no `delete_chat` call anywhere in `crates/`** and no
  `delete_file`-style call; message deletion
  (`TdTg::delete` → `delete_messages`, `td_real.rs:802-806`) is a
  user-initiated message action, not chat closing.
- Therefore nothing in our code deletes a closed chat's files, and
  nothing bounds them per-chat either (the one `optimizeStorage` call
  passes empty `chat_ids`/`exclude_chat_ids`, i.e. all chats; §1).
  Files of long-closed chats stay in `tdlib/files` until a manual
  Clear Cache (or whatever internal tdjson retention applies —
  **Unverified**).
- Sign-out: `TdTg::sign_out` (`td_real.rs:921-924`) →
  `TdSession::sign_out` (`crates/td-core/src/session.rs:270-275`) →
  `TdClient::log_out` (`crates/td-core/src/lib.rs:341-347`), whose doc
  comment says "Sign out and destroy the local TDLib data" but whose
  body is only the typed `log_out` call. Whether tdjson's `logOut`
  actually deletes the files under `files_directory` is **Unverified**
  (no live logout-and-measure was done in this pass).

**Unverified:** tdjson-internal semantics — retention of files after
`closeChat`, whether `deleteMessages` frees backing files, eviction
order inside `optimizeStorage`, and whether its `size` limit counts
only `files/` or also `db/`. All need a live owner check (§6).

## 6. Proposal: enforce a bounded TDLib files cache (not implemented)

Design constraint from the codebase: typed `tdlib_rs` calls only, no
raw JSON (`AGENTS.md:33-35`); logic lives behind the `TgClient` seam;
anything touching the session/worker flow is at least "normal"
process level, and reviewers should treat storage-adjacent changes
carefully.

### Options considered

| Option | What it would do | Trade-offs |
| --- | --- | --- |
| **A. Startup + manual `optimizeStorage` with a size cap (recommended)** | Call `optimize_storage(size=CAP, ttl=-1, count=-1, immunity_delay=…)` once per process after the session reaches Ready, and make manual Clear Cache use the same cap (or keep clear-to-zero as a separate deliberate choice). Pure argument computation in one small function, unit-testable without TDLib. | Simplest thing that bounds growth. Eviction policy/order is tdjson's — **Unverified** (may not be LRU; may delete the preview of a message the user is looking at). Needs an immunity delay so just-downloaded files survive (e.g. 3600 s). Files can exceed CAP between runs, and by up to `immunity_delay` worth of new downloads within a run. |
| B. TTL-only (`ttl=30d`, `size=-1`) | Delete files not accessed for N days. | Predictable retention, but size is unbounded inside the window — does not satisfy a 200 MiB gate. Could be combined with A (`ttl` set instead of `-1`). |
| C. Count-only (`count=N`) | Bound file count. | File sizes vary wildly (thumbnails vs. videos); count does not bound bytes. Not sufficient alone. |
| D. TDLib storage-optimizer `setOption` | If tdjson exposes an automatic optimizer option, enable it with our limits and let tdjson enforce continuously. | **Unverified:** no such option name was found in the generated schema (`storage_optimizer` search, §2) and we currently call no `set_option` at all. Research the pinned schema (1.8.61, `crates/td-core/src/lib.rs:175`) first; only adopt if a typed, documented option exists. Continuous enforcement is attractive but must not be guessed. |
| E. `use_file_database=false` | Stop tdjson tracking downloaded files in its file database (currently `true`, `crates/td-core/src/lib.rs:265`). | `db` is only 23.26 MiB — the file database is not the problem; the files themselves are. Effect on existing files on disk is **Unverified** and it would likely cause re-downloads. Not recommended as the fix. |
| F. `use_message_database=false` | Disable the message database (currently `true`, `lib.rs:267`). | Shrinks `db` further but harms offline history/search and does nothing for `files`. Rejected. |
| G. Tighten our own gate (default `auto_download_media=false`) | Downloads only on explicit open/full-photo. | Reduces inflow but is a UX change, still leaves avatars/full photos unbounded, and does not bound what is already downloaded. Complementary at most. |

### Recommended policy (Option A, minimal)

1. One pure function computes the `optimizeStorage` arguments from a
   single named cap constant (proposed: `200 * 1024 * 1024` bytes to
   match MVP.md/ARCHITECTURE.md, as `i64`), `ttl = -1` (no age limit
   beyond the size limit) or an owner-chosen TTL, `count = -1`,
   `immunity_delay` = 3600 s (proposal), empty file-type/chat lists,
   `return_deleted_file_statistics = false` for the automatic run
   (statistics-only), `chat_limit = 0/100` per schema meaning.
   — **OWNER DECISION:** cap value, TTL (none vs. e.g. 30 days), and
   immunity delay.
2. Trigger: once per process after bootstrap reaches logged-in
   (not at Parameters stage), throttled to at most once per run —
   deliberately *not* periodic, keeping the change to one call site
   behind the existing `TgClient` seam (e.g. a new
   `optimize_cache()` next to `clear_cache`, or reuse with a
   parameter). Manual "Clear cache" keeps its current
   clear-to-(almost)-zero behaviour unless the owner prefers
   clear-to-cap.
   — **OWNER DECISION:** manual Clear Cache = to-zero (current) or
   to-cap?
3. Log only the returned counts/sizes at debug level (never paths or
   ids), consistent with the thin-instrumentation rule.

### Test plan (for whoever implements it; none of this was run here)

Unit tests (mock/fixture only, per `AGENTS.md` verification rules):

- Argument computation: cap constant converts to the exact `i64`
  byte value; immunity delay clamped/propagated as designed;
  `-1` sentinels where intended; overflow of `200 * 1024 * 1024` is
  impossible but asserted anyway.
- `MockTg` (and worker): the startup-triggered optimization fires
  exactly once per session-ready and not before Ready; manual
  Clear Cache still reports its deleted count through
  `Delta::CacheCleared` (`worker.rs:437-443` behaviour preserved).
- Gate regression: existing
  `disabling_auto_download_media_blocks_client_media_requests`
  (`worker.rs:2176-2192`) still passes.

Owner live checks (Manual-pending, sizes only):

- Launch with the current 3,221 MiB `files/`; measure size before
  and after startup; expect ≈ cap + immunity-window files, and
  confirm messages/text/history are intact afterwards.
- Open several chats with media, scroll (populates previews), close
  and reopen them; expect previews to re-download and render, and
  `files/` to stay near the cap rather than growing monotonically.
- MANUAL_TESTS #36: Clear Cache → `files/` drops to ≤200 MiB without
  losing messages.
- Restart twice: second run is a no-op-ish (already under cap).

## 7. `database_encryption_key` — empty-string decision point

Current behaviour: `TdClient::configure` passes `String::new()` as
`database_encryption_key` (`crates/td-core/src/lib.rs:264`, the 4th
argument of `set_tdlib_parameters`), i.e. the TDLib database (and,
per TDLib's model, its file metadata) is **not encrypted**; at-rest
protection is only the Windows user account on
`%APPDATA%\tg-rs\tdlib` (`docs/MEMORY.md:74,85-91`). This interacts
with §4/§5: the ~3.2 GiB of downloaded media sits unencrypted on disk
regardless of any size cap.

Considerations for a personal, single-user desktop client: keeping
the key empty avoids key creation/backup/loss (a forgotten key =
unrecoverable database = forced re-login and full re-download) and
keeps automation/tests simple; setting a key (e.g. from a runtime
secret) protects against other local users/processes under the same
OS account only partially (the running client necessarily holds it).

**Unverified:** whether/how the key can be changed on the *existing*
database without wiping it — tdjson may require closing with the old
key or a fresh database directory. Any change likely needs a
migration path or a deliberate fresh start.

**OWNER DECISION:** keep `database_encryption_key = ""` for this
personal client (accept plaintext `db`/`files` under the user's
`%APPDATA%`), or require a key (from where? stored how?) and accept
the migration/lockout risk?

## Unverified claims (consolidated)

- Whether tdjson runs an internal storage optimizer/default limits
  without any option from us (§2), and its eviction order.
- Whether `optimizeStorage`'s `size` counts only `files/` or also
  `db/`; whether `openChat`/`get_chat_history` trigger internal
  downloads independent of our `download_file` (§3, §5).
- Whether `deleteMessages` or `logOut` actually frees backing files
  on disk (§5).
- Whether a manual Clear Cache today measurably drops `files/` to
  ≤200 MiB live (MANUAL_TESTS #36 is Manual-pending) (§4).
- Effect of `use_file_database=false` on existing files, and whether
  an encryption key can be adopted for the existing database (§6E, §7).
- Whether any typed `setOption` for a storage optimizer exists in the
  pinned tdlib-rs schema (none found by name search) (§6D).

## OWNER DECISION lines (consolidated) — resolution status 2026-12-12

- **Closed (owner-approved, implemented in STOR-2):** storage cap — not
  200 MiB; the preference offers 500 MiB / 1 GiB (default) / 2 GiB / 5 GiB;
  TTL 14 days; immunity delay 3600 s. (The periodic timer replaces the
  startup-only shape proposed in §6.)
- **Closed:** manual “Clear cache” keeps clear-to-(almost)-zero
  (`size=1`), unchanged by STOR-2.
- **Closed:** `database_encryption_key = ""` — plaintext at rest is the
  accepted owner decision for this personal client (§7 considerations
  stand as the record of the trade-off).
- **Still open (research only):** if a documented typed `setOption`
  storage-optimizer option exists in the pinned schema (1.8.61, none
  found by name search in STOR-1 §2/§6D), preferring continuous
  enforcement over periodic `optimizeStorage` remains an owner decision.
  Do not adopt it on agent judgement alone.

## Implemented (2026-12-11, STOR-2)

Owner-approved values from the advisor card (cap choice replaces the
200 MiB question above; encryption key stays plaintext — recorded
here as the personal-client decision):

- Preference `storage_limit`: 500 MiB / **1 GiB (default)** / 2 GiB /
  5 GiB, persisted (`#[serde(default)]`, legacy files load as 1 GiB),
  cyclable in Settings.
- `storage_plan` (pure, unit-tested): `size = limit`,
  `ttl = 14 days`, `count = -1` (size-driven),
  `immunity_delay = 3600 s`, empty file/chat filters (TDLib defaults
  spare thumbnails/photos/stickers/wallpapers, same as Clear Cache).
- Worker timer: first run 60 s after bootstrap, then every 6 h;
  limit mirrored live via watch channel; cancelled on logout;
  failures logged by error class only, no retry loop.
- Settings shows the current `files/` size (measured on panel open,
  sizes only). Manual Clear Cache unchanged (clear-to-zero).
- **Nuance — the cap is a target, not an absolute bound:** the plan passes
  empty `file_types`, and per the generated schema doc empty means
  *all types except thumbnails, profile photos, stickers and wallpapers*
  (spared by TDLib defaults, same selection as Clear Cache). Combined
  with the 3600 s immunity window and runs only every 6 h, `files/` may
  sit above the selected cap at any given moment. That is the documented
  policy working as designed, not a violation; no document may claim
  “files/ ≤ cap” absolutely. Whether “size” counts only `files/` or also
  `db/` stays **Unverified** (see consolidated list above).
- Manual-pending: owner confirms the directory actually shrinks
  toward the cap after the first runs (live TDLib behaviour).
