# Request classes

Classification is based on the action's visible purpose: user-requested writes and global account operations are must-reach; work tied to the selected chat, active query, or visible viewport is relevance-bound. This is an analysis snapshot, not an implementation change.

## UserAction variants

Every action is declared in [`UserAction`](../../crates/tg-app/src/action.rs) and dispatched by `Worker::handle` in [`worker.rs`](../../crates/tg-app/src/worker.rs).

| UserAction | Worker handler/helper | Class |
|---|---|---|
| `Bootstrap` | `Worker::handle` → `Worker::bootstrap` | must-reach |
| `SelectChat` | `Worker::handle` → `Worker::select_chat` → `Worker::select_chat_with_timing` | relevance-bound |
| `SelectFolder` | `Worker::handle` | relevance-bound |
| `SetQuery` | `Worker::handle` | relevance-bound |
| `Send` | `Worker::handle` → `Worker::send_to` → `Worker::deliver` | must-reach |
| `Edit` | `Worker::handle` | must-reach |
| `Attach` | `Worker::handle` → `Worker::attach` → `Worker::finish_upload` | must-reach |
| `Delete` | `Worker::handle` | must-reach |
| `Reply` | `Worker::handle` | relevance-bound |
| `CancelReply` | `Worker::handle` | relevance-bound |
| `Forward` | `Worker::handle` → `Worker::send_to` → `Worker::deliver` | must-reach |
| `Pin` | `Worker::handle` | must-reach |
| `Archive` | `Worker::handle` | must-reach |
| `LoadOlder` | `Worker::handle` → `Worker::load_older` | relevance-bound |
| `RequestMedia` | `Worker::handle` → `Worker::request_media` | relevance-bound |
| `RequestFullPhoto` | `Worker::handle` | relevance-bound |
| `RequestAvatars` | `Worker::handle` → `Worker::request_avatars` | relevance-bound |
| `JumpTo` | `Worker::handle` → `Worker::jump_to` | relevance-bound |
| `BeginEdit` | `Worker::handle` | relevance-bound |
| `EditLast` | `Worker::handle` | relevance-bound |
| `CancelEdit` | `Worker::handle` | relevance-bound |
| `ToggleEmoji` | `Worker::handle` | relevance-bound |
| `InsertEmoji` | `Worker::handle` | relevance-bound |
| `SetTyping` | `Worker::handle` | relevance-bound |
| `OpenProfile` | `Worker::handle` | relevance-bound |
| `CloseProfile` | `Worker::handle` | relevance-bound |
| `ClearCache` | `Worker::handle` | must-reach |
| `Logout` | `Worker::handle` | must-reach |
| `LoginPhone` | `Worker::handle` → `Worker::login_step` | must-reach |
| `LoginCode` | `Worker::handle` → `Worker::login_step` | must-reach |
| `LoginPassword` | `Worker::handle` → `Worker::login_step` | must-reach |
| `RestoreUnsent` | `Worker::handle` | must-reach |
| `Retry` | `Worker::handle` → `Worker::deliver` | must-reach |
| `DismissFailed` | `Worker::handle` | relevance-bound |

OWNER DECISION: Pin, Archive, ClearCache, Logout, Login*, Bootstrap, and RestoreUnsent are classified must-reach as explicit user/global operations; confirm if the intended must-reach set is limited to send, edit, delete, and read.

## Internal TgClient requests

The boundary is [`TgClient`](../../crates/tg-app/src/client.rs); the real adapter is [`RealTg`](../../crates/tg-app/src/real.rs).

| Request | Call site in tg-app | Class |
|---|---|---|
| `chats` | `Worker::bootstrap` | must-reach |
| `folders` | `Worker::bootstrap` | must-reach |
| `history` | `Worker::select_chat_with_timing`, `Worker::jump_to`, `Worker::load_older` | relevance-bound |
| `request_media` | `Worker::request_media` | relevance-bound |
| `request_full_photo` | `Worker::handle` | relevance-bound |
| `request_avatars` | `Worker::request_avatars` | relevance-bound |
| `send` | `Worker::deliver` | must-reach |
| `edit` | `Worker::handle` | must-reach |
| `send_file` | task created by `Worker::attach` | must-reach |
| `delete` | `Worker::handle` | must-reach |
| `read` | `Worker::select_chat_with_timing`, `Worker::live_event`, `Worker::spawn_read` | must-reach |
| `pin` | `Worker::handle` | must-reach |
| `archive` | `Worker::handle` | must-reach |
| `search` | `Worker::handle` | relevance-bound |
| `profile` | `Worker::handle` | relevance-bound |
| `clear_cache` | `Worker::handle` | must-reach |
| `typing` | `Worker::handle` | relevance-bound |
| `login_phone` | `Worker::handle` | must-reach |
| `login_code` | `Worker::handle` | must-reach |
| `login_password` | `Worker::handle` | must-reach |
| `sign_out` | `Worker::handle` | must-reach |

OWNER DECISION: The code has no selection epoch or cancellation token yet; this document uses the requested classes to identify current behavior, not to assert that cancellation is implemented.

## Switch and stale-result analysis

- No chat-switch path explicitly aborts must-reach work. `Worker::handle` awaits ordinary requests serially. `Worker::attach` and `Worker::spawn_read` spawn tasks that continue across selection changes.
- `Worker::run` handles `reads_done` and calls `ReadQueue::finished`, but no call to `ReadQueue::push` exists in `worker.rs`; `Worker::spawn_read` therefore has no initial enqueue path in the current worker.
- `UserAction::Edit` is must-reach but `Worker::handle` returns early unless `state.selected == Some(chat)` and `state.editing == Some(id)`. An edit queued for the prior chat can therefore be dropped after a selection change.
- `Worker::select_chat_with_timing` and `Worker::live_event` await `read` in the worker loop. These requests are not cancelled by a switch, but delay handling later actions/live events.
- Upload completion is applied using the returned message's `chat_id` and the placeholder's `random_id`; it may complete after a switch, but is not attached to the newly selected chat.
- `RealTg::request_media` emits `MediaReady` with the original `chat_id` and `message_id`; `Worker::live_event` updates only that chat's matching loaded message. It is not discarded by selection epoch, but does not migrate to another chat.
- `FullPhotoReady`/`FullPhotoFailed` carry chat and message IDs; `tg-ui::shell::update` checks both against the open viewer before changing it.
- `AvatarReady` is global and keyed by `AvatarTarget`; it is not selection-bound.
- `Worker::handle` stores `OpenProfile` results as `Delta::Profile(Some(profile))` without checking the current selected chat. Profile state is not cleared in `select_chat`; a prior chat's profile can remain after a switch.
- `UserAction::Reply`, `Retry`, and `DismissFailed` carry only message IDs. Their handlers use the current worker state/open feed; IDs are not chat-qualified, so a stale action can resolve against a different selected chat if IDs overlap.
- `UserAction::SetTyping` also carries no chat ID and resolves `state.selected` when handled, so a queued typing action can target the newly selected chat.
- `UserAction::Forward` carries message IDs and destination but not the source chat; `Worker::handle` reads the source from `state.selected`. A source-selection change before handling can make it read another chat's matching IDs or find no source message.

## Read-queue regression

`reads::tests::a_lower_target_never_moves_the_cursor_back` in [`reads.rs`](../../crates/tg-app/src/reads.rs) expects the lower queued target to be discarded. By inspection, `ReadQueue::push` stores that target in `pending` while the first request is in flight; `ReadQueue::finished` then returns it. The test was read, not run.
