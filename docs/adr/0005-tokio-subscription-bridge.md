# ADR 0005 — Tokio worker behind an Iced Subscription

- Status: accepted, 2026-11-29.

## Context
The app core must have exactly one writer of state, must prioritise queued UI
actions over live Telegram updates, and must never hold a store lock across an
await. Iced 0.14 offers `Task::perform` for commands and `Subscription::run`
for long-lived streams.

## Options
1. Keep an `Arc<Mutex<Store>>` in the Iced state and lock it in `update`.
2. Run a Tokio worker that owns the store, expose an unbounded action sender
   and a delta receiver, and bridge them with `iced::stream::channel` inside a
   `Subscription::run` stream.
3. Poll the store from a `time::every` subscription.

## Decision and trade-off
Option 2. `Subscription::run(worker_stream)` creates two mpsc channels, sends
`Message::Ready(ActionSender)` to the shell, spawns `Worker::run`, and forwards
each `Delta` into Iced. `Worker::run` uses `tokio::select! { biased; ... }` so
actions win over live events. The UI holds only a cloned `State` and applies
deltas; there is no lock in the UI thread and no lock held across an await.
Cost: one extra channel hop per action and delta, and the worker runs for the
lifetime of the subscription.
