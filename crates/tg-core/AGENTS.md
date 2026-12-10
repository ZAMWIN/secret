# tg-core

## Responsibility
Grammers protocol adapter, session, update stream, downloads, text helpers, and proxy bridge.

## Real modules
- `src/lib.rs`
- `src/perf.rs`
- `src/proxy_bridge/mod.rs`
- `src/proxy_bridge/config.rs`
- `src/proxy_bridge/dc.rs`
- `src/proxy_bridge/obfuscated.rs`
- `src/proxy_bridge/socks5.rs`
- `src/proxy_bridge/bridge_test.rs`
- `src/proxy_bridge/obfuscated_tests.rs`
- `src/tg/mod.rs`
- `src/tg/actions.rs`
- `src/tg/actions/upload.rs`
- `src/tg/auth.rs`
- `src/tg/auth_session.rs`
- `src/tg/client.rs`
- `src/tg/downloader.rs`
- `src/tg/downloader/cache.rs`
- `src/tg/downloader/tests.rs`
- `src/tg/pixels.rs`
- `src/tg/profile.rs`
- `src/tg/search.rs`
- `src/tg/text_send.rs`
- `src/tg/transport/mod.rs`
- `src/tg/transport/mock.rs`
- `src/tg/transport/real.rs`
- `src/tg/updates.rs`
- `src/utils/mod.rs`
- `src/utils/date_format.rs`
- `src/utils/date_format/tests.rs`
- `src/utils/text_parser.rs`
- `src/utils/text_parser/markdown.rs`
- `src/utils/text_parser/tests.rs`

## Where new code goes
- Telegram RPC and model conversion: `src/tg/`.
- Proxy protocol work: `src/proxy_bridge/`.
- Pure parsing and formatting: `src/utils/`.
- Performance timing seam: `src/perf.rs`.

## Invariants
- Protocol/session/update responsibilities stay in this crate; UI types do not ([../../docs/ARCHITECTURE.md](../../docs/ARCHITECTURE.md), Workspace and Desktop data flow).
- Keep `SqliteSession`, SRP, `stream_updates`, pts/qts/seq persistence, and `FLOOD_WAIT` behavior ([../../AGENTS.md](../../AGENTS.md), Architecture and Verification and security).
- Preserve bounded history/media behavior and never use live Telegram in automated tests ([../../docs/MVP.md](../../docs/MVP.md), Release gates and resource budgets).

## Leave alone
- Do not change `proxy_bridge` behavior, session format, SRP, pts/qts/seq, or `FLOOD_WAIT` without owner approval.
- Keep secrets, credentials, chat content, names, and user paths out of logs ([../../AGENTS.md](../../AGENTS.md), Verification and security).
- Keep `reference/` read-only ([../../AGENTS.md](../../AGENTS.md), Verification and security).

## How to test this crate
`cargo test -p tg-core`
