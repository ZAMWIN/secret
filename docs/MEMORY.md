# MEMORY — memory investigation

The [Windows feed comparison](#windows-feed-comparison) covers the 2026-12-31
debug mock runs. The original MEM-1 investigation (2026-12-11) added opt-in
GUI counters (`TG_RS_PERF=1`), inspected code and measured directory sizes.
Section 4 records historical release samples and the current budget protocol.

## 0. Metric vocabulary (canonical — use these names exactly)

Use separate labels for the following measurements:

| Metric | Source | What it is | What it is not |
| --- | --- | --- | --- |
| Headless `--mem-report` loaded working-set | `tg-rs --mem-report` output | Working set of the offline workload process (mock data ingested into `State`, no window, no renderer, no tdjson) | GUI memory of any renderer; live RSS |
| Working Set / WS | Task Manager, `Get-Process`.WorkingSet64 | Resident pages (private + shared) at sample time | Private commit; headless figure |
| Private Working Set | WMI `Win32_PerfFormattedData_PerfProc_Process.WorkingSetPrivate` | Private resident pages; release budget metric | Private commit or total WS |
| Private commit | `Get-Process`.PrivateMemorySize64 | Private committed bytes, including nonresident pages | Private Working Set |

Every recorded measurement must carry: binary (debug/release), renderer
(wgpu default/DX12/Vulkan, tiny-skia), backend (mock/TDLib/grammers),
scenario (cold-start / one-chat / after-scroll), and sample time.
A bare “MB” without those five fields is not evidence.

**Budget (owner-confirmed 2026-12-12): Private Working Set ≤200 MB,
release GUI, after-scroll scenario, default renderer.** Supersedes the
three conflicting formulations (BACKLOG “measured +20%” — rejected;
PROGRESS “≤200 MB Private proposed” — adopted; ADR 0011 “≤150 MB rule”
— that rule decided the renderer default, not this budget). The
after-scroll sample remains Manual-pending. See MVP.md §3.

## 0a. Launch timing (LP-1)

- `tools/measure-launch.ps1` reports two different numbers and they are
  never interchangeable. **window** is external: from just before
  `CreateProcess` until a visible window of that process with class
  `Window Class` and title containing `tg-rs` exists. **phases** are
  inside the app (`TG_RS_PERF=1`): `worker_ready`, `bootstrap_done`,
  `first_history`, `first_dialogs`, `status_online`, `window_opened`,
  all in ms since `shell::run` started its process clock. Quote a number
  with its build (debug/release), renderer and arguments; `--mock` never
  waits for TDLib, so a real-mode figure is a separate measurement.
- The renderer is part of the measurement: the stored preference decides,
  `ICED_BACKEND` overrides it. Compare builds with the same value.
- `mark_once` keeps one `Vec<&'static str>` behind a `Mutex` and is only
  reached with the flag on; with it off a mark is one `OnceLock` read.

## 1. Perf-snapshot instrumentation (tg-ui)

- Gate: `TG_RS_PERF` read once via `std::sync::OnceLock<bool>` in
  `crates/tg-ui/src/shell.rs`, enabled only for the exact value `1`
  (same rule as `crates/tg-core/src/perf.rs`). Reading it at runtime never
  touches `.env` values beyond the flag itself.
- Hook: the existing periodic subscription in `shell::subscription`
  (`time::every(5s)` → `Message::Tick`) already ran every 5 s for notice /
  typing expiry. `Message::Tick` now also calls `maybe_log_perf_snapshot`,
  throttled in the shell `App` to at most one line per 30 s. No new
  subscription was added; with the flag off the tick does one boolean check.
- Output: one log line per snapshot with the stable prefix
  `perf_snapshot`. **Deviation from the brief:** MEM-1 asked for a
  `tracing::info!` line, but tg-ui has no `tracing` dependency (only
  `tracing-subscriber`, which does not re-export the macros) and
  `crates/tg-ui/Cargo.toml` is outside MEM-1's file ownership, so the
  line uses the shell's existing `eprintln!` pattern (same mechanism the
  shell uses for notice/save errors) with identical field names.
  `shell::run` already enables target `tg_rs::perf=info` when
  `TG_RS_PERF=1`, so converting to `tracing::info!(target: "tg_rs::perf", …)`
  later is a drop-in swap once the dependency is added.
  **OWNER DECISION:** add `tracing = "0.1"` to tg-ui's Cargo.toml and
  swap the macro in, or keep `eprintln!`?
  Fields are counts and byte totals only — never content, names, paths
  or ids:

  | Field | Source (all public `State` fields, no tg-app change) |
  | --- | --- |
  | `dialogs` | `State.chats.len()` |
  | `history_rows` | sum of `State.messages` vec lengths (all chats) |
  | `open_rows` | `State.open_messages().len()` |
  | `sender_avatar_entries` / `_bytes` | `State.sender_avatars` entries; summed `RasterImage.rgba.len()` |
  | `chat_avatar_entries` / `_bytes` | non-`None` `Chat.avatar` entries; summed `rgba.len()` per entry (shared `Arc`s counted per entry) |
  | `stickers` | `State.stickers.len()` |
  | `width_cache_entries` | `feed::width_cache_len()` (`pub(crate)` accessor added in `feed.rs` over the thread-local `WIDTH_CACHE`) |

- **Not reported:** in-flight download count. It is not reachable from the
  shell `State` (no such field exists there), and approximating it from
  `media_path == None` rows would mislabel pending-ui rows as downloads.
  Skipped deliberately; adding it needs new plumbing through `State`.
- Tests: gate value, 30 s due logic, and counter aggregation are unit
  tested in `shell.rs`; `feed::width_cache_len()` is asserted in the
  existing width-cache test.

## 2. TDLib parameters and on-disk database size

Call site (read-only inspection): `TdClient::configure` in
`crates/td-core/src/lib.rs:200-221` calls the typed
`tdlib_rs::functions::set_tdlib_parameters`. Generated signature
(`target/debug/build/tdlib-rs-*/out/generated.rs:23541`):

```
set_tdlib_parameters(use_test_dc, database_directory, files_directory,
  database_encryption_key, use_file_database, use_chat_info_database,
  use_message_database, use_secret_chats, api_id, api_hash,
  system_language_code, device_model, system_version,
  application_version, client_id)
```

Values we pass, in order:

| Parameter | Value |
| --- | --- |
| `use_test_dc` | `false` |
| `database_directory` | `<tdlib_path>/db` |
| `files_directory` | `<tdlib_path>/files` |
| `database_encryption_key` | `""` (empty string — database not encrypted) |
| `use_file_database` | `true` |
| `use_chat_info_database` | `true` |
| `use_message_database` | `true` |
| `use_secret_chats` | `false` |
| `api_id` / `api_hash` | from runtime env `TG_API_ID` / `TG_API_HASH` (values never logged or recorded here) |
| `system_language_code` | `"en"` |
| `device_model` | `"tg-rs"` |
| `system_version` | `std::env::consts::OS` |
| `application_version` | td-core `CARGO_PKG_VERSION` |

Paths: `tg-app/src/td_real.rs:244-245` builds the parameters from
`startup.tdlib_path`, and `tg-app/src/startup.rs:84` sets
`tdlib_path = dirs::data_dir()/tg-rs/tdlib`. On Windows
`dirs::data_dir()` is `%APPDATA%`, so the database lives under
`%APPDATA%\tg-rs\tdlib\db` and downloaded files under
`%APPDATA%\tg-rs\tdlib\files`. (The `%LOCALAPPDATA%\tg-rs` directory does
not exist on this machine.)

Measured sizes (2026-12-11, sizes only via
`Get-ChildItem -Recurse -File | Measure-Object Length -Sum`; file contents
were not read):

| Directory | Files | Bytes | MiB |
| --- | --- | --- | --- |
| `%APPDATA%\tg-rs\tdlib` | 773 | 3,402,130,143 | 3,244.52 |
| `…\tdlib\db` | 184 | 24,394,179 | 23.26 |
| `…\tdlib\files` | 589 | 3,377,735,964 | 3,221.26 |

The TDLib database itself is small (23.26 MiB); essentially all of the
3.2 GiB is the `files` directory of downloaded media. Disk size is not
resident memory, but it bounds what `use_file_database` + downloads can
pull into page cache / mapped working set over time. **Unverified:** how
much of `files` is currently memory-mapped or cached by tdjson.

## 3. Iced / wgpu setup (from code)

- Backend features (`crates/tg-ui/Cargo.toml:10`):
  `iced = { version = "0.14", default-features = false, features = ["wgpu", "tiny-skia", "tokio", "svg", "image", "lazy", "web-colors", "crisp"] }`.
  Both renderers are compiled in. **Superseding note (ADR 0011):** the app
  now resolves the renderer before iced starts — `RendererPref::Auto`
  selects tiny-skia by setting `ICED_BACKEND=tiny-skia` when unset — so
  iced's own wgpu-first fallback order no longer decides the default.
  The fallback-compositor reading below is retained as history of the
  env-var mechanism.
- Antialiasing / renderer settings: the app never sets renderer settings.
  `shell::run` (`crates/tg-ui/src/shell.rs:1858ff`) builds the application
  with only `.subscription(...)`, `.theme(...)`, `.window(window_settings(...))`
  and `.title(...)` — there is no `.settings(...)` call, and
  `window_settings` sets window geometry only. Defaults therefore come
  from iced itself: `iced_core-0.14.0/src/settings.rs:52` defaults
  `antialiasing: true`, which `iced_graphics-0.14.0/src/settings.rs:50`
  converts to `Antialiasing::MSAAx4`. **Unverified:** whether MSAAx4
  render targets are actually allocated for this app's surfaces (iced
  applies antialiasing "for some primitives", e.g. canvas); no allocation
  was measured in this pass.
- Fonts: no bundled application fonts and no `load_font` calls in tg-ui.
  Text uses iced's global font system
  (`iced_graphics-0.14.0/src/text.rs:116-131`): `cosmic_text::FontSystem::new_with_fonts`
  seeded with the embedded `Iced-Icons.ttf` (plus `FiraSans-Regular.ttf`
  only under the `fira-sans` feature, which we do not enable) on top of
  the system font database (fontdb). Bold/italic/monospace spans in
  `feed.rs` only change weight/family requests against that system set.
- Forcing tiny-skia (iced 0.14, verified in registry sources): set the
  environment variable `ICED_BACKEND=tiny-skia` before launch.
  Evidence: `iced_renderer-0.14.0/src/fallback.rs:278` reads
  `env::var("ICED_BACKEND")` and tries each named backend against the
  primary (wgpu) then secondary (tiny-skia) compositor;
  `iced_wgpu-0.14.0/src/window/compositor.rs:271-272` accepts only
  `None | Some("wgpu")` and returns `GraphicsAdapterNotFound` for other
  names, while `iced_tiny_skia-0.14.1/src/window/compositor.rs:39`
  accepts `None | Some("tiny-skia") | Some("tiny_skia")`. So
  `ICED_BACKEND=tiny-skia` deterministically selects the software
  renderer. (PowerShell: `$env:ICED_BACKEND='tiny-skia'; .\tg-rs.exe …`)

## 4. Measurement protocol

Use WMI `WorkingSetPrivate` for the release budget in §0. Record elapsed
time and renderer for each sample. The release after-scroll check is
Manual-pending.

Scenarios (release build; run each until counters settle, then sample):

| # | Scenario | How | What it isolates |
| --- | --- | --- | --- |
| 1 | Mock GUI, release | `tg-rs.exe --mock`, idle 30 s | shell + renderer without network/TDLib |
| 2 | Tiny-skia, release | `$env:ICED_BACKEND='tiny-skia'` + `--mock` | software renderer vs wgpu GPU textures |
| 3 | Real, idle | normal launch, no chat opened, idle 30 s | TDLib + dialog list, cold feed |
| 4 | Real, chat open | open one chat, wait for history | history rows + avatars + media previews |
| 5 | Real, after scroll | scroll to top (load older pages), then back down | history growth, width cache, avatar growth |
| 6 | Grammers backend | `TG_BACKEND=grammers` (or the frozen path), repeat 3–5 | adapter comparison for the ADR 0010 gate |

PowerShell sampling (attach by process name; `tg-rs` binary name may
vary — adjust):

```powershell
$p = @(Get-Process tg-rs -ErrorAction Stop)
if ($p.Count -ne 1) { throw 'Expected one running client' }
foreach ($sample in 1..12) {
  $w = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process `
    -Filter "IDProcess=$($p[0].Id)" -Property WorkingSetPrivate
  if (!$w.WorkingSetPrivate) { throw 'No resident counter' }
  "{0:N1}s Private WS={1:N1} MB" -f ((Get-Date)-$p[0].StartTime).TotalSeconds, ($w.WorkingSetPrivate/1e6)
  Start-Sleep 5
}
```

With `TG_RS_PERF=1` set before launch, also capture the `perf_snapshot`
log lines at the same timestamps so WS movements can be tied to
dialog/history/avatar counts.

Historical samples from the previous `Get-Process` protocol:

| Date | Scenario | WS (MiB) | Private commit (MiB) | WS−commit (MiB) | Notes |
| --- | --- | --- | --- | --- | --- |
| 2026-12-11 | mock GUI release idle (wgpu) | 199 | 248 | −49* | 18 s sample, single process |
| 2026-12-11 | tiny-skia mock idle | 33 | 16 | 17 | 18 s and 38 s samples, window title confirmed present |
| 2026-12-11 | real launch (first chat auto-opened by bootstrap), idle | 280 | 309–310 | −29* | 20/45/75 s samples, no scrolling |
| | real, after scroll | | | | owner to sample interactively |
| 2026-12-11 | grammers backend (real, login/auto state) | 253 | 303 | −50* | `TG_BACKEND=grammers`, 18 s sample |
| | real, chat open (explicit) | | | | bootstrap auto-opens the first chat; the row above covers it |

\* WS minus private commit can be negative because some committed pages
are nonresident. The difference cannot measure shared memory.

### Currently known numbers

- Headless release `--mem-report` workload (no renderer): **14.53 MiB**
  loaded working set ([December 11 report](history/STATUS-2026-12-11.md) §6). This excludes wgpu/iced rendering
  entirely, so the gap to the GUI figure is renderer + TDLib + live data.
- Release GUI, idle cold start, session auto-load, samples at 20/45/75 s,
  **no scrolling** ([December 11 report](history/STATUS-2026-12-11.md) §6): private commit
  **309–310 MiB**, Working Set **280 MiB**, single process.
- Step decomposition (same day, same release binary, `PrivateMemorySize64`):
  mock+wgpu idle **248 MiB**, mock+tiny-skia **16 MiB**, grammers real
  **303 MiB**, TDLib real **310 MiB**. These historical commit figures
  informed ADR 0011. They cannot establish the resident budget.
- Working Set experiments (2026-12-11, release GUI, `Get-Process`
  Working Set; fact of record from PROGRESS): mock wgpu **197 MB**,
  mock DX12 **132 MB**, mock Vulkan **181 MB**, mock tiny-skia **33 MB**;
  real DX12 **220 MB** vs real tiny-skia **110 MB**. These are Working
  Set figures — do not compare them directly against Private figures
  above without naming the metric (§0).
- On-disk TDLib state (§2): db 23.26 MiB, files 3,221.26 MiB — disk, not
  resident memory.

## Unverified claims

- Whether default MSAAx4 antialiasing allocates extra render targets for
  this app (code default exists; allocation not measured).
- How much of the 3.2 GiB TDLib `files` directory is resident/mapped.
- Live release GUI Private Working Set after scrolling (scenario 5).
  The historical 309–310 MiB measures private commit at idle.
- In-flight download counts — not instrumented (not reachable from shell
  `State`; see §1).

**OWNER DECISION:** add an in-flight-download counter to `State` (new
plumbing through tg-app) or accept its absence from perf snapshots?
**Settled 2026-12-12 (owner, on agent recommendation):** numeric budget =
Private Working Set ≤200 MB, release GUI, after-scroll scenario (§0/§4).
The after-scroll GUI sample itself remains Manual-pending (owner).

## Arch Linux and Hyprland report

External report, 2026-12-28: Heaptrack highlighted the startup allocation
in [`td_core::updates`](../crates/td-core/src/lib.rs). Source inspection
confirms the Tokio broadcast reserves 8,192 slots for `(Update, i32)` at
creation. Once all receivers have read an event, its value is dropped;
the slot storage stays allocated. The screenshot establishes an allocation
site. Leak investigation needs repeated samples of retained heap under the
same workload. Heaptrack figures are separate from resident memory and the
Windows budget in §0. Keep the capacity and lag recovery described in
[Architecture](ARCHITECTURE.md#invariants-verified-in-code-2026-12-13).

The tester also reported delays opening and scrolling chats. At the time,
chat selection and avatar updates could rebuild the entire loaded history.
The report does not link the delays to the buffer.

Follow-up, 2026-12-28: the tester estimated 10–20 s to launch the `tg-rs`
debug GUI with wgpu and TDLib on Arch/Hyprland. Under Heaptrack the supplied
summary reports about 12.7 s from the first log to `renderer active`, about
1 s for TDLib initialization, a 4.4 s gap before Vulkan instance creation and
about 4 s around GL/EGL probing. No errors or panics were reported. The raw
log was unavailable. These approximate intervals do not establish exclusive
costs or typical startup time. Compare unprofiled launches with wgpu API Auto,
explicit Vulkan and explicit OpenGL; record the actual renderer and API.

The [measured feed window](decisions/DECISIONS.md#measured-feed-window-2026-12-31)
keeps widget construction on the UI thread. Linux results remain Manual-pending.

Manual-pending: compare tiny-skia and wgpu on the same build and chat.
Profile chat opening separately from scrolling already-loaded history;
record pagination separately. For heap samples, record the build, backend,
renderer, scenario and sample time. Share anonymized summaries only.

### Linux memory retention report

Reported 2026-12-28: the tester says `tg-rs` held about `1.6G` without
returning memory to the system. The cropped process-monitor capture shows
that value for a binary under `profiling`. The column header, build settings,
renderer, backend, workload, elapsed time and idle interval are unknown.
The single sample cannot establish RSS, growth over time or a leak. There is
no confirmed link to the earlier Heaptrack allocation.

**Heaptrack text report, 2026-12-28.** `tg-rs` profiling GUI, Linux/Wayland,
wgpu/Vulkan per tester, TDLib confirmed by the stack, scrolling for a run of
1,081.43 s (18:01). Build flags, exact scroll sequence, idle time and shutdown
method are unknown. Only anonymized aggregates are recorded here.

- Peak heap **1.10 GB**; peak RSS **1.68 GB including Heaptrack overhead**.
  Heaptrack reports 1.08 GB `Leaked` at trace end. This includes allocations
  for which no free was recorded and can include reachable caches. The report
  does not establish reachability or memory returned after an idle interval.
- 34,689,176 allocation calls, including 3,325,612 temporary allocations.
  Sidebar label truncation and message text parsing appear in the temporary
  stacks. Allocation counts alone cannot explain the reported UI stalls.

| Text report: contribution at heap peak | MB | Calls |
| --- | ---: | ---: |
| Inline media preview decode → `td_live::raster` | 418.71 | 479 |
| `build_rows` → `bubble` → `handle_plain` → `to_vec` (five listed stacks) | 408.55 | 417 |
| `td_core::updates` → Tokio `broadcast::channel` | 129.04 | 1 |

The listed preview and UI pixel allocations total **827.26 MB**, about 75%
of peak heap. The text report groups by allocator and prints only leading
callers. The five UI stacks are a subtotal of the 416.77 MB allocator group.
The separate avatar decode branch contributed 487.62 KB over 145 calls.
The 129.04 MB channel allocation belongs to the 130.39 MB allocator group.
It occurs once during initialization and cannot explain repeated growth while
scrolling. Parent groups and child stacks must not be added together.

**Earlier Heaptrack GUI captures.** `Consumed` rose in steps from 257.3 MB
at 02:41 to about 1.1 GB (selected delta +824.1 MB). The selection ends at
18:06, slightly beyond the text report's duration. The summary showed a heap
peak at 16:39 while parsing was still in progress. Keep the GUI's grouped
figures separate; the text export has no per-stack `Leaked` section.

| Bottom-Up allocation path | Peak | Leaked | Allocations |
| --- | ---: | ---: | ---: |
| `td_live::raster` (all callers) | 419.2 MB | 438.5 MB | 627 |
| ↳ `finish` async branch (included above) | 418.7 MB | 438.0 MB | 479 |
| `build_rows` → `bubble` → `handle_plain` → `to_vec` | 411.1 MB | 430.3 MB | 419 |

The two distinct allocation paths account for **868.8 MB** in the GUI's
`Leaked` column. Allocation counts do not identify unique photos.

Source checks at the time of the report (before [shared image pixels](decisions/DECISIONS.md#shared-image-pixels-2026-12-31)):

- [TDLib delivery](../crates/tg-app/src/td_live.rs) shares decoded RGBA
  across preview recipients. [State](../crates/tg-app/src/state.rs) limits
  history by row and chat counts (500 and 32, with eviction protections).
  Large previews can consume substantial memory within these limits.
- [Feed bubbles](../crates/tg-ui/src/feed.rs) use the unmasked path in
  [the shared image cache](../crates/tg-ui/src/avatar.rs). On a miss it
  copies the RGBA bytes into an Iced handle and keeps a strong reference to
  the source raster. The cache evicts in insertion order above 512 entries,
  with no byte budget. This explains how two pixel buffers can coexist.
  The 430.3 MB stack is for message images. Circular avatars take a separate
  masked path and already decode at a 40 px edge.

Manual-pending — compare repeated scrolling over the same media with new
media, then leave the chat and check which raster and handle references
survive eviction. The [preview budget](decisions/DECISIONS.md#feed-preview-budget-2026-12-31)
is experimental.
Preserve the update buffer and lag recovery during image tests.

Manual-pending — when profiling resumes, record the build, renderer/API,
backend and profiler status. Compare Linux RSS, PSS and private dirty pages
at startup, after a repeatable chat and media workload, and after 1 and 5
minutes idle. Repeat in the same process to check whether usage plateaus
or keeps growing. Keep only aggregate values and elapsed times.

## Windows feed comparison

2026-12-31 +04:00. Temporary `feed_probe` debug GUI, native Iced shell at
940×660, `--mock`, one process per renderer and revision, no profiler. The
probe supplied synthetic deltas from a MockTg template and forwarded scroll
events. It excluded network, history fetch, decode, disk I/O and a live worker.
Each of five chats had 500 variable-length messages including 32 distinct
512×384 RGBA photos. Two passes each used 16 equal scrollbar jumps from the
latest row to the oldest and back in chat five. After a 2.2 s pause at each
checkpoint, the harness sampled WMI by process. The counter refresh can lag
short intervals. Clearing deselected the chat and applied `CacheCleared`.

The baseline was `bb990f8`. Intermediate runs isolated shared pixels and
the preview budget (`8fc65b3`), then the feed window before the software
redraw change. The last run includes all three changes. History RGBA after
five chats and after each pass went from 125,829,120 to 41,680,896 bytes;
all runs reached zero history RGBA after clearing. These counts exclude
renderer allocations and the rest of the process.

Private Working Set, decimal MB @ seconds since process start:

| Renderer / change | Startup | First chat | Five chats | Pass 1 | Pass 2 | Clear |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| tiny-skia baseline | 105.6 @ 5.0 | 110.0 @ 7.6 | 360.2 @ 12.5 | 315.9 @ 24.2 | 315.9 @ 36.2 | 316.6 @ 39.7 |
| tiny-skia pixels + budget | 84.6 @ 7.3 | 84.6 @ 7.6 | 131.9 @ 12.6 | 107.0 @ 24.7 | 107.0 @ 36.9 | 47.9 @ 40.4 |
| tiny-skia + window | 45.9 @ 5.1 | 45.9 @ 7.3 | 66.8 @ 11.9 | 67.4 @ 23.3 | 67.5 @ 35.0 | 21.2 @ 38.4 |
| tiny-skia final | 45.7 @ 7.4 | 45.7 @ 7.7 | 65.7 @ 11.7 | 67.0 @ 16.9 | 67.6 @ 21.9 | 21.1 @ 25.4 |
| wgpu Vulkan baseline | 133.1 @ 6.8 | 199.9 @ 10.3 | 410.1 @ 14.0 | 410.7 @ 18.4 | 410.8 @ 22.9 | 410.9 @ 26.3 |
| wgpu Vulkan pixels + budget | 116.0 @ 5.6 | 158.4 @ 9.2 | 191.3 @ 12.8 | 192.0 @ 17.3 | 192.1 @ 21.7 | 169.2 @ 25.1 |
| wgpu Vulkan + window | 116.9 @ 6.4 | 143.8 @ 9.8 | 163.0 @ 13.4 | 163.9 @ 17.9 | 163.9 @ 22.3 | 122.9 @ 25.7 |
| wgpu Vulkan final | 117.4 @ 6.9 | 144.4 @ 10.3 | 164.2 @ 14.0 | 165.0 @ 18.3 | 165.0 @ 22.8 | 123.2 @ 26.2 |

Timing definitions: `apply` covers selection and history deltas after fixture
creation. `tree` averages five fresh `Tree::new(shell::view(...))` calls.
Windowed rows are built during layout, so tree time alone omits that cost.
`open` and each `pass` measure action to second `window::frames` event,
including event handling and renderer scheduling. They do not measure FPS
or network latency. Use medians for five opens and each set of 16 jumps.

| Renderer / change | Apply µs | Tree µs | Open ms | Pass 1 ms | Pass 2 ms | Slowest jump ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| tiny-skia baseline | 58 | 6,102 | 325.3 | 561.9 | 535.9 | 847.7 |
| tiny-skia pixels + budget | 3,224 | 5,882 | 372.2 | 579.4 | 544.7 | 848.9 |
| tiny-skia + window | 3,253 | 50 | 241.3 | 526.4 | 522.7 | 834.3 |
| tiny-skia final | 3,331 | 58 | 117.8 | 114.4 | 100.4 | 136.0 |
| wgpu Vulkan baseline | 44 | 5,852 | 56.3 | 33.0 | 33.3 | 35.1 |
| wgpu Vulkan pixels + budget | 100 | 7,359 | 58.0 | 33.4 | 32.3 | 51.9 |
| wgpu Vulkan + window | 3,033 | 74 | 24.9 | 33.7 | 33.4 | 50.3 |
| wgpu Vulkan final | 3,385 | 120 | 18.4 | 33.7 | 33.4 | 50.3 |

In a separate `feed_probe --mock --layout` debug run with headless tiny-skia,
one synthetic chat and 620×540 layout limits, median feed construction **plus
first layout** fell from 48.51 ms at `8fc65b3` to 4.36 ms. Repeat layout of
the same tree fell from 1.26 ms to 0.033 ms. Each median uses five fresh
trees after one warm-up (first cold build + layout: 159.64 vs 56.70 ms).

A separate temporary timer around tiny-skia `Renderer::draw` in the windowed
debug mock run showed 12–46 damage rectangles on fragmented jumps and
350–851 ms of painting. Single-rectangle jumps took 51–70 ms. Each rectangle
replayed layers and rebuilt clip masks. This motivated the [dense redraw
change](../vendor/README.md#local-patch). The timer was removed before the
final comparison.

After the second pass, private resident memory was down 79% on tiny-skia
and 60% on Vulkan. The trade-off was higher bulk delta application time
(about 3.3 ms median in the final runs). Scroll callbacks rose from 36 to
62 per run as measurements refined the scroll extent. Vulkan median jump
latency barely changed and its slowest jump increased. This short run cannot
establish a long-term plateau. Manual-pending: the §0 release budget and
live TDLib performance on Windows and Linux.
