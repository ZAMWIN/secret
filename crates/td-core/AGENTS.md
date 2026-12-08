# td-core

## Responsibility
TDLib adapter: one `tdjson` client, its blocking update loop and the async
update fan-out that the application consumes through `TgClient`.

## Real modules
- `src/lib.rs`
- `src/auth.rs` (authorization state mapping)
- `src/session.rs` (sign-in driver over one client)
- `build.rs` (runs `tdlib_rs::build::build`, which downloads `tdjson`)

## Where new code goes
- JSON request/response mapping: `src/lib.rs`; split into modules when it grows.
- Update translation: keep TDLib types inside this crate and send plain
  snapshots to `tg-app`.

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
