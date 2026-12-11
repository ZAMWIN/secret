# Vendored tdlib-rs

`tdlib-rs/` is a copy of the crates.io `tdlib-rs 1.4.0` package
(registry checksum `22b81aaf77a285bb07e6e5f53d5309964af5a79d2e70fc3d03300a6ae1db4da7`),
loaded via `[patch.crates-io]` in the workspace `Cargo.toml`.

## Local patches

1. `tl/api.tl`: the `gift.background` field is removed from the `Gift`
   constructor.
   tdjson 1.8.61 omits the field for gifts without a background, but the
   generated `Gift` struct required it, so any gift message panicked in
   `serde_json::from_value(...).unwrap()` inside generated getters
   (observed live 2026-12-10 in `get_chat`). The generator does not
   honor a `?` suffix on struct-typed fields (it emits the type name
   verbatim), so removing the field is the minimal patch: serde ignores
   the unknown key when a newer tdjson does send it, and this client
   never reads gift backgrounds.

2. `build.rs`: `cargo:rerun-if-changed=tl/api.tl` so schema edits
   regenerate types instead of reusing stale output.

3. `build.rs` post-processes the generated code: every
   `serde_json::from_value(response).unwrap()` becomes a typed decode
   error (`decode failure in <fn>: ...`), so future schema drift is a
   failed request, not a panic. Zero replacements fails the build
   loudly (generator shape changed).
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
   first download. A mismatch is fatal, never silent.
6. `src/build.rs`: the release-version constant now comes from
   `CARGO_PKG_VERSION` instead of a second hardcoded copy.
7. Runtime version gate lives in td-core (not here): the sign-in
   session compares TDLib's `version` option against the pinned
   schema version and refuses to start on mismatch unless
   `TG_RS_ALLOW_TD_VERSION_MISMATCH=1`.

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
