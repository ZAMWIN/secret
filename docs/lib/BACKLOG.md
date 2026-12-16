# BACKLOG — library pass

First session (2026-12-13 +04:00): agent-proposed order. After this
session the order is owner-ordered; do not reshuffle silently.

1. L0 docs + inventory + base port from vitlav commits
   `9d5bf2b`+`2557d87`, `30969b5`+`0272eff`+`f3bc555`, `c827e28`,
   `ebbae74`, `878169c` (generator vendoring lands with L2),
   `70f7810`+`36681b6`+`96234cc`+`c9a7433`; gift doc-fix per `1ce743a`
   applied to `api_1.8.61` (see DESIGN for the vendored scope of each).
2. L1 drift-tolerant deserialization (Update catch-all + defaults).
3. L2 fallible vendored generator + bare-type recursion (878169c).
4. L3 deterministic regen + generated hash pin + version metadata.
5. L4 additive `td_execute`.
6. L5 handoff report + proposals.
7. ~~Deferred by boundary: zip 9 (`6b06864`)~~ — owner-approved
   2026-12-14 and applied in the follow-up; root `Cargo.lock`
   committed separately as `chore: lockfile after vendor hardening`.
8. Optional (owner 2026-12-14, no longer a pending decision): tdjson
   1.8.71 upgrade with sha256
   `72b8ff565a39fc6d831d62f82528189ba6cf3b27caf71353ef6c5a14e154d714`
   (windows-x86_64); upgrade only for a concrete API/fix need.
   `api_1.8.71.tl` lacks `updateMessageViews` and a live-pin variant
   (verified), so the current workarounds stay.

## lib-session-2 (2026-12-15, owner-directed "further development")

Owner asked to scan the project and add what the real TDLib/upstream
have that we do not. Scan result: upstream `main` (`33c56cd`) is
1.4.0 + CI/style only, `TralahM/tdlib-rs` is a bit-identical mirror,
and every functional vitlav commit is already ported — so the gap is
against TDLib's own C API, not against either Rust fork.

1. S1 log bridge + S2 receive variants + S4 `TdError` + the L4
   `td_execute` ABI fix — done (slice 1, see PROGRESS).
2. S5 generator regression tests (emitters `types`/`enums`/
   `functions`; `Update`-catch-all invariant) — done (slice 2).
3. S3 typed synchronous layer over `td_execute` (whitelist verified
   on the pinned 1.8.61 DLL; each name asserted present in
   `api_1.8.61.tl`) — done (slice 3).
4. S6 schema-diff tool (`tdlib-rs-parser` example) — done (slice 2);
   makes the 1.8.71 upgrade mechanical.
5. S7 build polish (`rerun-if-changed` for the pin files and
   `TDLIB_VERSION`) — done (slice 1); the generated `--check` mode is
   not needed: the regen pin already fails the build on drift.

Owner-gated, unchanged: tdjson 1.8.71 (do it after S5+S6), static
single-exe, public fork, CI in the repo.
