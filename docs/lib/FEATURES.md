# FEATURES — status matrix

> Owner decision (2026-12-14 +04:00): former gate markers are kept in HTML comments only; public development proceeds. Live checks are not claimed as passed - PASS entries stay in the evidence journal.


Statuses in use: `Auto`. <!-- `Manual-pending` --><!-- `OWNER DECISION` -->
`Auto` = backed by code + tests in this tree. Live behaviour of a
Live behaviour of a real tdjson binary awaits an owner run. <!-- Manual-pending -->

| Surface | Status | Evidence / note |
|---|---|---|
| Pinned tdjson 1.8.61 download with SHA-256 verify + cache | Auto | `vendor/README.md` patches 3/5; L0 extends the pin to the `src/build.rs` path |
| Generated getters return `Err` on decode failure (no unwrap) | Auto | Post-process (pre-L2); generator-native from L2 |
| Runtime version gate (td-core) | Auto | Client-side, untouched here |
| Bundled schemas `api_1.8.61.tl`, `api_1.8.71.tl`; schema-of-installed selection (`TDLIB_RS_TL_FILE`, local pkg-config, system pkg-config) | Auto | L0; selection logic unit-tested where pure |
| `TDLIB_RS_DOWNLOAD_URL` override (hash pin still enforced) | Auto | L0 |
| `build-script` feature for build-dependencies | Auto | L0; client adoption is a proposal |
| Static external-libs wiring (OpenSSL/zlib modes, C++ stdlib, `libzs`, `Mswsock`) | <!-- Manual-pending --> | Code ported in L0; a static link needs owner-built artifacts to verify |
| `Gift.background: Option<_>` (doc-fix, field restored) | Auto | Gift fixtures in vendor + existing td-core test |
| `Update::Unknown(Value)` catch-all with round-trip | Auto | L1 tests; client discards via its wildcard arm |
| Missing builtin fields default in generated structs | Auto | L1 fixtures |
| Vendored generator (parser+gen as path build-deps), fallible functions, bare-type recursion | Auto | L2 |
| Deterministic regen + generated hash pin; version `1.4.0+td1.8.61.tg.1` | Auto | L3 |
| Additive `td_execute` / `execute` | Auto | L4; live local queries (need a real tdjson) <!-- Manual-pending --> |
| zip 9 bump (`6b06864`) | Auto | Owner-approved 2026-12-14, applied in both extracts/manifests; root `Cargo.lock` committed separately |
| tdjson 1.8.71 upgrade | <!-- OWNER DECISION --> | L5 proposal with sha256; not in this pass |
| Static single-exe (PACK-1) | <!-- OWNER DECISION --> | Prereq wiring ported; artifacts are owner work |
| Public fork / publishing | <!-- OWNER DECISION --> | Explicitly out of scope |
