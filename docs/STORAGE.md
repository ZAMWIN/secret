# TDLib cache policy

**Settings → Advanced → Clear cache** requests immediate cleanup. The storage limit
sets a target for scheduled cleanup. The directory can stay above that
target because TDLib skips some file types and protects recent files.

## Downloads

Opening a chat, scrolling, jumping, resyncing and receiving messages can
request only photo previews and still stickers. Turning off automatic
previews keeps cached images available. Documents, video, voice notes,
audio and animations require **Download**. Opening a downloaded file takes
a separate click and is restricted to supported file types. TDLib owns
the files and its database; never delete individual files behind its back.

## Scheduled and manual cleanup (STOR-2)

| Setting | Behaviour |
| --- | --- |
| Storage limit | 500 MiB, **1 GiB** (default), 2 GiB or 5 GiB. Older preferences without `storage_limit` load with 1 GiB. |
| Schedule | The [worker](../crates/tg-app/src/worker.rs) waits 60 seconds after bootstrap, then six hours between runs. Each run reads the latest limit. Logout stops the timer. Failures log the error class and wait for the next run. |
| Periodic cleanup | The [TDLib adapter](../crates/tg-app/src/td_real.rs) passes `storage_plan` to `optimizeStorage`: size in bytes, `ttl = 1209600` seconds (14 days), `count = -1` (TDLib default), `immunity_delay = 3600` seconds. |
| Manual cleanup | `clear_cache` requests `size = 1`, `ttl = 0`, `count = 0` and `immunity_delay = 0`. |
| Exemptions | Both calls use empty file-type and chat filters. TDLib normally spares thumbnails, profile photos, stickers and wallpapers. The periodic call also protects new files for one hour. |

**Age limit:** the [tdlib-rs build](https://github.com/FedericoBruzzone/tdlib-rs/blob/73f220ae28dfd612e1e6ca6f9adfb4b69d411477/.github/workflows/build-tdlib.yml#L8-L9)
pins TDLib 1.8.61. [Requests.cpp](https://github.com/tdlib/td/blob/6d509061574d684117f74133056aa43df89022fc/td/telegram/Requests.cpp#L2886)
and [FileGcParameters.cpp](https://github.com/tdlib/td/blob/6d509061574d684117f74133056aa43df89022fc/td/telegram/files/FileGcParameters.cpp#L25-L26)
pass a nonnegative `ttl` through unchanged. [FileGcWorker.cpp](https://github.com/tdlib/td/blob/6d509061574d684117f74133056aa43df89022fc/td/telegram/files/FileGcWorker.cpp#L119-L139)
compares the last access time in seconds with `now - ttl`. Size and count
limits can remove eligible files sooner, once the one-hour protection ends.

**At the size target:** TDLib filters out protected files, then removes
eligible files in order of last access, oldest first. Choosing 2 GiB sets
that target for the next scheduled run. Crossing it does not trigger a run
immediately. `getStorageStatisticsFast` reports an approximate total across
file types. It cannot tell how much is eligible for removal. The client
keeps cleanup off the download path: several simultaneous downloads could
otherwise start competing full scans.

Settings measures the size of `files/` when the panel opens. Whether TDLib
also counts `db/` toward the target remains unverified. The database uses
an empty encryption key; protect local data as described in the [setup guide](../README.md#sign-in).
The frozen grammers cache has a separate 200 MiB limit.

**Manual-pending:** compare aggregate cache size and file count before and
after scheduled cleanup on Windows. Record results in the [journal](PROGRESS.md).

The [STOR-1 investigation](history/STOR-1.md) covers the original measurements,
alternatives and the decision to keep automatic optimizer options research-only.
