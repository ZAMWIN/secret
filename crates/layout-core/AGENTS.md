# layout-core

## Responsibility
Pure text wrapping, bubble geometry, and date labels; no dependencies.

## Real modules
- `src/lib.rs`
- `src/wrap.rs`
- `src/bubble.rs`
- `src/date.rs`

## Where new code goes
- Pure text-flow and truncation rules: `src/wrap.rs`.
- Bubble sizing: `src/bubble.rs`.
- Date formatting: `src/date.rs`.
- Re-export crate-facing functions from `src/lib.rs`.

## Invariants
- Keep this crate dependency-free and pure ([../../docs/ARCHITECTURE.md](../../docs/ARCHITECTURE.md), Workspace).
- Layout behavior is covered by regression tests ([../../docs/MVP.md](../../docs/MVP.md), Release gates).

## Leave alone
- Do not add UI, Telegram, filesystem, or network concerns here.
- Preserve existing wrapping and sizing behavior unless a reproduced defect requires a change.

## How to test this crate
`cargo test -p layout-core`
