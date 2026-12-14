# ROADMAP — tdlib-rs hardening pass (base: vitlav v1.5.0 content)

> Owner decision (2026-12-14 +04:00): former gate markers are kept in HTML comments only; public development proceeds. Live checks are not claimed as passed - PASS entries stay in the evidence journal.


Base: vendored tdlib-rs 1.4.0 tree, pinned tdjson 1.8.61, SHA-256 pin
and runtime gate preserved. Vitlav patches are ported **by content**
(the vendor tree is a copy-tree, not a git rebase), with provenance in
[DESIGN.md](DESIGN.md) and `vendor/README.md`.

| Phase | Content | Exit criteria |
|---|---|---|
| L0 | Docs + inventory + base port (bundled schemas, schema-of-installed selection, download-URL override, build-script feature, static external-libs wiring, gift doc-fix) | Gates green; compile-pin test; gift regression green |
| L1 | Drift-tolerant deserialization: `Update` catch-all with raw JSON round-trip, missing builtin fields default, type mismatch → `Err`, never panic on input | Unit tests for unknown/missing/extra/mistyped payloads |
| L2 | Fallible codegen in the vendored generator (no generated `unwrap()`), recursion detection follows bare types | No `from_value(...).unwrap()` in generated output; build guard fails if the shape returns |
| L3 | Deterministic regen from pinned `api_1.8.61.tl`; generated-output hash pin; declarative patch list; version metadata | Regenerate == committed pin; downstream green |
| L4 | Additive `td_execute` + small wrapper fixes the client needs | New API additive only; tests |
| L5 | Handoff: gates, report, proposals (1.8.71 upgrade slice, static single-exe for PACK-1, upstream tracking) | Report in PROGRESS; <!-- OWNER DECISIONs --> listed |

Out of scope: tdjson upgrade, public fork, perf rewrite, client features.
