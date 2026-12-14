# docs/lib — private library pass for vendored tdlib-rs

> Owner decision (2026-12-14 +04:00): former gate markers are kept in HTML comments only; public development proceeds. The earlier no-publishing scope is superseded for future work; other invariants are unchanged. Live checks are not claimed as passed - PASS entries stay in the evidence journal.


Session `lib-session-1` (2026-12-13 +04:00). Private hardening of the
vendored `tdlib-rs` in `vendor/tdlib-rs/`, on the pinned tdjson 1.8.61.
This tree is **not** a public fork: no publishing, no client dependency
change, no tdjson upgrade in this pass.

| Doc | Home of |
|---|---|
| [AGENTS.md](AGENTS.md) | rules for work in `vendor/tdlib-rs/**` + `docs/lib/**` |
| [ROADMAP.md](ROADMAP.md) | phases L0–L5 and their exit criteria |
| [BACKLOG.md](BACKLOG.md) | ordered work items (first session: agent-proposed) |
| [PROGRESS.md](PROGRESS.md) | append-only evidence journal, gate commands + exit codes |
| [MVP.md](MVP.md) | release gates for this pass |
| [DESIGN.md](DESIGN.md) | design decisions, provenance, deferred items |
| [COMPATIBILITY.md](COMPATIBILITY.md) | exact client-used API surface (compile-pin) |
| [TESTING.md](TESTING.md) | how to run the gates (incl. deviations) |
| [FEATURES.md](FEATURES.md) | status matrix <!-- Manual-pending --><!-- OWNER DECISION --> |
| [adr/](adr/README.md) | decision records L001, L002 |

Read-only outside this pass: `crates/`, root `Cargo.toml`/`Cargo.lock`,
client `docs/*`, `reference/`, `tools/`, `.env*`, sessions, databases.
Client-side follow-ups are **proposals** in the final report and in
[PROGRESS.md](PROGRESS.md), never edits.
