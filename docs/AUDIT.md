# TIDY-1 code audit

Scope: the `tg-rs` workspace on `chore/tidy` at `a89475c`, against the root and crate [AGENTS.md](../AGENTS.md) rules. The app and UI are internal desktop code; `layout-core` and `tg-core` are library boundaries. Rust 2021, declared MSRV 1.88; this pass used the installed Windows toolchain. See [CLEANUP_REPORT.md](history/CLEANUP_REPORT.md) for command results. Findings are follow-up cards.

## Resolutions (owner-confirmed re-audit, 2026-12-10)

Re-checked against `680b434` plus the fix commits that followed. Closed
findings below are historical evidence; the cards in [BACKLOG.md](BACKLOG.md)
carry the current status.

- **A01 closed** — fixed in `6b0c74d`: `ReadQueue` tracks the in-flight id
  per chat and ignores lower/equal targets (`crates/tg-app/src/reads.rs`),
  with lower/equal/coalesce regression tests.
- **A03 closed** — fixed in `0b5f736`: a confirmed edit targets the captured
  chat/feed instead of silently returning after a chat switch.
- **A04 closed** — `Preferences`/`WindowGeometry`/`DraftsFile` carry a schema
  version and struct-level serde defaults, legacy shapes load, unreadable
  files are preserved as `.invalid` (`crates/tg-app/src/persist.rs`), with
  tests for each shape.
- **A06 closed** — reply/forward/typing/retry/dismiss intents are all
  chat-qualified at production and validated against the captured chat.
- **A09 closed** — the startup banner only prints a parsed host:port or
  `invalid`, never the raw `TG_MT_PROXY_ADDR` value, with redaction tests.
- **A02 closed in code (live receipts Manual-pending)** — `ChatRead` is
  emitted only after server confirmation (`2777beb`); a failed read
  restores the badge and retries its target exactly once. `MarkRead` with
  no loaded target no longer clears the badge locally (nothing to confirm).
- **A07 closed in code (live delivery Manual-pending)** — grammers-typed
  suppression and the worker bypasses (`0b5f736`), plus typed TDLib codes
  end-to-end (`td_core::TdError`), the shared
  `tg_app::worker::is_ignored_error`, and suppressed shell connect paths
  (`6fe1fe9`). A live 406 delivery was never exercised.
- **A08 closed in code (supersedes the earlier “partial” line)** — direct
  path-logging vectors closed and duplicate toast/status `eprintln` sinks
  removed (`6fe1fe9`); `sanitize_error_text` wired into every user-facing
  worker error (`f351df3`). Residual generic-`%error` tracing exposure is
  tracked as A10 (open), not A08.
- **A12 closed** — the remaining Win32 blocks in `taskbar.rs` carry their own
  `// SAFETY:` comments (`5ba1462`); lifetime completeness was not audited
  beyond those preconditions.

## Findings

| ID | Severity | File:line | Evidence | Verified by | Process level | Proposed card |
| --- | --- | --- | --- | --- | --- | --- |
| A01 | High | `crates/tg-app/src/reads.rs:21–46`, `:77–82` | While a higher target is in flight, `ReadQueue::push` stores the lower one; `finished` yields it instead of `None`. | reading | risky | Regress lower/equal targets and coalesce at the highest requested read ID. |
| A02 | High | `crates/tg-app/src/worker.rs:95–101`, `:437–439`, `:678–686`, `:724–726`; `crates/tg-app/src/real.rs:884–887` | Initial reads bypass `ReadQueue::push`; `spawn_read` is only reached from the completion branch and has no initial enqueue. Both live direct `read` calls discard RPC errors and emit `ChatRead` anyway. The dormant task logs errors but reports completion without the outcome. | reading | risky | Connect the queue, preserve retryable failures, and distinguish local unread display from a confirmed server receipt. |
| A03 | High | `crates/tg-app/src/worker.rs:144–150` | Must-reach edit returns before the RPC if selection or editing state changed. Once issued, edit/delete/send failures are surfaced (`:166`, `:185`, `:599–602`); upload failure sets the row failed and shows a toast (`:662–672`). | reading | normal | Make a confirmed edit depend on its captured chat/message target after a switch. |
| A04 | High | `crates/tg-app/src/persist.rs:14–21`, `:48–56`, `:108–138` | `Preferences` and `WindowGeometry` lack schema versioning and struct-level defaults; only `show_unread_count` has a serde default. Drafts are a bare map. Missing required fields or a parse error silently fall back to default preferences or empty drafts. Both saves already use the same atomic writer (`:141–157`). | reading | normal | Version persisted JSON, load legacy shapes with defaults, and preserve unreadable originals. |
| A05 | Medium | `crates/tg-app/src/worker.rs:287–291`, `:395–399`, `:475`, `:519`, `:736–771`; `crates/tg-ui/src/shell.rs:227–253` | No chat-selection epoch or cancellation token. History waits in the serial worker; media results are chat/message-scoped; the photo viewer checks both IDs; avatars remain globally keyed. Profile is an unscoped delta and selection does not clear it. The shell's connection-attempt guard (`:1485`) is per reconnect. | reading | normal | Cancel pending selection-bound requests and reject stale results, including on A→B→A. |
| A06 | Medium | `crates/tg-app/src/action.rs:35–40`, `:73`, `:83–84`; `crates/tg-app/src/worker.rs:188–207`, `:282–286`, `:318–345` | Reply, retry and dismiss carry only a message ID; typing resolves the currently selected chat; forward carries destination but looks up its source via selection. Stale queued intents can target a different chat. | reading | normal | Capture source chat/identity when the intent is produced and validate it in the handler. |
| A07 | High | `crates/tg-app/src/worker.rs:150–185`, `:349–365`, `:599–602`; `crates/tg-ui/src/shell.rs:284–291` | No app-level RPC 406 suppression found. Generic RPC errors flow into a visible toast, login or status; local grammers RPC error formatting preserves the code. Actual 406 delivery was not exercised. | reading | risky | Inject a typed RPC 406 in tests and suppress user-visible output at the adapter boundary while preserving request failure state. |
| A08 | High | `crates/tg-core/src/tg/downloader.rs:296`, `:324`, `:340`, `:365`, `:370`; `crates/tg-core/src/tg/auth.rs:33–47`; `crates/tg-ui/src/shell.rs:284–291`, `:1450–1478` | Debug download events emit full cache paths. Session-directory/file creation errors also embed paths, and connection errors pass through UI and stderr. | reading | risky | Drop absolute paths from download events and sanitize startup errors before crossing into the UI. |
| A09 | Medium | `crates/tg-app/src/startup.rs:57–70`, `:74–106`; `crates/tg-ui/src/shell.rs:1553` | The banner does **not** print the session path: it emits `mock`/`present`/`absent`. It does print `TG_MT_PROXY_ADDR` verbatim; malformed configuration could include credentials. The SOCKS URL and bridge secret print only presence flags. | reading | normal | Limit the banner to a validated host/port or presence flag; cover redaction with synthetic values. |
| A10 | Medium | `src/main.rs:7`; `crates/tg-app/src/real.rs:260`, `:675`, `:731`, `:808`; `crates/tg-app/src/worker.rs:683`, `:836`, `:846`; `crates/tg-ui/src/shell.rs:287–290`, `:428`, `:463`, `:567` | No direct chat text, names, phone numbers, API hashes, codes or tokens found in the reviewed log expressions. Generic `%error`, `{error:#}`/`{error:?}` and echoed UI text are not redaction boundaries; live payload exposure beyond the confirmed paths in A08 is unverified. | hypothesis | normal | Exercise the error sinks with synthetic private fields and keep user-facing and diagnostic messages separate. |
| A11 | Low | `crates/tg-core/src/proxy_bridge/obfuscated.rs:32–41`, `:114–126` | Two runtime `expect` calls; both conversions rely on fixed-length inputs at current call sites. No other runtime matches for `unwrap`, `expect`, `panic!`, `todo!` or `unimplemented!` found after excluding test-only code. | reading | risky | Encode the fixed lengths in types or return errors with byte-level fixture coverage. |
| A12 | Medium | `crates/tg-ui/src/taskbar.rs:82–83`, `:96`, `:98–100` | Windows-only blocks at `:96` and `:98` lack their own `// SAFETY:` comments. The remaining blocks have comments; completeness of the Win32 lifetime/ownership arguments was not established. | reading | trivial | Document every Win32 precondition and verify COM/GDI handle lifetimes. |
| A13 | Medium | `crates/tg-core/src/tg/auth_session.rs:188–196`, `:203–222`, `:230–263`; `crates/tg-core/src/tg/downloader/cache.rs:126–136`, `:160–185` | Tokio guards span auth RPCs and cache I/O/downloads. These scopes serialize token transitions and protect cache publication/clear respectively; no deadlock was reproduced. The worker itself has no mutex guard across its awaits. | reading | risky | Define the necessary serialization and test stalled login, clear and cancellation before shrinking lock scopes. |
| A14 | Low | `crates/tg-app/src/mock.rs:151–154`, `:329–334`, `:439–454`; `crates/tg-core/src/tg/downloader/cache.rs:18`, `:56–67`, `:192–198` | `MockTg` takes a `std::sync::Mutex` in async trait methods; its upload gate is awaited after releasing the guard. The cache's synchronous publication mutex runs inside `spawn_blocking` and does not cross an await. | reading | normal | Keep mock locks scoped to in-memory work; keep publication off the async executor. |
| A15 | Medium | `crates/tg-app/src/worker.rs:638–647`, `:681–686`; `crates/tg-core/src/tg/downloader/cache.rs:27–36` | Upload and dormant read tasks drop their Tokio handles. Temporary-file cleanup detaches a blocking task intentionally; the proxy and real adapter instead retain task ownership. Chat-switch survival is expected for writes; disconnect/shutdown completion is unverified. | reading | normal | Own must-reach task completion across chat switches and define reconnect/shutdown semantics. |
| A16 | Medium | `crates/tg-ui/src/shell.rs:1494–1495`; `crates/tg-app/src/worker.rs:60–61`, `:79–103` | UI action/delta and read/upload completion channels are unbounded. Slow consumers or a blocked serial worker can accumulate messages; no runtime growth was measured. | reading | normal | Bound or coalesce the queues while preserving user actions that must reach the server. |
| A17 | Medium | `crates/tg-app/src/real.rs:146–154`, `:275–299`, `:764–815`; `crates/tg-app/src/state.rs:19`, `:124–149` | Dialog peer/read indexes have no explicit cap after insertion. Failed avatar cooldowns are removed on later success but otherwise kept. State bounds rows within a loaded feed but does not bound the number of chat keys created by `MessageUpsert`. | reading | normal | Add a many-chat fixture to measure retention and bound caches shown to grow. |
| A18 | Medium | `crates/tg-core/src/tg/auth.rs:39–47` | Unix `OpenOptions::mode(0o600)` sets the mode only on creation; an existing permissive session is not tightened here. Unix behavior was not run. | reading | risky | Test a synthetic pre-existing session under permissive Unix mode and enforce `0600` before SQLite opens it. |
| A19 | Low | `crates/tg-ui/src/links.rs:22`, `:42`; see module inventory below | Workspace source files have module/crate docs. The inline platform `imp` modules have no own doc comments; links has tests for URL validation, not native dispatch. Other files lack direct tests as inventoried below. | reading | trivial | Add platform-boundary documentation and targeted tests when those modules change. |
| A20 | Low | `crates/tg-app/src/mock.rs:264`; `crates/tg-core/src/tg/updates.rs:202–205` | One workspace `allow` for the mock fixture's argument count. `reconnect_delay_is_bounded` only asserts the constant's literal value. The emoji test also checks a lookup (`crates/tg-app/src/emoji.rs:174–180`), so it is not constant-only. | reading | normal | Exercise reconnect scheduling with controlled time; revisit the fixture suppression when changing its inputs. |
| A21 | Low | `crates/tg-app/Cargo.toml:16`, `:20`; `crates/tg-core/Cargo.toml:19` | Manual manifest/source comparison found no references to direct `tg-app` deps `thiserror` or `layout-core`, or `tg-core`'s `thiserror`. No additional unused direct dependency found; absence of compiler dead-code warnings is not proof that public APIs have callers. | reading | normal | Validate candidate removals in a separate dependency change. |
| A22 | Low | `crates/tg-ui/src/mem.rs:5–7`; `docs/decisions/DECISIONS.md:32` | The source doc's “only unsafe” claim describes an earlier state; the decision ledger records that earlier decision. Current blocks are inventoried below. | reading | trivial | Fix the stale rustdoc claim with the next Windows integration card. |

## Unsafe inventory

| Block at | Windows gate | Own `// SAFETY:` comment |
| --- | --- | --- |
| `crates/tg-ui/src/links.rs:32` | `imp`, `:21` | Yes, `:31` |
| `crates/tg-ui/src/mem.rs:28` | block at `:17–18` | Yes, `:26–27` |
| `crates/tg-ui/src/taskbar.rs:95` | `install`, `:82` | Yes, `:93–94` |
| `crates/tg-ui/src/taskbar.rs:96` | `install`, `:82` | No |
| `crates/tg-ui/src/taskbar.rs:98` | `install`, `:82` | No |
| `crates/tg-ui/src/taskbar.rs:113` | `install`, `:82` | Yes, `:111` |
| `crates/tg-ui/src/taskbar.rs:119` | `install`, `:82` | Yes, `:118` |
| `crates/tg-ui/src/taskbar.rs:125` | `install`, `:82` | Yes, `:124` |
| `crates/tg-ui/src/taskbar.rs:147` | `install`, `:82` | Yes, `:146` |
| `crates/tg-ui/src/taskbar.rs:152` | `install`, `:82` | Yes, `:151` |

## Module and file inventory

- No direct test in these crate/module files: `crates/tg-app/src/lib.rs`, `crates/tg-core/src/lib.rs`, `crates/tg-core/src/tg/transport/mod.rs`, `crates/tg-core/src/tg/transport/real.rs`, `crates/tg-core/src/utils/mod.rs`, `crates/tg-core/src/utils/text_parser/markdown.rs`, `crates/tg-ui/src/lib.rs`. The barrel modules have tested descendants; `markdown.rs` is exercised by the parent text-parser tests. Native platform behavior is distinct from pure unit tests.
- Over 300 lines, including inline tests: `bakeoff/iceman.rs` (356); `crates/layout-core/src/wrap.rs` (306); `crates/tg-app/src/mock.rs` (665), `model.rs` (359), `real.rs` (1162), `state.rs` (763), `worker.rs` (1471); `crates/tg-core/src/tg/auth_session.rs` (308), `client.rs` (1072), `downloader.rs` (395); `crates/tg-ui/src/feed.rs` (747), `shell.rs` (2011), `sidebar.rs` (523).
- Runtime/test source TODO/FIXME markers: none found under `src/`, `crates/`, `tests/` or `bakeoff/` (literal, case-sensitive search). Rustdoc: see the command result in [CLEANUP_REPORT.md](history/CLEANUP_REPORT.md).

## Invariants checked and remaining evidence

- The worker applies canonical deltas and prioritizes actions (`crates/tg-app/src/worker.rs:79–109`); the shell applies snapshots to its own view state. Startup configuration/preferences are read during `App::default` (`crates/tg-ui/src/shell.rs:93–127`); persistence and web-link launch in update dispatch through background tasks (`:158–183`, `:742–762`).
- Must-reach sends/deletes are chat-scoped; upload completion crosses selection changes using the original chat and `random_id` (`crates/tg-app/src/worker.rs:638–672`). No chat-switch abort found for must-reach work. The other request-class observations are A02, A03, A05 and A06; broader classification remains an owner decision in [REQUEST_CLASSES.md](decisions/REQUEST_CLASSES.md).
- `SqliteSession`, SRP, and update catch-up remain in core (`crates/tg-core/src/tg/auth_session.rs:111–127`, `:229–263`; `crates/tg-core/src/tg/updates.rs:180–190`). Core uses grammers' default connection retry policy (`crates/tg-core/src/tg/auth.rs:67–76`); live `FLOOD_WAIT`, pts/qts/seq persistence across reconnect, proxy behavior and reported transport/media issues remain Manual-pending. No live account used.
- Persistence uses same-directory temp/create-new, sync, and rename before publishing (`crates/tg-app/src/persist.rs:141–157`); no non-atomic production JSON writer found. Startup config TOML is a separate loader (`crates/tg-app/src/layout_config.rs`).
- Instrumentation calls the opt-in `perf::record` seam (`crates/tg-core/src/perf.rs`, `crates/tg-app/src/worker.rs:362–364`). Existing regression-test chronology and historical owner reviews were not inferred from source.

## Appendix: direct dependency licenses

The all-platform offline metadata invocation failed because `android-activity v0.6.1` is not cached. Values below are the `license` fields from `cargo metadata --format-version 1 --offline --locked --filter-platform x86_64-pc-windows-msvc`. All direct declarations in the workspace manifests are represented, including dev and Windows-target dependencies. The table does not assess transitive dependencies or license compatibility.

| License field | Direct packages (resolved versions) |
| --- | --- |
| `GPL-3.0-or-later` | `layout-core 0.1.0`, `tg-app 0.1.0`, `tg-core 0.1.0`, `tg-ui 0.1.0` |
| `MIT` | `arboard 3.7.0`, `dotenvy 0.15.7`, `iced 0.14.0`, `rfd 0.15.4`, `tokio 1.54.1`, `tracing 0.1.44`, `tracing-subscriber 0.3.23` |
| `MIT OR Apache-2.0` | `aes 0.8.4`, `anyhow 1.0.105`, `chrono 0.4.45`, `ctr 0.9.2`, `dirs 5.0.1`, `grammers-client 0.12.0`, `grammers-mtproto 0.12.0`, `grammers-session 0.12.0`, `image 0.25.10`, `rand 0.8.8`, `serde 1.0.229`, `serde_json 1.0.154`, `sha2 0.10.9`, `thiserror 1.0.69`, `toml 0.8.23`, `windows 0.62.2` |

| Workspace member | Direct dependencies |
| --- | --- |
| `layout-core` | None |
| `tg-core` | `aes`, `anyhow`, `chrono`, `ctr`, `dirs`, `grammers-client`, `grammers-mtproto`, `grammers-session`, `image`, `rand`, `sha2`, `thiserror`, `tokio` (also dev), `tracing` |
| `tg-app` | `anyhow`, `chrono`, `dirs`, `dotenvy`, `layout-core`, `rand`, `serde`, `serde_json`, `tg-core`, `thiserror`, `tokio`, `toml`, `tracing` |
| `tg-ui` | `anyhow`, `arboard`, `chrono`, `iced`, `layout-core`, `rfd`, `tg-app`, `tokio`, `tracing-subscriber`, `windows` (Windows only) |
| `tg-rs` | `tg-ui`; dev: `layout-core`, `tg-app` |
