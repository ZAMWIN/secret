# L001 — Private fork base: vitlav content on the vendored 1.4.0 tree

Date: 2026-12-13 +04:00. Status: Auto.

## Context

The client vendors tdlib-rs 1.4.0 (crates.io latest) with local patches
and pins tdjson 1.8.61. vitlav/tdlib-rs v1.5.0 (tdjson 1.8.71) carries
useful build/generator patches but also moves the pin. Upstream
FedericoBruzzone revived 2026-11-30 with CI fixes only; no newer
crate release exists.

## Decision

Port vitlav patches **by content** onto the vendored copy-tree (no
git rebase; the vendor tree has no usable upstream history), keeping
tdjson 1.8.61, the SHA-256 pin and the public API. Each ported item
carries provenance (commit hash) in `vendor/README.md` and
[DESIGN.md](../DESIGN.md). The generator crates are vendored as path
build-dependencies inside `vendor/tdlib-rs/` from L2 (no root
`[patch]` change, which is read-only here).

## Consequences

- No public fork, no publishing, no client dependency change.
- The vendor tree diverges further from crates.io 1.4.0; the rebase
  procedure in `vendor/README.md` must diff against all local patches.
- Items that would force read-only-file changes (zip 9 → root
  `Cargo.lock`) are deferred as proposals, not silently skipped.
