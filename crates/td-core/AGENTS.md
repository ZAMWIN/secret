# td-core

## Responsibility
TDLib transport: one `tdjson` client, its blocking update loop, the async
update fan-out and the sign-in driver. Protocol mapping (chats, messages,
reactions, files) is the `tg-app` adapter's job, behind the `TgClient` seam.

## Real modules
- `src/lib.rs`
- `src/auth.rs` (authorization state mapping)
- `src/session.rs` (sign-in driver over one client)
- `build.rs` (runs `tdlib_rs::build::build` and reports the verified Linux bundle directory to the root build script for the executable's RUNPATH)

## Where new code goes
- Sign-in/transport requests only: `src/lib.rs`, `src/session.rs`; split into
  modules when it grows.
- Protocol mapping by default goes to `tg-app` (`td_real.rs`/`td_live.rs`):
  the mappings carry app policy (folder id offsets, sender colours, markup
  projection). Move a mapping here only together with plain snapshot types.
- The public `Update` in the update stream, `TdClient::id()` and
  `TdSession::client()` are an accepted part of the td-core<->tg-app adapter
  boundary. Revisit this placement when grammers is removed, when td-core is
  reused outside tg-app, or when td_real grows by whole new feature classes
  (calls, topics); until then `tdlib_rs` types must not leak past the three
  td-* modules in tg-app.

## Invariants
- TDLib is the protocol owner; do not reimplement MTProto here.
- `td_receive` is blocking, so it runs on its own thread; async code only
  subscribes to the broadcast stream.
- Authorization state arrives as an update, not as the response to
  `get_authorization_state`; never await that request.
- No UI types in this crate.

## Leave alone
- `tdjson` is downloaded by `tdlib-rs` at build time; do not vendor the DLL.
- Keep credentials, session paths and chat content out of logs.

## How to test this crate
`cargo test -p td-core`
