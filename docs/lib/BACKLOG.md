# BACKLOG — library pass

First session (2026-12-13 +04:00): agent-proposed order. After this
session the order is owner-ordered; do not reshuffle silently.

1. L0 docs + inventory + base port from vitlav commits
   `9d5bf2b`+`2557d87`, `30969b5`+`0272eff`+`f3bc555`, `c827e28`,
   `ebbae74`, `878169c` (generator vendoring lands with L2),
   `70f7810`+`36681b6`+`96234cc`+`c9a7433`; gift doc-fix per `1ce743a`
   applied to `api_1.8.61` (see DESIGN for the vendored scope of each).
2. L1 drift-tolerant deserialization (Update catch-all + defaults).
3. L2 fallible vendored generator + bare-type recursion (878169c).
4. L3 deterministic regen + generated hash pin + version metadata.
5. L4 additive `td_execute`.
6. L5 handoff report + proposals.
7. Deferred by boundary: zip 9 (`6b06864`) — needs a root `Cargo.lock`
   update, which is read-only in this pass. Exact patch recorded in
   DESIGN; proposed to the client as its own slice.
8. OWNER DECISION (later slice): tdjson 1.8.71 upgrade with sha256
   `72b8ff565a39fc6d831d62f82528189ba6cf3b27caf71353ef6c5a14e154d714`
   (windows-x86_64) and `updateMessageViews` check in `api_1.8.71.tl`.
