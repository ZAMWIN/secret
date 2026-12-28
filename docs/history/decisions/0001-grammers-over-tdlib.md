# 0001 — grammers over TDLib

Date: 2026-11-26. Status: accepted.

Use `grammers-client` as the MTProto implementation instead of TDLib.

- Pure Rust: no C++ build chain, smaller and simpler CI.
- The project targets a narrow MVP, so a high-level Rust client is enough.
- Trade-off: update `pts`/`qts`/`seq` gap recovery is our responsibility.
- `grammers-session` has no published 0.6; pin 0.5.2, the nearest release.
