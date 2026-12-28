# TDLib cache policy

**Settings → Advanced → Clear cache** requests immediate cleanup. The storage limit
sets a target for scheduled cleanup. The directory can stay above that
target because TDLib skips some file types and protects recent files.

## Implemented (2026-12-11, STOR-2)

| Setting | Behaviour |
| --- | --- |
| Storage limit | 500 MiB, **1 GiB** (default), 2 GiB or 5 GiB. Older preferences without `storage_limit` load with 1 GiB. |
| Schedule | The [worker](../crates/tg-app/src/worker.rs) waits 60 seconds after bootstrap, then six hours between runs. Each run reads the latest limit. Logout stops the timer. Failures log the error class and wait for the next run. |
| Periodic cleanup | The [TDLib adapter](../crates/tg-app/src/td_real.rs) passes `storage_plan` to `optimizeStorage`: size in bytes, `ttl = 14`, `count = -1` (TDLib default), `immunity_delay = 3600` seconds. |
| Manual cleanup | `clear_cache` requests `size = 1`, `ttl = 0`, `count = 0` and `immunity_delay = 0`. |
| Exemptions | Both calls use empty file-type and chat filters. TDLib normally spares thumbnails, profile photos, stickers and wallpapers. The periodic call also protects new files for one hour. |

**Age limit:** the [decision](decisions/DECISIONS.md) calls for 14 days.
The adapter passes `ttl_days` directly as `14`. The pinned 1.8.61 schema
does not specify the unit for `ttl`. The available TDLib 1.8.72 source
(`FileGcParameters.cpp` and `FileGcWorker.cpp`) compares it in seconds.
The effective age limit on the pinned binary needs verification.

Settings measures the size of `files/` when the panel opens. Whether TDLib
also counts `db/` toward the target remains unverified. The database uses
an empty encryption key; protect local data as described in the [setup guide](../README.md#sign-in).
The frozen grammers cache has a separate 200 MiB limit.

**Manual-pending:** confirm the age threshold and observe cache size after
scheduled cleanup on the pinned TDLib build. Record results in the [journal](PROGRESS.md).

The [STOR-1 investigation](history/STOR-1.md) covers the original measurements,
alternatives and the decision to keep automatic optimizer options research-only.
