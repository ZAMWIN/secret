# DESIGN — decisions, provenance, deferred items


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

## D-L4 corrected: `td_execute` has no client id (lib-session-2)

L4 added `execute(client_id, request)` binding
`const char *td_execute(int client_id, const char *request)`. The
pinned tdjson 1.8.61 exports the **one-argument** form
(`const char *td_execute(const char *request)`); the parameter left
the C API before 1.8.61. The wrong binding puts the `client_id` in
the first argument register, which the callee reads as the request
pointer — an invalid-pointer call. L4 was marked Manual-pending and
was never live-run, so nothing depended on it: the client does not
call `execute` (`grep td_execute crates/` is empty).

Verified 2026-12-15 against the pinned DLL
(`target/release/build/tdlib-rs-*/out/tdlib/bin/tdjson.dll`) with a
`ctypes` one-argument call to
`{"@type":"getTextEntities","text":"@tg_rust hello"}` — it returns
`{"@type":"textEntities",...}`. The same probe shows
`td_get_log_verbosity_level` is **not exported** by 1.8.61 (the
`td_log.h` setters are exported but deprecated since 1.4.0 in favour
of the synchronous `setLogStream`/`setLogVerbosityLevel` requests).

Decision: `tdlib_rs::execute(request: Value)` is the public form
(additive, not in the client compile pin, so no shim is needed); the
processing is process-wide in 1.8.61.

## D-S1 log bridge scope

`tdjson.h` exposes exactly one current logging entry point,
`td_set_log_message_callback(max_verbosity_level, callback)`. The
`td_log.h` file setters and the fatal-error callback are deprecated
in 1.4.0+ and one of them (`td_get_log_verbosity_level`) is not even
exported by the 1.8.61 DLL, so this pass binds only the current
callback and leaves file logging / verbosity to the synchronous
requests (`setLogStream`, `setLogVerbosityLevel` — S3).

`logging::install` forwards lines to `log` (target `tdlib`) with the
documented mapping `0..=1 → error, 2 → warn, 3 → info, 4 → debug,
≥5 → trace`. The callback runs on TDLib threads, must not call TDLib
and must not unwind: the body is `catch_unwind`-guarded and copies
the borrowed buffer before returning. Verbosity `0` means TDLib
aborts on return, so it is logged at `error` and the message reaches
the sink before the process dies.

## D-S2 receive variants

`receive()` keeps its 2.0 s wait (compile-pin); the wait is now a
named constant. `receive_timeout`, `try_receive` (0.0 s) and
`receive_batch(max)` are additive. `receive_batch(0)` is empty and
makes no tdjson call, so unit tests can assert it without a loaded
DLL. Responses still go to the observer; only updates are returned.

## D-S4 `TdError`

`TdError { code, message }` plus `error_of` / `is_ok` classify a raw
JSON payload without touching generated types or FFI, so the module
builds under `build-script` too. A malformed error object stays an
error (code `0`, empty message) instead of becoming "ok"; a missing
`@type` is not an error. This is the single place to encode the
client's "406 is never shown" rule if it is adopted later (proposal).

## D-S3 typed synchronous layer

`crate::sync` wraps the whitelisted synchronous requests so a caller
does not need the `@extra` observer for answers TDLib already has:
text entities, markdown round-trips, MIME/extension lookups, JSON
conversion, options, log control, file-name cleaning, push receiver
id. The generated `functions` module stays async for everything else.

The whitelist was **verified against the pinned DLL**, not copied from
a newer TDLib source: `reference/td` here is 1.8.72, whose
`SynchronousRequests.cpp` lists methods that did not exist in 1.8.61.
Each of the 19 wrappers was called through `td_execute` on the 1.8.61
DLL and returned a real response (`{"@type":"ok"}` for the setters,
typed objects for the rest); `getPushReceiverId` answered with a TDLib
`error` object, which is still a synchronous response. A unit test
asserts every name is a function in `tl/api_1.8.61.tl`, so a future
schema bump that drops one fails the build instead of leaving dead
code.

`classify` maps a null pointer to `TdError { code: -1 }` ("not
synchronous") instead of hanging: calling a non-whitelisted method
through `td_execute` returns null, and that must never look like an
empty result. Decode failures carry a position only, same rule as the
generated functions.

Not wrapped on purpose: `getLanguagePackString`, `getPhoneNumberInfoSync`,
`getThemeParametersJsonString`, `searchQuote`, `getChatFolderDefaultIconName`
and the per-tag log setters — their sync status at 1.8.61 is unverified
(they need complex arguments to probe). They stay on the async path
until someone verifies them.

## D-S5 generator regression tests

The `types`, `enums` and `functions` emitters had no tests while the
rules they encode grew (L1 defaulted fields, the `Update`-only raw
catch-all, typed decode errors). Each module now builds a tiny schema
through the real parser and asserts on the emitted text:

- `enums`: exactly one `Unknown(serde_json::Value)` variant and it is
  in `Update`; other unions keep the derived `serde(tag = "@type")`;
  bots-only constructors disappear without `bots-only-api` (bare
  variant name, because a zero-parameter update has no payload).
- `types`: builtin and optional fields get `#[serde(default)]`,
  enum-typed fields do not; bots-only parameters are gated.
- `functions`: the signature stays `async` with `client_id` last,
  capitalised result types resolve to `crate::enums` (matching the
  real `getMe = User`), and decode failures are typed errors with no
  `unwrap`/`panic!` in the generated path.

The fixtures follow the schema's real doc syntax (`//@field text`,
not `//@param field text`), which the parser keys on; a fixture in
the wrong form silently loses its descriptions and would have made
the gating tests vacuous.

## D-S6 schema diff helper

`tdlib-rs-parser/examples/schema_diff.rs` compares two `.tl` files
through the same parser the build uses, so a schema bump can be
reviewed mechanically instead of by grep. It reports added/removed
constructors and functions, and with a focus file it exits non-zero
only when a **removed** TL name is one the client compiles against.

Focus names are normalized (lower case, separators dropped) because
the pin in COMPATIBILITY.md is written in Rust (`get_me`) while the
schema says `getMe`; without that step the check could never match.
Run against 1.8.61 → 1.8.71 with the pin's code blocks as the focus
file, it reports 394/29 constructors and 161/3 functions and
`focus: no removed name is used by the focus set` — the measured
answer to "would the 1.8.71 upgrade break the client" (the owner's
decision on the upgrade itself is unchanged).

The example skips the schema's leading bare-type declarations
(`double ? = Double;`), which the parser does not implement, the same
way the generator does.

## Static single-exe

<!-- OWNER DECISION --> A decision on PACK-1 is pending. The ported static wiring
(external OpenSSL/zlib modes, C++ stdlib detection, `libzs`/`Mswsock`)
is the prerequisite; actually building/serving static tdjson 1.8.61
artifacts is the later owner slice in L5 proposals.
