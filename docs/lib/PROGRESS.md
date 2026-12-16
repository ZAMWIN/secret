# PROGRESS — library pass journal (append-only)

## 2026-12-13 +04:00 — session start, inventory (pre-L0)

- Read: root `AGENTS.md`, `docs/TDLIB_RS_REVIEW.md` (+addendum),
  `docs/tdlib-cookbook.md`, `docs/ARCHITECTURE_REFERENCE.md`,
  `vendor/README.md`, `crates/td-core/Cargo.toml` + `src/lib.rs`,
  `crates/td-core/AGENTS.md`, `vendor/tdlib-rs/{Cargo.toml,build.rs,
  src/lib.rs,src/build.rs,src/tdjson.rs,src/observer.rs,src/generated.rs}`.
- Vitlav source cloned read-only to a temp dir for content diffing
  (not committed). Verified: our `tl/api.tl` == vitlav `api_1.8.61.tl`
  (`2557d87`) except the removed `gift.background` field.
- Inventory of the client-used surface extracted by regex over
  `crates/**/*.rs` (brace imports + `t::` alias expanded):
  52 functions, 56 types, 38 enums — see COMPATIBILITY.md.
  Note: the working tree carries uncommitted client changes; the
  inventory is of this tree, not of HEAD. Client counts are not
  restated beyond this inventory.
- Baseline gate attempt (before any vendor edit):
  `cargo test -p tdlib-rs` from root → exit 101, "not a member of
  the workspace". `cargo test` in `vendor/tdlib-rs/` → exit 101,
  "believes it's in a workspace when it's not". Deviation recorded
  in TESTING.md; fix (empty `[workspace]` in the vendor manifest)
  lands in L0.
- Manual-pending: nothing live was run; no account/session touched.

## 2026-12-13 +04:00 — L0 docs + inventory + base port

Ported by content from vitlav (provenance in DESIGN.md): bundled
`api_1.8.61.tl` (2557d87) + `api_1.8.71.tl` (9d5bf2b, upgrade
candidate only; the other four schemas of 9d5bf2b intentionally not
vendored — recorded deviation), schema-of-installed selection
(local_tdlib.rs, tl_file(), download-override warning), download-URL
override with the SHA pin kept, build-script feature, static
external-libs wiring (external_libs.rs, Mswsock). The `src/build.rs`
download path now shares the SHA-256 pin + cache. Gift: field
restored with the "may be null" doc-fix (1ce743a pattern);
`tl/api.tl` == `tl/api_1.8.61.tl` after the fix. Also: empty
`[workspace]` in the vendor manifest (gate deviation fix),
compile-pin test, example/doctest standalone-run fixes.

Library gates (working directory `vendor/tdlib-rs/`):

- `cargo test --features download-tdlib` → exit 0. Deviation from
  the `-p tdlib-rs` form: not a root-workspace member (TESTING.md);
  the feature is required to link tdjson.
- `cargo clippy --all-targets --all-features -- -D warnings` →
  exit 101 at build-script compile: upstream feature set is mutually
  exclusive by design (`compile_error!` for docs+pkg-config etc.),
  and `TDLIB_VERSION` is cfg'd out under `docs`. Deviation form
  `cargo clippy --all-targets --features download-tdlib,bots-only-api
  -- -D warnings` → exit 0 after fixing 9 newly-visible lints in
  `build.rs`/`src/build.rs` (collapsed if, chunks_exact, useless
  borrows in formatting). No new `#[allow]` added.
- `cargo fmt --all -- --check` (vendor) → exit 0;
  `cargo fmt --all -- --check` (root) → exit 0.

Downstream gates (root):

- `cargo clippy --all-targets --all-features -- -D warnings` →
  exit 101, **baseline red not caused by this pass**: 146 errors,
  all in `crates/layout-core`/`crates/tg-core` (untouched by this
  pass; the tree's uncommitted client changes add pedantic+nursery
  workspace lints). Scoped check `cargo clippy -p td-core -p tg-app
  --all-targets -- -D warnings` → exit 101 from the tg-core
  dependency only; **zero lint locations in td-core/tg-app/vendor**.
- `cargo test --all` → exit 0.
- `tools/check-doc-links.ps1` → exit 0.
- `cargo run -- --mock --smoke` → exit 0.

Manual-pending: static-link wiring needs owner-built static tdjson
artifacts to verify live. Blockers: zip 9 deferred (root lock is
read-only here; exact patch in DESIGN.md).

## 2026-12-13 +04:00 — L1 drift-tolerant deserialization

Generator vendored in-tree (`tdlib-rs-gen`/`tdlib-rs-parser` as path
build-deps, `vendor/tdlib-rs/tdlib-rs-gen|tdlib-rs-parser`, MIT/Apache
texts added). Generator changes:

- `enums.rs`: `Update` gains `Unknown(serde_json::Value)` via a
  private `UpdateKnown` mirror + manual serde impls (known variants
  unchanged, unknown/mismatched payloads preserved raw and
  round-trip). Other enums unchanged (breaking-change argument in
  COMPATIBILITY.md). Serialize goes through a `to_known()` helper so
  the huge match frame is released before nested serialization.
- `types.rs`: builtin-typed and optional fields get
  `#[serde(default)]` (missing → zero value); enum/struct-typed
  fields stay required.

Tests (vendor `src/lib.rs`): unknown update preserved + round-trips;
known update parses/serializes; missing builtin field defaults;
extra field ignored; mistyped field errors without panic.

Stack note: the 150-variant serde impls overflow the default thread
stack at opt-level 0 (reproduced); at the client's dev opt-level=1
they pass. Vendor manifest now mirrors `[profile.dev] opt-level = 1`
(standalone builds only; downstream uses the root profile). Library
compile at opt-level=1 took ~12 min standalone — recorded as the
known cost of the mirror enum; not in this pass to optimize.

Library gates (vendor dir):

- `cargo test --features download-tdlib` → exit 0 (15 lib tests).
- `cargo clippy --all-targets --features download-tdlib,bots-only-api
  -- -D warnings` → exit 0 (1 lint in the new test fixed; no allows).
- `cargo fmt --all -- --check` vendor → 0; root → 0.

Downstream gates (root):

- `cargo test --all` → exit 0 (includes the td-core gift regression).
- `tools/check-doc-links.ps1` → exit 0.
- `cargo run -- --mock --smoke` → exit 0.
- `cargo clippy -p td-core -p tg-app --all-targets -- -D warnings` →
  exit 101, same baseline tg-core errors as L0 (126 error lines);
  **zero lint locations in td-core/tg-app/vendor**.

Manual-pending: live unknown-update behaviour against a real tdjson
binary (owner). Note: `Update::Unknown` reaches the client's
existing wildcard arm and is discarded there — adoption (logging /
counting) is a client proposal in the handoff.

## 2026-12-13 +04:00 — L2 fallible codegen

- `tdlib-rs-gen/src/functions.rs`: generated epilogue now maps decode
  failures to typed `types::Error` (function name + serde position
  only) on both branches — same shape the old post-process produced.
- `build.rs`: line-based post-process removed; `assert_generated_fallible`
  guard fails the build if `from_value(response).unwrap()` sites
  return or decode-error sites disappear. Guard tests replace the
  transform tests (fallible sample passes; unwrap sample and empty
  sample panic with the named messages).
- `metadata.rs`: vitlav `878169c` ported by content (bare-type
  recursion detection + its tests); `defs_with_type` no longer
  panics on an unknown type name.
- `rustifier.rs`: one generator-side `unwrap()` (variant-name first
  char) made graceful. Remaining generator unwraps are in tests or
  provably-guarded parser spots.
- Verified in generated output: 0 `from_value(response).unwrap()`
  sites, 1384 decode-error sites.

Library gates (vendor dir):

- `cargo test -p tdlib-rs-gen -p tdlib-rs-parser` → exit 0.
- `cargo test --features download-tdlib` → exit 0.
- `cargo clippy --all-targets --features download-tdlib,bots-only-api
  -- -D warnings` → exit 0.
- `cargo fmt --all -- --check` vendor → 0; root → 0.

Downstream gates (root):

- `cargo test --all` → exit 0.
- `tools/check-doc-links.ps1` → exit 0.
- `cargo run -- --mock --smoke` → exit 0.
- `cargo clippy -p td-core -p tg-app --all-targets -- -D warnings` →
  exit 101, same baseline (126 error lines, all tg-core);
  **zero lint locations in td-core/tg-app/vendor**.

Manual-pending: none new. `td_core::call` remains as belt-and-braces
panic containment in the client (unchanged, by design).

## 2026-12-14 +04:00 — L3 deterministic regen + version metadata

- `tl/generated.sha256`: pin for generated output from
  `tl/api_1.8.61.tl` (bots-only-api off). Value taken from the
  client-configuration build output, then verified by regeneration.
- `build.rs`: `assert_generated_pinned` runs after generation
  (skipped for `TDLIB_RS_TL_FILE` overrides, other schemas, and
  bots-only-api). SHA helpers ungated from `download-tdlib` to
  `not(build-script)`.
- Build-script test `regen_from_pinned_schema_is_deterministic_and_pinned`:
  generates twice from the pinned schema, asserts byte equality,
  fallible shape, and the pin hash.
- Crate version `1.4.0+td1.8.61.tg.1` (satisfies the client's
  `version = "1.4"`; download URL tag stays the constant `1.4.0`).
  Root `Cargo.lock` regenerated locally by cargo (unstaged here —
  client commits it with the handoff proposals).

Library gates (vendor dir):

- `cargo test --features download-tdlib` → exit 0 (incl. regen pin test).
- `cargo clippy --all-targets --features download-tdlib,bots-only-api
  -- -D warnings` → exit 0.
- `cargo fmt --all -- --check` vendor → 0; root → 0.

Downstream gates (root):

- `cargo test --all` → exit 0.
- `tools/check-doc-links.ps1` → exit 0.
- `cargo run -- --mock --smoke` → exit 0 (first attempt interrupted
  by the user; rerun green).
- `cargo clippy -p td-core -p tg-app --all-targets -- -D warnings` →
  exit 101, same baseline (126 error lines, all tg-core); zero
  lint locations in td-core/tg-app/vendor.

Manual-pending: none new.

## 2026-12-14 +04:00 — L4 additive td_execute

- `src/tdjson.rs`: `td_execute` FFI + `execute()` (interior NUL →
  `None` before any FFI call; null response → `None`). The old
  `CString::new(...).unwrap()` in `send()` became a logged drop.
- `src/lib.rs`: public `execute(client_id, Value) -> Option<Value>`
  — synchronous local queries bypassing the async observer; error
  payloads returned as-is. Pinned in the compile-pin test.
- New tests: NUL rejection without FFI; compile-pin covers `execute`.

Library gates (vendor dir):

- `cargo test --features download-tdlib` → exit 0.
- `cargo clippy --all-targets --features download-tdlib,bots-only-api
  -- -D warnings` → exit 0 (one `items_after_test_module` in the new
  test placement fixed; no allows added).
- `cargo fmt --all -- --check` vendor → 0; root → 0.

Downstream gates (root):

- `cargo test --all` → exit 0.
- `tools/check-doc-links.ps1` → exit 0.
- `cargo run -- --mock --smoke` → exit 0.
- `cargo clippy -p td-core -p tg-app --all-targets -- -D warnings` →
  exit 101, same baseline (126 error lines, all tg-core); zero
  lint locations in td-core/tg-app/vendor.

Manual-pending: live `td_execute` against a real tdjson (owner);
client adoption is a proposal in the handoff.

## 2026-12-14 +04:00 — L5 handoff

Slices (all local commits on top of the pre-pass HEAD `d9bef0e`):

- `68e87ad` docs(lib): L0 inventory, docs tree, vitlav base port.
- `cc0e28d` feat(lib): L1 vendored generator, Update catch-all,
  builtin field defaults.
- `5136bcf` feat(lib): L2 fallible generator, recursion, build guard.
- `a7d8aa2` feat(lib): L3 deterministic regen pin + version metadata.
- `d372ee0` feat(lib): L4 additive `td_execute`.

Final gate state (per-slice runs above; code unchanged since L4):

- Library: test 0, clippy (client feature set) 0, fmt vendor/root 0.
- Downstream: `cargo test --all` 0, doc-links 0, mock smoke 0;
  clippy red only in baseline `tg-core` (126 lines, zero on the td
  surface) — pre-existing, from the client's uncommitted workspace
  lint config + newer toolchain, not from this pass.
- Invariants re-verified at handoff: `TDLIB_VERSION = "1.8.61"` in
  both build paths; `tdjson.sha256` untouched
  (`20f22651...e9de1  tdlib-1.8.61-windows-x86_64.zip`); generated
  output 0 unwrap sites / pin green; compile-pin green.

### OWNER DECISIONs (undecided, recorded not resolved)

- tdjson 1.8.71 upgrade slice (proposal below).
- Static single-exe for PACK-1: wiring ported, artifacts owner work.
- Public fork / publishing: out of scope by instruction.
- Dependency policy: zip 9 (below) needs a root-lock slice.

### Proposals to the client (exact texts; client applies its own edits)

1. Commit the regenerated root `Cargo.lock` (path-dep/version
   metadata delta from L1/L3; currently unstaged in the tree).
2. zip 9 slice (vitlav `6b06864`): `zip = "9"` in
   `vendor/tdlib-rs/Cargo.toml` (dependencies + build-dependencies)
   and `let name = file.name().unwrap().into_owned();` replacing the
   `file.name()` uses in both download extractors; commit lock.
3. `crates/td-core/Cargo.toml` build-dependency may add the
   `build-script` feature (L0) so td-core's build script links no
   tdjson; cookbook row: "`build-script` feature keeps the build
   module only".
4. `td_live.rs`: consider logging/counting `Update::Unknown(_)`
   (currently discarded by the wildcard arm) at debug level.
5. `td_execute`: `tdlib_rs::execute(client_id, json)` available for
   local synchronous queries (e.g. `getTextEntities`) without the
   async observer; cookbook row to add when adopted.
6. PORTING.md row: "vendored tdlib-rs generator patches (vitlav
   878169c recursion; local fallible codegen + Update catch-all) —
   see vendor/README.md and docs/lib/DESIGN.md".
7. 1.8.71 upgrade slice (owner): pin
   `72b8ff565a39fc6d831d62f82528189ba6cf3b27caf71353ef6c5a14e154d714`
   (windows-x86_64) for `tdlib-1.8.71-windows-x86_64.zip`, bump
   `TDLIB_VERSION` + `PINNED_TDLIB_VERSION` + `tl/generated.sha256`,
   regeneration uses the vendored `tl/api_1.8.71.tl`. Verified by
   grep 2026-12-14: **no `updateMessageViews` in `api_1.8.71.tl`**
   (nearest: `updateChatViewAsTopics`,
   `updateMessageLiveLocationViewed`) — live view counts still ride
   `updateMessageInteractionInfo` after the upgrade.

Manual-pending (owner live checks): real-tdjson smoke of unknown
update handling, `td_execute` local query, static-link attempt.

## 2026-12-14 +04:00 — owner-directed promotion to main docs

The owner lifted the session's write boundary for documentation:
current library state documented at `docs/TDLIB_RS_VENDOR.md`
(main tree) and this pass recorded in the main `docs/PROGRESS.md`
as a separate improvement entry. Code scope unchanged (no client
code touched by this promotion).

## 2026-12-14 (late) +04:00 — owner follow-up: zip 9, lockfile, single source

Owner decisions applied:

- **zip 9 approved** (`6b06864`): `zip = "9"` in both manifest
  dependency sections; both extractors now read zip 9's
  `ZipFile::name()` as a `Result` and panic with the entry index on
  an unreadable name instead of `unwrap()`. Reopened from deferred:
  zip 8.6 advisories are reachable through our active
  `download-tdlib`; build-dependency risk is low.
- **Root `Cargo.lock`**: to be committed alone as
  `chore: lockfile after vendor hardening`, not swept into a client
  slice (2026-12-02 lesson).
- **Release zip**: rebuild via `tools/package-release.ps1` **before**
  live smoke — the 2026-12-12 zip predates the vendor hardening.
- **Single source**: `docs/TDLIB_RS_VENDOR.md` = current state;
  `docs/TDLIB_RS_REVIEW.md` bannered historical/superseded;
  cross-links added in `docs/tdlib-cookbook.md`, `PORTING.md`,
  `NOTICE`, `docs/ARCHITECTURE.md`; `docs/lib/DESIGN.md` and this
  journal keep provenance/gates.
- **Standing rule**: both AGENTS.md now state the library agent may
  append one main-PROGRESS entry and edit `docs/TDLIB_RS_VENDOR.md`
  (plus the named one-off cross-links); `crates/` stays read-only.
- **1.8.71 optional**: upgrade only for a concrete API/fix need;
  `api_1.8.71.tl` verified to lack `updateMessageViews` and a live
  pin variant, so the existing workarounds stay. Static single-exe
  is a separate owner-gated packaging slice with clean-dir smoke.

Gates after the zip 9 change:

- Library (vendor dir): `cargo test --features download-tdlib` → 0;
  `cargo clippy --all-targets --features download-tdlib,bots-only-api
  -- -D warnings` → 0; `cargo fmt --all -- --check` → 0.
- Downstream: `cargo test --all` → 0;
  `cargo clippy --all-targets --all-features -- -D warnings` → 0
  (owner-landed client fixes since L5 cleared the old baseline);
  `cargo run -- --mock --smoke` → 0; `cargo fmt --all -- --check`
  → 0; `tools/check-doc-links.ps1` → 0.
  Scoped `cargo clippy -p td-core -p tg-app --all-targets
  -- -D warnings` → 101 from one unused `SemaphorePermit` in
  `crates/tg-app/src/mock.rs` (owner's newer test code, outside this
  pass; the required all-features root gate is green).
- Root `Cargo.lock` now resolves `zip 9.9.0`; committed separately as
  `chore: lockfile after vendor hardening`.

Release zip rebuilt 2026-12-14: `tools/package-release.ps1` → exit 0,
release build 20m04s, hash
`7ceebee66bdcb567d8653052be17cb0fddbd811a24390b747e6d033ee494eb74`;
SHA256SUMS/FIRST_RUN/NOTICE regenerated in `dist/tg-rs-0.1.0/`.
Manual-pending: owner live smoke on the NEW zip only (ADR 0010 gate);
other live checks unchanged.

## 2026-12-15 +04:00 - lib-session-2 slice 1: tdjson API completeness

Owner asked for a project-wide scan and further development of the
vendored crate ("what can we add/import from the real TDLib").
Scan result: upstream `FedericoBruzzone/tdlib-rs` main (`33c56cd`) is
1.4.0 plus CI/style only - its `src/lib.rs` is 69 lines with just
`create_client`/`receive`; `TralahM/tdlib-rs` is a bit-identical
mirror; every functional vitlav commit is already ported here. The
real gap is TDLib's own C API (`tdjson.h`), which we bound 4 of 10
entry points of.

**Live-ABI bug found and fixed.** tdjson 1.8.61's
`td_execute` takes one `const char *` argument - the `client_id`
parameter was dropped from the C API - while the L4 binding passed
the id first, which the callee reads as the request pointer. Probed
the pinned DLL (`target/release/build/tdlib-rs-*/out/tdlib/bin/
tdjson.dll`) with `ctypes`: the one-argument form returns
`{"@type":"textEntities",...}` for `getTextEntities` and
`{"@type":"optionValueString","value":"1.8.61"}` for
`getOption name:"version"`; `td_get_log_verbosity_level` is **not
exported** by 1.8.61. L4 was Manual-pending and the client never
called `execute`, so correcting the signature breaks nothing
(COMPATIBILITY.md notes it).

Slice 1 (S1 + S2 + S4 + part of S7):

- `execute(request: Value)` - corrected one-argument ABI.
- `logging::install` / `uninstall` bind `td_set_log_message_callback`
  (the only current logging entry point; the `td_log.h` setters are
  deprecated since 1.4.0 and the verbosity getter is not exported).
  Lines go to `log` target `tdlib`; the extern callback is
  `catch_unwind`-guarded, copies the borrowed buffer and maps
  `0..=1 -> error, 2 -> warn, 3 -> info, 4 -> debug, >=5 -> trace`.
- `receive_timeout`, `try_receive`, `receive_batch(max)`; `receive()`
  keeps its 2.0 s wait (compile pin) and the wait is now a named
  constant.
- `error::TdError` + `error_of` / `is_ok`: pure classifier, builds
  under `build-script` too, malformed error payloads stay errors.
- `TDLIB_VERSION` comes from `cargo:rustc-env` (no second literal);
  `rerun-if-changed` added for `tl/generated.sha256` and
  `tdjson.sha256` (editing a pin now re-runs verification).

Gates (vendor dir, each command separately, log tail read after the
exit code):

- `cargo fmt --all` -> 0; `cargo fmt --all -- --check` -> 0
- `cargo test --features download-tdlib` -> 0 (24 passed)
- `cargo clippy --all-targets --features download-tdlib,bots-only-api
  -- -D warnings` -> 0
  (`--all-features` is impossible: upstream features are mutually
  exclusive; recorded in TESTING.md)

Manual-pending (owner, live tdjson): log lines from
`logging::install` reaching `tracing`, one `execute` through the
crate API (`getTextEntities`), unknown-update handling.

## 2026-12-15 +04:00 - lib-session-2 slice 2: generator tests + schema diff

S5 (generator regression tests). The `types`, `enums` and `functions`
emitters had zero tests while the rules they encode kept growing.
Each module now generates a tiny schema through the real parser and
asserts on the emitted text: exactly one raw catch-all and only in
`Update`; other unions keep the derived `serde(tag = "@type")`;
builtin and optional fields get `#[serde(default)]` while enum-typed
fields stay required; bots-only constructors/parameters disappear
without `bots-only-api`; function signatures stay `async` with
`client_id` last; capitalised result types resolve to
`crate::enums` (the real `getMe = User` shape); decode failures stay
typed errors with no `unwrap`/`panic!`.

Fixtures use the schema's real doc syntax (`//@field text`). A first
draft used `//@param field text`, which the parser keys on as the
literal `param` name: the descriptions were silently dropped and the
bots-gating assertions could never fire. Caught by running the tests
before trusting them (6 failed, then green).

S6 (schema diff helper). `tdlib-rs-parser/examples/schema_diff.rs`
compares two `.tl` files through the same parser the build uses and
reports added/removed constructors and functions. An optional focus
file (one name per line, e.g. the code blocks of COMPATIBILITY.md)
makes the exit code 1 only when a **removed** name is one the client
compiles against. Focus names are normalized (lower case, separators
dropped) because the pin is Rust (`get_me`) and the schema is TL
(`getMe`).

S7 tail: `build.rs` now also re-runs when `tl/generated.sha256` or
`tdjson.sha256` changes, so editing a pin cannot reuse a stale
verification result (the `TDLIB_VERSION` const landed in slice 1).

Measured on the two schemas we keep (1.8.61 -> 1.8.71):

- `cargo run -q -p tdlib-rs-parser --example schema_diff -- tl/api_1.8.61.tl tl/api_1.8.71.tl` -> 0
  (`constructors: 394 added, 29 removed`; `functions: 161 added, 3 removed`;
  the schema's leading `double ? = Double;` / `string ? = String;` are
  skipped as unimplemented, same as the generator does).
- with a focus file built from the three pin code blocks in
  COMPATIBILITY.md -> 0, `focus: no removed name is used by the focus
  set`. The 1.8.71 upgrade would not remove anything the client
  compiles against; the upgrade decision itself stays owner-gated.

Gates (vendor dir unless noted, each command separately, exit code
read before any formatting command):

- `cargo fmt --all` -> 0; `cargo fmt --all -- --check` -> 0
- `cargo test --features download-tdlib` -> 0
- `cargo test -p tdlib-rs-gen --lib` -> 0 (30 passed)
- `cargo test -p tdlib-rs-parser --all-targets` -> 0 (19 + 1 passed)
- `cargo clippy --workspace --all-targets -- -D warnings` -> 0
- `cargo clippy --all-targets --features download-tdlib,bots-only-api -- -D warnings` -> 0
- downstream at the repo root: `cargo clippy --all-targets
  --all-features -- -D warnings` -> 0, `cargo test --all` -> 0,
  `cargo run -- --mock --smoke` -> 0, `cargo fmt --all -- --check` ->
  0, `tools/check-doc-links.ps1` -> 0

Manual-pending (owner): the 1.8.71 decision uses the diff numbers
above; no live account check applies to this slice.

