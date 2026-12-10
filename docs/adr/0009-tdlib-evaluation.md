# ADR 0009: Evaluate TDLib for the full-feature goal

Date: 2026-12-08. Status: accepted, 2026-12-08.

## Context

ADR 0001 chose `grammers` over TDLib when the MVP was narrow and "pure Rust, no
C++ build chain" was the priority. The owner has since widened the goal to the
full working feature set of Telegram, which makes most of the protocol surface
our responsibility: archive folders, media pipeline, albums, secret chats,
calls, reactions, topics, and so on.

## Spike evidence (2026-12-08)

A throwaway crate in `%TEMP%` (`td-spike`) used `tdlib-rs 1.4.0` with the
`download-tdlib` feature on Windows x86_64:

- `tdjson` 1.8.61 was downloaded from the crate's GitHub release; no C++
  toolchain, cmake build, or manual DLL install was needed.
- The library linked and ran: `tdjson client created: 1`.
- The update stream delivered `updateOption` (`version` = `1.8.61`) and
  `updateAuthorizationState { authorization_state = WaitTdlibParameters }`.
- API shape: `tdlib_rs::create_client()`, `tdlib_rs::receive()` returning
  `(enums::Update, client_id)`, and generated `tdlib_rs::functions::*`.
- Finding: awaiting `functions::get_authorization_state()` can hang because
  TDLib delivers the authorization state as an update; consume updates instead.

This spike used no account, no session, and no credentials.

## Options

1. Stay on grammers and keep reimplementing Telegram features.
2. Migrate the protocol layer to TDLib behind the existing `TgClient` seam.
3. Run both stacks.

## Recommendation

Option 2. The `TgClient` boundary already isolates protocol code: a `TdTg`
adapter in a new `td-core` crate can replace `RealTg` while `Worker`, `State`,
`Delta`, the Iced UI and `MockTg` stay unchanged. The SOCKS5 -> obfuscated2
bridge is unaffected because TDLib accepts a SOCKS5 proxy.

Costs to confirm before switching: RSS with one chat open (the release budget),
binary size, TDLib's own session/cache ownership, the dependency whitelist, and
TDLib's license text. The `tdlib-rs` crate is MIT/Apache-2.0; TDLib itself must
be checked separately.

## Migration sketch

1. New `crates/td-core` with the `tdjson` loop and `TdTg: TgClient` behind a
   Cargo feature, so the workspace keeps building with grammers.
2. Map TDLib updates to the existing `LiveEvent` model and actions to
   `functions::*`; keep the proxy bridge.
3. Measure RSS and startup against the release budget.
4. Remove grammers only after the adapter reaches parity.

## Decision

Accepted by the owner on 2026-12-08: migrate the protocol layer to TDLib
behind `TgClient`, keep grammers until the adapter reaches parity, and continue
development on `main`.

OWNER DECISION: set the memory budget in RSS MB with one chat open.

## Implementation deviation (2026-12-10)

`TdTg` landed in `tg-app` (`td_real.rs`/`td_live.rs`/`td_markup.rs`) instead
of `td-core` as sketched above: the `TgClient` trait and the app model live
in `tg-app`, so implementing the trait in `td-core` would cycle, and the
mappings carry app policy (folder id offsets, sender colours, markup
projection), not only protocol translation. The seam the Worker/UI depend
on — `TgClient` and `LiveEvent` snapshots — is unchanged; `td-core` owns
transport, fan-out and sign-in. `tdlib_rs` types are contained in the three
td-* modules of `tg-app` (grep-verifiable invariant). Revisit when grammers
is removed, when `td-core` is reused outside `tg-app`, or when wholly new
feature classes (calls, topics) arrive.
