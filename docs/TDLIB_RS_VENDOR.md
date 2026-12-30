# TDLIB_RS_VENDOR — vendored tdlib-rs: current state

State after the lib-session-2 development pass (2026-12-15 +04:00;
per-slice evidence journal: [lib/PROGRESS.md](lib/PROGRESS.md)).
This note is the **single source** for the library's current state;
`vendor/README.md` remains the patch list of record and
[lib/DESIGN.md](lib/DESIGN.md) the provenance/design record.
[Archived vendor review](history/TDLIB_RS_REVIEW.md) is historical/superseded
(TDRS-1 audit; kept for history only). The cookbook, PORTING.md,
NOTICE and ARCHITECTURE.md cross-link here instead of restating state.

## What it is

- `vendor/tdlib-rs/` — a **private** vendored copy of tdlib-rs,
  version **`1.4.0+td1.8.61.tg.1`** (base 1.4.0 satisfies td-core's
  `version = "1.4"`; build metadata names the pin), loaded via
  `[patch.crates-io]` in the root `Cargo.toml`. Not a public fork:
  nothing is published, no git dependency.
- tdjson pinned at **1.8.61**, SHA-256-verified download
  ([archive pins](../vendor/tdlib-rs/tdjson.sha256) for Windows and Linux
  x86-64). Windows caches it under `%LOCALAPPDATA%\tg-rs\td-cache`. Runtime version gate lives in
  td-core (unchanged). Vitlav's 1.8.71 default download path is
  **not** enabled.
- Licence MIT OR Apache-2.0 (upstream + vitlav content, same terms;
  texts in `vendor/tdlib-rs/LICENSE-*`).

## Linux x86-64 archive

The [v1.4.0 release](https://github.com/FedericoBruzzone/tdlib-rs/releases/tag/v1.4.0)
publishes the digest for the [Linux zip](https://github.com/FedericoBruzzone/tdlib-rs/releases/download/v1.4.0/tdlib-1.8.61-linux-x86_64.zip).
The two regular files `libtdjson.so` and `libtdjson.so.1.8.61` are identical.
The ELF SONAME is `libtdjson.so.1.8.61`. The library needs glibc symbols
through `GLIBC_2.38`, OpenSSL 3, zlib, `libc++.so.1`, `libc++abi.so.1`,
`libunwind.so.1`, `libm.so.6`, `libgcc_s.so.1` and the x86-64 glibc loader.
It has no RPATH or RUNPATH. The root build script sets the
[executable RUNPATH](decisions/DECISIONS.md#linux-debug-launch-2026-12-30).
[Direct launch on Arch](ROADMAP.md#arch-linux-and-hyprland-follow-up) is Manual-pending.

## Layout

| Path | Role |
|---|---|
| `build.rs` | Schema selection, pinned+verified download, API generation, fallible-shape guard, regen pin check |
| `src/lib.rs` | `create_client` / `receive` (+`receive_timeout`/`try_receive`/`receive_batch`) / `execute`, `@extra` observer plumbing, `TDLIB_VERSION`, compile-pin test |
| `src/error.rs` | `TdError` + `error_of` / `is_ok` classifier (pure, no FFI) |
| `src/logging.rs` | TDLib internal log → `log` bridge (`install`/`uninstall`, panic-guarded callback) |
| `src/sync.rs` | Typed wrappers over the synchronous requests (`td_execute`), whitelist verified on the pinned DLL |
| `tdlib-rs-parser/examples/schema_diff.rs` | Schema diff helper: added/removed constructors and functions, plus a focus-file check |
| `src/tdjson.rs` | FFI: `td_create_client_id`, `td_send`, `td_receive`, `td_execute(request)` (one argument in 1.8.61), `td_set_log_message_callback` |
| `src/observer.rs` | `@extra` request/response matching (poison-recovering lock) |
| `src/build.rs` | `tdlib_rs::build::build` entry used by `crates/td-core/build.rs` (second download path, same SHA pin since L0) |
| `src/local_tdlib.rs`, `src/external_libs.rs` | Installed-TDLib detection; static-link dependency modes (vitlav) |
| `tdlib-rs-gen/`, `tdlib-rs-parser/` | Vendored generator crates (path build-deps), locally patched |
| `tl/api.tl` == `tl/api_1.8.61.tl` | Pinned schema (gift doc-fix applied) |
| `tl/api_1.8.71.tl` | Bundled upgrade candidate (unused by the pin) |
| `tl/generated.sha256` | Regen pin for the generated API (bots-only-api off) |

The vendored crate is its own workspace root
(`[workspace] members = [".", "tdlib-rs-gen", "tdlib-rs-parser"]`);
it is **not** a member of the tg-rs workspace — library gates run
inside `vendor/tdlib-rs/` (see [lib/TESTING.md](lib/TESTING.md)).

## Hardening included (L0–L4)

1. **Gift**: `gift.background` restored as `Option<_>` via the
   "may be null" doc-fix (vitlav `1ce743a` pattern on 1.8.61);
   tdjson 1.8.61 omitting the key parses as `None`.
2. **Fallible codegen**: generated functions map decode failures to
   typed `types::Error` (code −1, function name + position only);
   no `from_value(...).unwrap()` in generated output (build guard
   fails on regression). Scheme drift is a failed request, not a
   panic; `td_core::call` stays as containment.
3. **Drift-tolerant updates**: `Update` has an `Unknown(Value)`
   variant — unknown `@type` or mismatched known payloads are
   preserved raw and round-trip. Other enums unchanged on purpose
   (client binds them with irrefutable `let`; a variant there is
   breaking). Generated structs default missing **builtin** fields
   (`#[serde(default)]`); extra fields ignored; mistyped → `Err`.
4. **Schema-of-installed**: generation schema selected by
   `TDLIB_RS_TL_FILE` > installed TDLib's `tl_schema`/bundled
   `api_<version>.tl` > pinned `api.tl`; download path warns on
   override (vitlav `0272eff`+`30969b5`+`f3bc555`).
5. **Download**: `TDLIB_RS_DOWNLOAD_URL` may override the base URL
   in both paths; the SHA-256 pin still applies to the result
   (mismatch fatal); URL tag is the constant `1.4.0`, never the
   crate version string.
6. **Regen pin**: deterministic generation from `api_1.8.61.tl` is
   hash-pinned; drift fails the build (update pin only with an
   intentional, reviewed generator/schema change, same commit).
7. **`build-script` feature**: build-dependencies link only the
   `build` module (no API, no tdjson) — client adoption pending.
8. **Static wiring**: external-libs modes, C++ stdlib detection,
   `libzs.lib`, `Mswsock` ported (vitlav); actually linking static
   artifacts remains Manual-pending (owner-built tdjson).
9. **`td_execute`**: `tdlib_rs::execute(Value)` for synchronous local
   queries, bypassing the async observer. The L4 binding passed a
   `client_id`; tdjson 1.8.61 dropped that parameter from the C API,
   so the signature is corrected (lib-session-2) and the one-argument
   form was verified against the pinned DLL.
10. **Log bridge**: `logging::install(max_verbosity_level)` forwards
    TDLib's internal log into `log` (target `tdlib`) through the only
    current C entry point; the callback is `catch_unwind`-guarded and
    never calls TDLib. File logging/verbosity stay on the synchronous
    requests (the `td_log.h` setters are deprecated, and 1.8.61 does
    not export the verbosity getter).
11. **Receive variants and error classifier**: `receive_timeout`,
    `try_receive`, `receive_batch(max)` (additive; `receive()` keeps
    its 2.0 s wait), `TdError`/`error_of`/`is_ok`, and
    `TDLIB_VERSION` exported from the build script (no duplicated
    literal).
12. **Typed synchronous layer**: `tdlib_rs::sync` wraps 19 requests
    that TDLib answers synchronously (text entities, markdown, MIME,
    JSON, options, log control, file-name cleaning, push receiver id).
    The whitelist was verified by calling the pinned 1.8.61 DLL, not
    copied from a newer source; a schema test fails if a name leaves
    `api_1.8.61.tl`.
13. **Generator regression tests**: the `types`, `enums` and
    `functions` emitters now have unit tests pinning the Update-only
    catch-all, the defaulted-builtin rule and the typed decode-error
    path — the invariants that matter on the next schema bump.

## Compatibility

The client-used surface (52 functions / 56 types / 38 enums, exact
list in [lib/COMPATIBILITY.md](lib/COMPATIBILITY.md)) is
source-compatible and pinned by a compile test in
`vendor/tdlib-rs/src/lib.rs`. Breaking changes require a proposal,
not a silent client edit. `crates.io` latest remains 1.4.0 — there
is no registry update to apply (see TDLIB_RS_REVIEW addendum).

## Deferred / OWNER DECISION

- **zip 9**: **approved 2026-12-14** and applied in the follow-up
  (`zip = "9"` in both manifest dependency sections; zip 9's
  `ZipFile::name() -> Result` handled in both download extractors).
  Rationale: zip 8.6 has known vulnerabilities reachable via
  `download-tdlib`, which is active here; build-dependency risk is
  low. No longer an open decision.
- **tdjson 1.8.71 upgrade**: now **optional** (owner 2026-12-14);
  the gift fix is already an `Option` field, so an upgrade is worth a
  slice only when a concrete API/fix is needed. Before that slice,
  check `api_1.8.71.tl` for `updateMessageViews` and a live-pin
  variant; both are absent today, so the client's workarounds stay.
  Recorded windows-x86_64
  sha256 `72b8ff565a39fc6d831d62f82528189ba6cf3b27caf71353ef6c5a14e154d714`
  (re-verify from two downloads before pinning); `updateMessageViews`
  does **not** exist in `api_1.8.71.tl`.
- **Static single-exe** (PACK-1): wiring done, artifacts/compare is
  owner work.
- **Root `Cargo.lock`**: regenerated by cargo during the pass;
  commit separately (`chore: lockfile after vendor hardening`),
  never swept into a client code slice (lesson 2026-12-02).
- **Release zip**: rebuild `dist/` with `tools/package-release.ps1`
  **before** any live smoke; the 2026-12-12 zip predates the vendor
  hardening and the ADR 0010 gate would otherwise test a stale exe.
  Static single-exe remains a separate, owner-gated packaging slice
  with a clean-directory smoke.

Manual-pending (owner, live tdjson): unknown-update handling,
`td_execute` through the crate API (`getTextEntities`), log lines from
a real tdjson reaching `tracing`, static-link attempt.
