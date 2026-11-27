# tg-rs delivery report

## Delivered

S0–S12 are recorded in [PROGRESS.md](PROGRESS.md), with workflow-level evidence
in [the feature matrix](docs/FEATURES.md) and trade-offs in
[the decisions log](docs/decisions/DECISIONS.md). The desktop has one worker
that owns dialog, history and outbox state. It emits Slint snapshots and row
deltas. The temporary `v2` Cargo feature and parallel app core are retired.

The real and mock text transports use the same desktop outbox. The real path
uses the selected dialog's current peer reference and preserves the nonce on
retry. The persisted SQLite session, grammers SRP, gap-aware update stream and
SOCKS5→MTProto bridge remain in use. All automated verification is offline;
account workflows and native Windows visuals are **Manual-pending** in the
[25-case checklist](MANUAL_TESTS.md).

## Performance

On Windows, `--mem-report` opens a 960×680 headless Slint software window,
ingests 10,000 synthetic messages and 1,000 dialogs, and times 64 scroll
events including rendering. Startup is measured to the first fixture frame.
The mode returns before initializing the Telegram client or proxy.
Run it with `cargo run --bin tg-rs -- --mem-report` from the repository root.

Three runs per revision, using the same fixture on Rust 1.99.1. The two S11
columns use `opt-level=0` for `tg-rs` and are directly comparable. The final
column uses the project's dev optimization level (`opt-level=1`). All three
builds disabled debug info for `tg-rs`.

| Metric | Target | Before S11 (`c7b57dc` + harness) | After S11 (`540cb0d`) | S12 (optimized) |
| --- | ---: | ---: | ---: | ---: |
| Startup | ≤2,000 ms | 26.54–30.14 ms | 26.02–29.75 ms | 8.60–10.64 ms |
| Idle working set | ≤150 MiB | 19.92–20.93 MiB | 19.79–19.81 MiB | 17.80–17.82 MiB |
| Loaded working set | ≤250 MiB | 329.36–330.48 MiB | 39.38 MiB | 36.71–36.77 MiB |
| Scroll p95 | — | 235.00–270.94 ms | 37.00–38.94 ms | 8.12–15.62 ms |
| Worst scroll, across runs | ≤50 ms | 307.51 ms | 53.48 ms | 17.73 ms |
| Retained history / dialogs | ≤500 / ≤1,000 | 10,000 / 1,000 | 500 / 1,000 | 500 / 1,000 |

The managed disk cache has 152 MiB for completed files (including new avatar
entries) and reserves 48 MiB for up to three 16 MiB in-progress files. Startup
reclaims interrupted files and applies the LRU limit to existing entries.
The previous avatar directory is left on disk; it is outside the new cache.

The UI shares decoded pixel buffers with the worker. The configured sizes
for 500 previews, 1,000 avatars, one open lightbox, 32 queued previews and
one queued lightbox account for about 55.2 MiB of decoded output. A 1440×1440
PNG fixture checks the RGBA byte count, queue slot lifetime, and shared Slint
buffer. The decoder processes one file at a time with input, dimension and
allocation limits. Decoder scratch allocations and renderer textures are
separate from that estimate.
The text stress fixture does not measure peak media memory or native window
timings.

## Verification

The offline gates are formatting, strict Clippy for all targets and features,
`cargo test --all` (162 passed), `cargo doc --no-deps`, and gitleaks for the staged diff
and repository history. Test counts and commit IDs are in [PROGRESS.md](PROGRESS.md).
Windows test linking used per-command `opt-level=0` and `debug=0` overrides for
`tg-rs` with incremental compilation disabled; the project profile was unchanged.
The protocol fixtures use in-process channels and duplex streams.

## Known limits

- History paging stops at 500 cached rows. A search result can open a different
  window in older history; reply links jump within the loaded window.
- The highest-resolution cached photo is downsampled to fit the lightbox's
  1440-pixel cap. Animated stickers show a placeholder.
- Folder and inbox unread counts reflect loaded dialogs. The forward picker
  lists loaded conversations. Upload cancellation applies before sending begins.
- Initial dialog loading, some individual commands and local index commits
  can occupy the app worker while awaiting results.
- Rust 1.95 is declared as MSRV. The automated checks used Rust 1.99.1;
  Rust 1.95 was not installed on the verification machine.
