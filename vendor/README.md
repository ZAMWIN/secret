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

Nothing else is modified. The build still downloads the pinned tdjson
1.8.61 archive from the tdlib-rs GitHub release, exactly as the
crates.io package does.

## Rebase procedure

When a newer tdlib-rs is released:

1. Diff the new package against `tdlib-rs/`.
2. Re-apply the tl change above if still needed (check whether the new
   generated `Gift.background` is optional or the getter no longer
   panics on the owner-log fixture in td-core tests).
3. Update the checksum note here and remove the `[patch]` section once
   upstream no longer needs the patch.
