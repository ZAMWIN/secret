# ADR 0007 — Workspace layout and strangler sequence

- Status: accepted, 2026-11-29.

## Context
The phase A rewrite must keep every commit green while moving from Slint to
Iced. Existing `src/tg/`, `src/utils/` and `src/proxy_bridge/` are proven and
must keep their behaviour and session format.

## Options
1. Replace everything in one commit.
2. Add a Cargo workspace with `crates/layout-core` (pure algorithms),
   `crates/tg-core` (grammers adapter + bridge + pure helpers),
   `crates/tg-app` (single-writer core) and `crates/tg-ui` (Iced shell), while
   the root Slint binary remains as the legacy target until S12.
3. Keep a single crate with feature flags only.

## Decision and trade-off
Option 2. New crates compile and test alongside the legacy root package; gates
run over the whole workspace. At S12 the Slint sources, `slint`/`slint-build`
dependencies and build script are removed in one commit. Trade-off: two UI
stacks coexist temporarily and dependency resolution is larger, but every
intermediate commit is verifiable.
