# TDLIB_RS_REVIEW — historical audit (superseded)

**Historical/superseded (2026-12-14).** This is the TDRS-1 audit record
and the addendum below; kept as audit history, not as the current
description of the vendored crate. The addendum's "Unverified" and
"OWNER DECISION" lines reflect the state at the time they were
written. Current single source for the vendor's state:
[TDLIB_RS_VENDOR.md](../TDLIB_RS_VENDOR.md); provenance/design:
[lib/DESIGN.md](../lib/DESIGN.md); patch list:
[vendor/README.md](../../vendor/README.md); per-slice gate evidence:
[lib/PROGRESS.md](../lib/PROGRESS.md). Do not add new current-state
claims here — append to those documents instead.

# TDLIB_RS_REVIEW — vendored tdlib-rs 1.4.0 / tdjson 1.8.61

Task TDRS-1. Scope: read-only review of the vendored `tdlib-rs` and its use
in `crates/`. No code was changed for this review. Claims not verified by
reading code in this pass are marked **Unverified**.

Method: regex grep over `crates/**/*.rs` for `tdlib_rs::functions::`,
`tdlib_rs::types::` and `tdlib_rs::enums::`, plus a second pass for brace
imports (`use tdlib_rs::types::{...}`) and the `use tdlib_rs::types as t`
alias in tests. Counts below state which pass they come from; both passes
include `#[cfg(test)]` code unless noted.

## 1. Inventory: what we actually use

Schema totals in `vendor/tdlib-rs/tl/api.tl` (14,936 lines): every
definition is a single line ending in `;` and containing `=` (verified by
script: 0 non-comment lines violate this), split by the
`---functions---` marker at line 10302.

| Denominator | Count | Source |
|---|---:|---|
| TL constructors | 1,994 | constructor lines before `---functions---` |
| TL functions | 956 | function lines after line 10302 |
| Distinct constructor result (abstract) types | 695 | distinct right-hand-side names of constructors |

| Used in `crates/` | Literal qualified grep | Expanded (imports/aliases) |
|---|---:|---:|
| `functions::*` | 35 | 35 |
| `types::*` | 33 | 48 |
| `enums::*` | 31 | 33 |

Expanded adds, over the literal grep: type `Chat` (imported as `TdChat`,
`crates/tg-app/src/td_real.rs:13`); enums `ChatList`, `MessageSender`
(`td_real.rs:12`); and 14 test-only types — `ChatTypeBasicGroup`,
`ChatTypePrivate`, `ChatTypeSecret`, `ChatTypeSupergroup`
(`td_real.rs:1710-1712`), nine names reached only via the `t::` alias in
tests (`td_real.rs:2019,2159,2199`: `Document`, `MessageAudio`,
`MessageDocument`, `MessageVideoNote`, `MessageVoiceNote`, `RemoteFile`,
`StickerFullTypeCustomEmoji`, `VideoNote`, `VoiceNote`), and
`AuthorizationStateWaitOtherDeviceConfirmation`
(`crates/td-core/src/auth.rs:71-74`, test only).

In addition to the 35 `functions::*` calls, two root entry points are used:
`tdlib_rs::create_client()` (`crates/td-core/src/lib.rs:164`) and
`tdlib_rs::receive()` (`crates/td-core/src/lib.rs:31`). One build-time entry
point: `tdlib_rs::build::build(None)` (`crates/td-core/build.rs:2`).
**37 runtime entry points, 35 of them schema functions (3.7% of 956).**

Used `tdlib_rs::functions::*` (35, alphabetical):

```
add_chat_to_list, add_message_reaction, add_proxy,
check_authentication_code, check_authentication_password, close_chat,
delete_messages, disable_proxy, download_file, edit_message_text,
forward_messages, get_authorization_state, get_chat, get_chat_folder,
get_chat_history, get_chats, get_message, get_stickers, get_user,
get_user_full_info, load_chats, log_out, open_chat, optimize_storage,
remove_message_reaction, search_chat_messages, search_messages,
send_chat_action, send_message, set_authentication_phone_number,
set_chat_notification_settings, set_log_verbosity_level,
set_tdlib_parameters, toggle_chat_is_pinned, view_messages
```

Consumer size for scale: `crates/tg-app/src/td_real.rs` is 2,270 lines,
`td_live.rs` 535, `td_markup.rs` 234, `crates/td-core/src/lib.rs` 406,
`auth.rs` 84, `session.rs` 369. The named-type counts above understate the
transitive closure: used enums such as `Update` and `MessageContent`
contain payload structs/variants that our code never names directly.
That closure was **not** counted — **Unverified**.

## 2. Panics on the runtime path

Hand-written runtime code: `vendor/tdlib-rs/src/lib.rs`,
`src/observer.rs`, `src/tdjson.rs`. Verified by grep: **8 `unwrap()` sites,
no `expect`, `panic!`, `todo!` or `unimplemented!` in these three files.**
(`src/build.rs` also contains many unwraps/panics, but it only runs at
build time via `crates/td-core/build.rs:2`; see §3.)

| Site | Code | Reachable by a malformed/unknown tdjson response? |
|---|---|---|
| `src/lib.rs:38` | `serde_json::from_str(&response_str).unwrap()` in `receive()` | Code-wise yes: any non-JSON string from `td_receive` panics. Whether tdjson 1.8.61 can emit one is **Unverified**. Impact here: the single forwarding thread (`crates/td-core/src/lib.rs:30-35`) dies with no supervisor, freezing the update stream. |
| `src/lib.rs:45` | `response["@client_id"].as_i64().unwrap()` | Yes, code-wise: a response without `@extra` (the update branch) whose `@client_id` is missing or non-integer. Same thread-death impact as above. |
| `src/lib.rs:63` | `serde_json::to_value(extra).unwrap()` | No. Serializes an internal `u32`; not response-derived. |
| `src/lib.rs:68` | `receiver.await.unwrap()` | Theoretical only: the oneshot sender must be dropped without sending (duplicate `@extra`: counter wrap after 2^32 requests, or an overwritten map entry). Not reachable from a malformed response as such. |
| `src/observer.rs:28` | `self.requests.write().unwrap()` | Only via a poisoned lock, i.e. an earlier panic while holding the write lock. Indirect. |
| `src/observer.rs:33` | `response["@extra"].as_u64().unwrap()` in `notify()` | Yes, code-wise: `notify` is called only when `@extra` exists (`src/lib.rs:40-43`), but a string/float/negative/null `@extra` still panics. |
| `src/observer.rs:34` | `self.requests.write().unwrap()` | Only via lock poisoning, as at line 28. |
| `src/tdjson.rs:24` | `CString::new(request).unwrap()` in `send()` | No via response. Panics only on an interior NUL in the request string; requests are built by `serde_json::to_string` (`src/lib.rs:66`), which escapes control characters. Practically unreachable. |

Generated code: every generated function contains
`serde_json::from_value(response).unwrap()` twice — once on the error
branch, once on success. The generator is **not vendored**: it is the
registry build-dependency `tdlib-rs-gen 1.4.0`
(`vendor/tdlib-rs/Cargo.toml:121-125`, `Cargo.lock:5242-5245`). In the
locally cached copy of that crate,
`tdlib-rs-gen-1.4.0/src/functions.rs:112` emits the error-branch unwrap
and `:121` the success-branch unwrap. The same pattern is visible in
existing build output (`target/debug/build/tdlib-rs-*/out/generated.rs`,
e.g. lines 23521/23523 of one copy; 1,384 unwrap sites in that file) —
line numbers there are build-specific and not a stable citation.

| Generated site | Reachable by malformed/unknown tdjson response? |
|---|---|
| Error branch (`functions.rs:112` in the generator) | Yes, if an `"error"` payload does not match `types::Error` (`code`/`message`). |
| Success branch (`functions.rs:121`) | Yes — proven live: tdjson 1.8.61 omitted `gift.background`, the generated `Gift` required it, and `get_chat` panicked (documented in `vendor/README.md:9-18`; patched by removing the field from the TL). Any missing-required-field, type change, or unknown nested enum variant in a success payload takes the same path. Unknown *extra* fields are ignored by serde. |

Contrast: unknown *updates* are handled gracefully in `receive()`
(`src/lib.rs:46-53`: warn-log and return `None`) — but only after the two
unwraps at lines 38/45 have already succeeded.

Partial mitigation in our tree: `td_core::call` (`crates/td-core/src/lib.rs:138-151`)
runs a call on a spawned task and converts a panic into `Err`, with a
comment naming exactly this generated-unwrap hazard. Many call sites use
it, but direct `.await` calls also exist and are not covered, e.g.
`send_message` (`crates/tg-app/src/td_real.rs:721,772`),
`edit_message_text` (`td_real.rs:791`), `delete_messages` (`td_real.rs:803`),
`configure`/`add_proxy`/`log_out` (`crates/td-core/src/lib.rs:201,239,284`).
What a panic in those tasks becomes at the tg-app worker level was not
traced in this review — **Unverified**.

## 3. Build: how tdjson is obtained

Two independent download implementations run in our build:

1. The vendored crate's own build script, `vendor/tdlib-rs/build.rs`
   (`main`, lines 264-321; download at 298-299 when the `download-tdlib`
   feature is on).
2. `crates/td-core/build.rs:2` calling `tdlib_rs::build::build(None)`,
   i.e. `vendor/tdlib-rs/src/build.rs:534-544` →
   `build_download_tdlib` (lines 437-452) → its own `download_tdlib`
   (lines 50-115) and `generic_build` (lines 134-287), into td-core's
   build-script `OUT_DIR`.

Both construct the same URL shape
`https://github.com/FedericoBruzzone/tdlib-rs/releases/download/v{version}/tdlib-{tdlib}-{os}-{arch}.zip`
(`build.rs:198-206`; `src/build.rs:51-59`), e.g.
`.../download/v1.4.0/tdlib-1.8.61-windows-x86_64.zip` for this workspace.
Version pinning: `TDLIB_VERSION = "1.8.61"` (`build.rs:21`,
`src/build.rs:9`; also the `pkg-config` metadata at
`vendor/tdlib-rs/Cargo.toml:47-48`, unused here). The release-tag segment
differs in source: `build.rs:202` uses `env!("CARGO_PKG_VERSION")`,
while `src/build.rs:11` hardcodes `TDLIB_CARGO_PKG_VERSION = "1.4.0"` —
if the vendored crate version is ever bumped without updating that
constant, the second download path 404s and panics. Verified divergence
risk in the vendored copy as-is.

Checksum/signature: **none.** Neither `build.rs` nor `src/build.rs`
contains any hash/digest verification (grep for
`checksum|sha256|digest|verify` returns nothing in either file). The
download is written to disk and unzipped entry by entry
(`build.rs:228-259`). Whether the `zip` crate validates per-entry CRCs
during `io::copy` was not checked — **Unverified**; there is no
whole-archive pin regardless.

Offline behaviour: there is no existence/cache check before downloading —
`download_tdlib()` unconditionally GETs the URL, and a transport error
panics with build-script output (`build.rs:215-226`;
`src/build.rs:68-79`). A clean offline build therefore fails. Whether an
incremental build with a fresh build-script output reuses the previously
downloaded tree without network depends on Cargo's freshness rules
(`build.rs:282-284` declares `rerun-if-changed` for `build.rs` and
`tl/api.tl` only) — **Unverified**, no build was run for this review.
An offline alternative exists in the vendored code (`local-tdlib` feature
+ `LOCAL_TDLIB_PATH`, `build.rs:57-70,303-304`) but our workspace does
not enable it. Note `crates/td-core/AGENTS.md` says "do not vendor the
DLL"; caching the zip in-tree would conflict with that instruction.

Windows DLL placement is a side effect of path (2) only:
`src/build.rs:226-252` copies `tdjson.dll`, `libcrypto-3-x64.dll`,
`libssl-3-x64.dll`, `zlib1.dll` from the download into `~/.cargo/bin`
(deleting previous copies first, via the unwraps at line 229). The
crate build script's `generic_build` (`build.rs:159-163`) only adds
link-search paths and does no copying.

Effect of the workspace `[patch.crates-io]` (`Cargo.toml:29-30`,
`tdlib-rs = { path = "vendor/tdlib-rs" }`): it substitutes the local copy
for the registry `tdlib-rs 1.4.0` package that `crates/td-core/Cargo.toml:10,19`
and `crates/tg-app/Cargo.toml:23` request. It does not change features
(`download-tdlib` comes from td-core's dependency and build-dependency),
the download URL, or the version pin. It does **not** patch
`tdlib-rs-gen`/`tdlib-rs-parser`: those stay registry builds
(`Cargo.lock:5242-5254`, with checksums), so the generated-code pattern in
§2 is controlled by upstream's generator, not by anything in `vendor/`.
Per `vendor/README.md:20-22`, the only vendored change is the
`gift.background` removal in `tl/api.tl` (plus the rerun-if-changed line
at `build.rs:283-284`).

## 4. Runtime TDLib version check

**Absent.** Evidence:

- No occurrence of `1.8.61`, `updateOption`/`UpdateOption`,
  `optionValueString`, `getOption` or `setOption` in
  `crates/td-core/src/` (grep; the only `1.8.61` mention in the crate is
  a test comment at `crates/td-core/src/lib.rs:303`), and none in
  `vendor/tdlib-rs/src/lib.rs`, `observer.rs` or `tdjson.rs`. The string
  `1.8.61` in vendored sources appears only as the build-time download
  pin (`build.rs:21`, `src/build.rs:9`) and in README prose in
  `src/build.rs`.
- The `updateOption` constructor exists in the schema
  (`tl/api.tl:9971`, `optionValueString` at `:8059`), so the
  `version = 1.8.61` update *can* be parsed by the generated `Update`
  enum — but nothing matches on it: `crates/tg-app/src/td_live.rs:146-307`
  handles 15 named `Update` variants and discards the rest with `_ => {}`
  (`td_live.rs:306`), and no other consumer checks options.
- Nothing compares a runtime-reported version against the build-time pin,
  so a mismatched tdjson (e.g. a local DLL found by the linker instead of
  the downloaded one) fails only indirectly, as schema-drift panics of
  the §2 kind. Whether tdjson actually emits `updateOption version` in
  the form stated in the task was not observed live in this review
  (no logs read) — **Unverified** as a runtime fact, verified as code
  absence above.

## 5. Compile cost

Not measured in this review (no cargo build was run, per task rules).
Owner-provided figure: the last full release build of the whole workspace
took **26m08s**. That number is not attributable to tdlib-rs from the
information available; per-crate attribution is **Unverified**. It is
plausible but unproven that generating and compiling 956 functions and
695 abstract types (see §1) is a large share — the generated file in
existing build output contains 1,384 `from_value(...).unwrap()` sites
(§2), which bounds the generated function count but says nothing about
compile time.

Exact command for the owner to run when no other build is running:

```
cargo build --release --timings
```

## 6. Options

Effort estimates are judgement, not measured — **Unverified**. "Days" are
focused single-developer days including tests.

| | A: keep vendored minimal | B: harden the vendored copy | C: full fork, build tdjson, newer schema | D: own thin FFI/serde binding for used functions only |
|---|---|---|---|---|
| What | Status quo: one-line TL patch (`vendor/README.md`), download at build time, `td_core::call` spawn wrapper as the only panic mitigation. | Fix the 8 hand-written unwraps (§2) to return/log instead of panic; vendor `tdlib-rs-gen`+`tdlib-rs-parser` and make generated code return `Err` on `from_value` failure instead of unwrapping; add a runtime version check (§4); pin a SHA-256 of `tl/api.tl` and of the tdjson zip in the build; fix the hardcoded-version divergence (§3). | Fork tdlib-rs fully, build tdjson from upstream source in CI/release pipeline, move to a current TDLib schema, maintain the fork. | Delete the dependency: hand-written `td_create_client_id`/`td_send`/`td_receive` FFI (the 3 functions already in `src/tdjson.rs:13-17`), own observer/`@extra` matching, and hand-written serde types+functions for the 35 used functions and the types the mapper touches. |
| Effort | 0 days (already spent). | 3–5 days. The generator crates are small (gen: 6 files, ~990 lines in the cached copy; parser similar scale), so vendoring them is mechanical; the risk is rebase drift, mitigated by the existing rebase procedure in `vendor/README.md:24-33`. | 10–20+ days initial, plus ongoing upstream tracking. Building tdjson (C++) reproducibly on Windows and keeping a fork current is the expensive part, not the Rust side. | 8–15 days. The 35-function surface is small, but the transitive type closure (§1, uncounted) is not: `Update`/`MessageContent` need serde variants for everything tdjson can send, with an explicit unknown-variant fallback, and `td_real.rs` (2,270 lines) is written against the generated field layout. Mirror-the-generated-shapes reduces churn but not the type-writing. |
| Risks | Proven crash class remains (Gift precedent); direct-await call sites unmitigated; no zip integrity; clean offline build fails; version drift silent until panic. | Fork grows from 1 patched file to 3 crates; every upstream tdlib-rs release needs a 3-way rebase; zip SHA-256 must be supplied from a known-good download (nobody has recorded one — see OWNER DECISION). | Largest ongoing maintenance; supply-chain/build burden moves in-house; newer schema still needs the same generated-unwrap fix unless the fork changes the generator (unverified whether upstream fixed it). | Highest initial correctness risk: enum tagging, int64-as-string fields, and unknown-variant behaviour must match tdjson wire format exactly; a single wrong definition re-creates §2-style failures, now hand-made. Removes the generator risk entirely. |
| What it unlocks | Nothing new; known state. | No panics reachable from tdjson responses; loud failure on version/schema drift instead of a frozen update thread; integrity-checked download; reproducible-ish builds. | Newer TDLib features and fixes upstream; independence from tdlib-rs release cadence. | Smallest compile unit (only used definitions); full control of parse-failure policy (skip unknown updates, surface typed errors); removes both the generator and the 956-function codegen from every build. Compile-time gain itself is **Unverified** until §5 is measured. |
| Dependency rule fit | Fits current ADR 0009 allowance. | Fits; vendored patches already accepted practice in this repo. | Fits the letter (tdlib-rs is allowed) but a self-built tdjson is a new supply-chain surface. | Conflicts with AGENTS.md "TDLib calls are typed `tdlib_rs` functions only — never raw JSON strings"; would need an ADR superseding that rule. A typed hand-written binding is arguably within the rule's intent — owner to rule. |

### Recommendation: B now; keep D as the fallback if §5 measurement justifies it

The inventory (§1) cuts both ways. Only 35 of 956 functions are used
(3.7%), which makes D conceivable — but the mapper-facing surface is 48
types + 33 enums *named in our code*, plus an uncounted transitive
closure inside `Update`, `Message`, `MessageContent` and friends, all of
which `td_real.rs` pattern-matches on today. D therefore re-implements
the risky part (the type graph) to remove the cheap part (35 function
stubs). B targets the actually-demonstrated failure — the
`from_value(...).unwrap()` generated into every function, plus the 5
response-reachable unwraps in hand-written code — with a small, bounded
diff: two generator lines change meaning, eight unwrap sites become
error returns, one version gate is added. B also fixes the two concrete
build defects found in §3 (no integrity check; hardcoded version in
`src/build.rs:11`) that A leaves in place. C buys a newer schema nobody
has asked a use-case for, at the highest standing cost. A leaves a
proven crash vector in the update thread.

Revisit D only if the §5 timings show tdlib-rs codegen dominating build
time; the decision then rests on a measurement, not on the 3.7% function
ratio alone.

## OWNER DECISION lines

- OWNER DECISION: A / B / C / D for the vendored tdlib-rs (§6). Recommendation: **B**.
- OWNER DECISION: supply the expected SHA-256 of the pinned tdjson 1.8.61 release zip (per OS/arch), computed from a known-good download, to pin in the build (§3, option B). No hash is recorded anywhere in the tree today.
- OWNER DECISION: on runtime version mismatch (runtime `version` ≠ build-time pin 1.8.61, §4): hard-fail at startup, or warn-and-continue? (Needed before B can implement the check.)
- OWNER DECISION: approve vendoring `tdlib-rs-gen` and `tdlib-rs-parser` as additional `[patch.crates-io]` entries (option B), accepting a 3-crate rebase burden instead of today's 1-file patch.
- OWNER DECISION: if the zip pin/cache (option B) requires storing the archive in-tree, resolve the conflict with `crates/td-core/AGENTS.md` ("do not vendor the DLL") — pin-and-verify-then-use-cache-dir vs in-tree artifact.
- OWNER DECISION: run `cargo build --release --timings` (§5) and share the timings report before committing to C or D on compile-cost grounds.
- OWNER DECISION: rule whether a hand-written typed binding (option D) satisfies or supersedes the AGENTS.md rule "TDLib calls are typed `tdlib_rs` functions only".

## Addendum 2026-12-13 (supersedes stale claims above)

Owner-requested re-check of the vendored pin and upstream state.

- **Upstream is not ahead of us.** crates.io `tdlib-rs` latest stable
  (checked 2026-12-13) is **1.4.0**, checksum
  `22b81aaf…da7` — identical to the vendored copy in
  `vendor/README.md`. No crate update exists to apply. Newer tdjson
  builds are not published by tdlib-rs; the only upgrade path is
  self-building tdjson (option C above) — an owner decision.
- **§3 checksum claim is fixed.** The vendored build now SHA-256-pins
  the windows-x86_64 tdjson 1.8.61 zip in
  `vendor/tdlib-rs/tdjson.sha256` and verifies it before every use
  (cache under `%LOCALAPPDATA%\tg-rs\td-cache`); see
  `vendor/README.md` patch 5. Other platforms remain unpinned and
  fail loudly until their hashes are supplied.
- **§4 runtime gate now exists.** `td-core` reads the `version`
  option via `get_option` and compares it against
  `PINNED_TDLIB_VERSION = "1.8.61"`; mismatch hard-fails unless
  `TG_RS_ALLOW_TD_VERSION_MISMATCH=1` (see
  [tdlib-cookbook.md](../tdlib-cookbook.md)).
- **Generated unwraps are neutralised in our vendor copy.** The
  vendored `build.rs` post-process replaces every generated
  `serde_json::from_value(...).unwrap()` with a typed decode error
  and fails the build if the pattern count drops to zero
  (`vendor/README.md` patch 3) — option B's generator half, done
  without vendoring `tdlib-rs-gen`.
- **Usage grew since §1:** 38 distinct `tdlib_rs::functions::*` calls
  in `crates/` (grep 2026-12-13), up from 35 — additions include
  `get_message_available_reactions`, `request_qr_code_authentication`
  and `get_option`. Folder-list pulls reuse `load_chats`/`get_chats`
  with `ChatList::Folder` arguments (no new function names).
  **Recount 2026-12-13 (docs-polish-3, same grep): 47 distinct** —
  the port slices added proxy management (`get_proxies`/`add_proxy`/
  `edit_proxy`/`remove_proxy`/`disable_proxy`), pinned messages
  (`get_chat_pinned_message`/`pin_chat_message`/`unpin_chat_message`),
  folder CRUD (`create_chat_folder`/`edit_chat_folder`/
  `delete_chat_folder`/`reorder_chat_folders`), block
  (`set_message_sender_block_list`) and history/chat deletion
  (`delete_chat_history`/`delete_chat`). §1's 35 remains the dated
  baseline; this addendum is the current count.
- **Still open from §6:** the B/C/D decision itself (the tree has
  since implemented most of B's build/runtime items ad hoc),
  `cargo build --release --timings` for compile-cost attribution,
  and hashes for non-Windows tdjson artifacts.

## Unverified claims

- Per-crate compile-time attribution of the 26m08s release build, and whether tdlib-rs codegen dominates it (§5).
- The expected SHA-256 of the tdjson 1.8.61 zip assets; no hash exists in-tree to check against (§3).
- Whether tdjson/zip-crate layers guarantee well-formed JSON, present `@client_id`/`@extra`, or validate zip CRCs during extraction (§2, §3) — code-level reachability only was assessed.
- Whether tdjson emits `updateOption` with `version = 1.8.61` at runtime in the form assumed by the task (§4); only the absence of any consumer was verified.
- Whether an incremental offline build avoids re-downloading (§3).
- What a panic in a direct-await TDLib call becomes at the tg-app worker level (§2).
- The transitive type closure of the 81 named used types/enums (§1), and therefore D's true size.
- Effort estimates in §6 (judgement, not measured).
- Whether upstream tdlib-rs has since fixed the generated unwrap or the `Gift.background` optionality (no network in this review).
