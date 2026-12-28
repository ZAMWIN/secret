# ADR 0002: Migrate the Slint UI and app through tested slices

> Historical record from the `slint-version` branch. Phase A keeps the
> incremental-strangler decision but supersedes the Slint target with Iced;
> see [ADR 0007](../../adr/0007-workspace-crates.md).

- Status: accepted, 2026-11-28.

The current worker and Slint window are tightly coupled to their models. A
big-bang swap would remove real account workflows before the replacement is
ready. Keep legacy as the default while `v2` grows in parallel, linking each
slice to the same protocol/session implementation. Once offline parity is
established, switch the default and remove the legacy entry and feature flag.

Use `src/app/` for the event loop, store, commands and per-workflow reducers;
`src/tg/` for protocol conversion and asynchronous operations; `src/ui/` for
window wiring and model projections; `ui/` for Slint components and tokens.
The event loop owns mutation and consumes channel results from background jobs.
This duplicates some UI wiring during the transition, but keeps a usable
default and enables tests without real credentials or sessions.
