# DESIGN — decisions, provenance, deferred items

> Owner decision (2026-12-14 +04:00): former gate markers are kept in HTML comments only; public development proceeds. Live checks are not claimed as passed - PASS entries stay in the evidence journal.


Session `lib-session-1`, 2026-12-13 +04:00. Base content: vitlav/tdlib-rs
(private, MIT/Apache-2.0 — same dual licence as upstream tdlib-rs).
Attribution is recorded here and in `vendor/README.md`; a client-side
`PORTING.md`/`NOTICE` row is a proposal in the handoff report.

## Provenance (vitlav commit → ported content)

| Vitlav commit | Content | Where it lands here |
|---|---|---|
| `9d5bf2b` | TL schemas 1.8.52/65/69/70/71 | Only `tl/api_1.8.71.tl` vendored (upgrade candidate, unused by the pin). The other four are **not** vendored: bloat with no consumer; add via `TDLIB_RS_TL_FILE` when needed. Recorded deviation. |
| `2557d87` | TL schema 1.8.61 | `tl/api_1.8.61.tl` (== `tl/api.tl` after the gift fix) |
| `30969b5` | Schema of local TDLib (`local_tdlib.rs`, version-aware lib name) | `src/local_tdlib.rs` + wiring in both `generic_build` copies |
| `0272eff` | Schema of system TDLib (pkg-config `tl_schema` / bundled `api_<ver>.tl` / `TDLIB_RS_TL_FILE`) | `tl_file()` selection in `build.rs`; `tl_schema` read from `tdjson.pc` under `PKG_CONFIG_PATH` via the ported parser (no new dependency for this lookup) |
| `f3bc555` | Warn when `download-tdlib` is combined with `TDLIB_RS_TL_FILE` | `build.rs` warning + docs |
| `c827e28` | `TDLIB_RS_DOWNLOAD_URL` base override | Both download paths. The SHA-256 pin still applies to whatever is downloaded; mismatch stays fatal |
| `ebbae74` | `build-script` feature (build-dependency sees only `build`) | Feature + `src/lib.rs` cfg gates + `build.rs` early return |
| `70f7810`+`36681b6`+`96234cc`+`c9a7433` | Static linking: C++ stdlib detection, system OpenSSL/zlib modes, `libzs.lib`, `Mswsock` | `src/external_libs.rs`, wired into both `generic_build` copies; `pkg-config` optional dep |
| `878169c` | Generator: follow bare types in recursion detection | Vendored generator (L2) |
| `1ce743a` | Gift without background (doc "may be null" on 1.8.65) | Same doc fix on `api_1.8.61` in L0 (see below) |

Our pre-existing local patches stay on top and are re-verified each
slice: SHA-256-pinned download + cache (`build.rs`), fail-loud
generated-code hardening post-process (replaced by L2's generator fix,
guard kept), runtime hardening in `src/lib.rs`/`src/observer.rs`,
`rerun-if-changed=tl/api.tl`. The second download path
(`src/build.rs`, used by `crates/td-core/build.rs`) gains the same
SHA-256/cache treatment in L0 — it previously downloaded unpinned.

zip 9 (`6b06864`): **owner-approved 2026-12-14** and applied in the
follow-up (manifest `zip = "9"` in both sections; zip 9's
`ZipFile::name() -> Result` handled in both extractors). Rationale:
zip 8.6's known vulnerabilities are reachable via `download-tdlib`,
which is active here; build-dependency risk is low. The original
patch text used `file.name().unwrap().into_owned()`; we prefer a
named error (`panic!("tdjson archive entry {i} has no readable name")`)
over an unwrap. Root `Cargo.lock` is committed separately as
`chore: lockfile after vendor hardening`.

Current-state single source is `docs/TDLIB_RS_VENDOR.md`; this file
records the decisions/provenance behind it.

## D-L0 Gift

Instead of deleting `gift.background` from the TL (the old patch),
restore the field and change its doc to
`Background of the gift; may be null if the gift has no background`
(vitlav `1ce743a` pattern). The generator's `is_optional` rule
(`; may be null`) emits `Option<...>`: tdjson 1.8.61 omitting the key
parses as `None`, and a newer tdjson sending it still parses. This
replaces patch 1 in `vendor/README.md`.

## D-L1 drift tolerance scope

Adding an `Unknown` variant to **every** generated enum is breaking:
the client binds function-result enums with irrefutable `let`
patterns in many places, and `crates/` is read-only here. So:

- `Update` (the unsolicited stream) gets `Unknown(serde_json::Value)`:
  known variants deserialize normally; anything else (unknown
  `@type`, or a known variant whose payload no longer matches) is
  preserved raw and round-trips through `Serialize`. The client
  matches `Update` with a wildcard arm, so this is compatible.
- Function responses keep typed `Err` on mismatch (decode failure
  error with function name + position; never the payload text).
- Missing **builtin** fields (ints, bool, float, string, bytes,
  vectors, options) get `#[serde(default)]` in generated structs;
  enum/struct-typed fields stay required, so a payload missing those
  is either `Unknown` (updates) or `Err` (calls) — never a panic and
  never a silently invented enum value. Extra fields are ignored by
  serde, as before.
- A per-enum `Unknown` for all enums remains possible later, but it
  is a breaking change needing a client shim slice (proposal).

## Static single-exe

<!-- OWNER DECISION --> A decision on PACK-1 is pending. The ported static wiring
(external OpenSSL/zlib modes, C++ stdlib detection, `libzs`/`Mswsock`)
is the prerequisite; actually building/serving static tdjson 1.8.61
artifacts is the later owner slice in L5 proposals.
