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
