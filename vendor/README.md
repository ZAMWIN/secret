# Vendored tdlib-rs

`tdlib-rs/` is a copy of the crates.io `tdlib-rs 1.4.0` package
(registry checksum `22b81aaf77a285bb07e6e5f53d5309964af5a79d2e70fc3d03300a6ae1db4da7`),
loaded via `[patch.crates-io]` in the workspace `Cargo.toml`.

## Local patches

Base content ported by content from vitlav/tdlib-rs (private pass,
session lib-session-1; full provenance table in `docs/lib/DESIGN.md`).
Licence: MIT OR Apache-2.0 (same dual licence as upstream tdlib-rs;
vitlav contributions carry the same terms).

1. `tl/api.tl` (+ identical `tl/api_1.8.61.tl`): the `gift.background`
   field is **restored** and its doc changed to
   `Background of the gift; may be null if the gift has no background`
   (vitlav `1ce743a` pattern applied to the 1.8.61 schema).
   tdjson 1.8.61 omits the field for gifts without a background; the
   generator's "may be null" rule emits `Option<...>`, so both shapes
   parse. This supersedes the previous field-removal patch.

2. `build.rs`: `cargo:rerun-if-changed=tl/api.tl` so schema edits
   regenerate types instead of reusing stale output.

3. Fallible generated code (since lib-session-1 L2): the vendored
   generator (`tdlib-rs-gen/src/functions.rs`) emits typed decode
   errors (`decode failure in <fn> at line.. column..`, position
   only) instead of `from_value(...).unwrap()`, so future schema
   drift is a failed request, not a panic. `build.rs` no longer
   post-processes; a guard fails the build if unwrap sites return
   or decode-error sites disappear. (Previously a line-based
   post-process in `build.rs` did the same transform.)
4. Runtime hardening (`src/lib.rs`, `src/observer.rs`): malformed
   tdjson lines and responses without a numeric `@client_id`/`@extra`
   are logged by class and skipped; a poisoned observer lock recovers
   via `into_inner` instead of panicking the forwarding thread.
5. `build.rs` download: the tdjson 1.8.61 zip is SHA-256-pinned in
   `tdjson.sha256` (per-file entries; only windows-x86_64 is pinned
   today — other platforms fail with instructions until their hashes
   are added from two independent downloads), cached under
   `%LOCALAPPDATA%\tg-rs\td-cache` (override `TG_RS_TD_CACHE`), and
   verified before every use, so offline rebuilds work after the
   first download. A mismatch is fatal, never silent. Since
   lib-session-1 the second download path (`src/build.rs`, used by
   `crates/td-core/build.rs`) shares the same pin and cache.
6. `src/build.rs`: the release-version constant now comes from
   `CARGO_PKG_VERSION` instead of a second hardcoded copy.
   (lib-session-1 replaces both URL tag segments with the constant
   `1.4.0` so crate build metadata cannot leak into the URL; see
   `docs/lib/adr/L002-pinned-tdjson.md`.)
7. Schema-of-installed selection (`build.rs::tl_file`, vitlav
   `0272eff`+`30969b5`+`f3bc555`): `TDLIB_RS_TL_FILE` wins, then the
   linked TDLib's `tl_schema`/bundled `tl/api_<version>.tl`, else the
   pinned `tl/api.tl`. Bundled extra schema: `tl/api_1.8.71.tl`
   (upgrade candidate only, unused by the pin).
8. `TDLIB_RS_DOWNLOAD_URL` base-URL override (vitlav `c827e28`) in
   both download paths; the SHA-256 pin still applies to the result.
9. `build-script` feature (vitlav `ebbae74`): build-dependencies see
   only the `build` module, no API generation, no tdjson linking.
10. Static linking wiring (vitlav `70f7810`+`36681b6`+`96234cc`+
    `c9a7433`): `src/external_libs.rs` (OpenSSL/zlib modes, C++
    stdlib detection, `libzs.lib`) + `Mswsock` on Windows.
    zip 9 (`6b06864`, owner-approved 2026-12-14): `zip = "9"` in both
    manifest dependency sections; both extractors handle zip 9's
    `ZipFile::name() -> Result` with a named error. Closes the zip
    8.6 advisory reachable through our active `download-tdlib`;
    root `Cargo.lock` is committed separately.
11. Deterministic regen pin (lib-session-1 L3): `tl/generated.sha256`
    pins the SHA-256 of the generated API for `tl/api_1.8.61.tl`
    (bots-only-api off); `build.rs` fails the build on drift, and a
    build-script test regenerates twice asserting determinism + pin.
    Update the pin only with an intentional, reviewed
    generator/schema change. Crate version is `1.4.0+td1.8.61.tg.1`
    (base satisfies the client's `1.4` requirement; the download URL
    tag stays the constant `1.4.0`).
7. Runtime version gate lives in td-core (not here): the sign-in
   session compares TDLib's `version` option against the pinned
   schema version and refuses to start on mismatch unless
   `TG_RS_ALLOW_TD_VERSION_MISMATCH=1`.

12. lib-session-2 (2026-12-15): tdjson C surface completed and the
    `td_execute` ABI corrected. `td_execute` takes only the request in
    1.8.61 (the `client_id` parameter was dropped from the C API), so
    `tdlib_rs::execute(Value)` is the public form; verified against
    the pinned DLL with a one-argument `getTextEntities` call.
    `src/logging.rs` binds `td_set_log_message_callback` (the only
    current logging entry point — `td_log.h` setters are deprecated
    and `td_get_log_verbosity_level` is not exported by 1.8.61) and
    forwards TDLib lines to `log` under the `tdlib` target, with a
    panic-guarded callback. `receive_timeout`/`try_receive`/
    `receive_batch` are additive (`receive()` keeps its 2.0 s wait);
    `src/error.rs` adds the pure `TdError`/`error_of`/`is_ok`
    classifier; `TDLIB_VERSION` comes from the build script.

13. lib-session-2 (2026-12-15), second slice: the emitters for
    `types`/`enums`/`functions` gained regression tests (Update-only
    raw catch-all, defaulted builtin/optional fields, gated bots-only
    members, typed decode errors), and
    `tdlib-rs-parser/examples/schema_diff.rs` compares two schemas
    and flags removals that hit a focus list such as the client's
    compile pin. `build.rs` also re-runs when a pin file changes.

One upstream behaviour is deliberately unchanged: on Windows the
build copies `tdjson.dll`, `libcrypto-3-x64.dll`, `libssl-3-x64.dll`
and `zlib1.dll` into `~/.cargo/bin` (and deletes previous copies
there). Release packaging must ship the DLLs beside the executable;
moving them is future work because `cargo test` finds them via that
shared directory today.

## Rebase procedure

When a newer tdlib-rs is released:

1. Diff the new package against `tdlib-rs/`.
2. Re-apply the tl change above if still needed (check whether the new
   generated `Gift.background` is optional or the getter no longer
   panics on the owner-log fixture in td-core tests).
3. Update the checksum note here and remove the `[patch]` section once
   upstream no longer needs the patch.

# Vendored iced_tiny_skia

`iced_tiny_skia/` is a copy of the crates.io `iced_tiny_skia 0.14.1`
package (registry checksum
`c267596d742714b1853cc10c3983a367762816fc4836bd3b79f76ce76787d6f8`),
loaded via `[patch.crates-io]` in the workspace `Cargo.toml`. Licence:
MIT. Latest published version as of 2026-09-06; upstream reports of the
same family: #2339, #2712, #3359, #3351.

## Local patch

The stock renderer leaves black rectangles over popups and feed bubbles
once the pointer moves across message-menu rows (reproduced with the
scripted GUI probe, recorded in `docs/PROGRESS.md` 2026-12-17). The
shadow pixmap of every quad (bubbles, cards) was drawn without a clip
mask, so each partial-damage redraw blended the shadow additively over
the previous frame until it saturated to black. Local changes are
marked `Local patch` in the source; incremental damage is kept:

1. `src/engine.rs` `draw_quad()`: clip the shadow pixmap with the layer
   clip mask when the shadow bounds are not within `clip_bounds`; unit
   test `shadow_respects_clip_bounds` pins the clip.
2. `src/layer.rs` `Layer::damage()`: expand changed-quad damage to
   include the shadow halo (`offset`/`blur_radius`) so clipped shadows
   are redrawn in full instead of leaving stale edges; unit test
   `quad_damage_includes_shadow_bounds` pins the halo.
3. `src/window/compositor.rs` `present()`: after Iced groups damage, combine
   six or more rectangles if their bounding box covers at most 2.5 times
   their summed area. This bounds extra painting and avoids repeated layer
   traversal and mask construction during [feed scrolling](../docs/MEMORY.md#windows-feed-comparison).
   Sparse updates keep their own clips. Run `cargo test -p iced_tiny_skia --lib`
   separately to cover all three patches.

An earlier full-frame-redraw variant in `present()` also fixed the
corruption but roughly doubled CPU per hover step (9.45 → 15.0 ms/step,
60% → 96% of one core on the measurement script); it was dropped.

Rebase procedure: take the next published `iced_tiny_skia`, diff it
against `vendor/iced_tiny_skia/`, and drop each patch once upstream
fixes the damage/shadow clipping (then remove the `[patch]` line).
