# Ideas

## Live product first

Do not treat a release as ready until its gates are verified:

- No release is accepted; live workflows, visual fidelity, native renderer timings, release packaging and the memory budget still need owner verification ([MVP.md](MVP.md), Gates for every release; [PROGRESS.md](PROGRESS.md)).
- Owner live checks remain required for startup/reconnect/login; incoming/outgoing identities and replies; photo, sticker, avatars and older history; scroll, unread state and live-update recovery ([MVP.md](MVP.md), Owner live checks).
- Investigate reported proxy `-404` transport failures if they reproduce with the owner's known-good proxy; triage malformed local hosts warnings separately ([PROGRESS.md](PROGRESS.md)).
- The recorded settings panel, forward banner, edited marker, sender colours, unread switches, config-driven panels, fetched replies, attachment transfer and TCP_NODELAY A/B checks are Manual-pending in [PROGRESS.md](PROGRESS.md).
- `reads::tests::a_lower_target_never_moves_the_cursor_back` no longer fails: commit `6b0c74d` changed `ReadQueue` (the in-flight id is now stored per chat and lower/equal targets are ignored). The original test assertion was not changed; a new equal-target test was added. See [BACKLOG.md](BACKLOG.md) A01 for owner confirmation.

## Native feature proposals (2026-12-28)

Owner feedback, for later review. Prefer small opt-in features in Advanced
Settings. These proposals have no assigned release or backlog position.

- **Outgoing formatting defaults.** Apply a chosen style (for example,
  italics) to each outgoing text. Offer a separate automatic quote style
  for replies. Preview the result, preserve explicit formatting and links,
  and let the sender override it for one message.
- **Per-chat automation.** Select source chats, including private conversations,
  and content types (messages, images, videos or files). Configure local
  archiving and forwarding separately. Show the destination and require
  explicit opt-in, respect content protection and permissions, bound disk
  use, prevent forwarding loops and allow pausing or deleting a rule.
- **Bot sign-in.** Explore a dedicated interface for an owned bot account,
  with clear bot identity, supported actions and session isolation. Keep bot
  credentials out of preferences and diagnostics.
- **Embedded players.** Explore optional inline media players alongside the
  planned media work. Check dependency size, memory and lazy loading before
  selecting an implementation.

## Post-MVP backlog

All sources below are recorded only at README level; no claim is made about fork implementation.

| Idea | Source | Cost | Note | Status |
|---|---|---:|---|---|
| Compact chat list | tdesktop forks (README level) | small | UI only. | post-MVP |
| Go-to-first-message button | tdesktop forks (README level) | medium | Needs loading the start of history. | post-MVP |
| Copy `@username` | tdesktop forks (README level) | small | — | post-MVP |
| Full last-seen time and last-seen in the chat list | tdesktop forks (README level) | small | — | post-MVP |
| Always-on-top toggle | tdesktop forks (README level) | medium | Windows-specific integration. | post-MVP |
| Hide own phone number in profile/settings | tdesktop forks (README level) | small | — | post-MVP |
| Search selected text | tdesktop forks (README level) | medium | Needs text selection, not present yet. | post-MVP |
| Media prefetch margin while scrolling | tdesktop forks (README level) | medium | Keep memory bounds. | post-MVP |
| Local folders | tdesktop forks (README level) | medium | Own storage, not server folders. | post-MVP |
| Custom text replacements | tdesktop forks (README level) | medium | — | post-MVP |
| Forward without author / to several chats | tdesktop forks (README level) | medium | Today `Worker::handle` forwards text through `Worker::send_to`; verify the API drop-author option before use. | post-MVP |
| Show datacenter and original file date | tdesktop forks (README level) | small | Useful for diagnostics. | post-MVP |
| Streamer mode: hide names/numbers/previews | tdesktop forks (README level) | medium | UI only. | post-MVP |
| Font choice/scale | tdesktop forks (README level) | small | Font scale already exists as persisted `font_percent`; a font-family choice was not found. | post-MVP |

## Proposed 2026-12-12 (agent) — awaiting owner, not backlog order

Recorded per owner direction (parity first; plugins deferred; TUI after
the seam is proven). None of these enters BACKLOG.md order without the
owner; costs are judgement, **Unverified**.

| Idea | Sketch | Note | Status |
|---|---|---|---|
| Icon packs | Swappable semantic icon sets behind the existing icon abstraction | UI-only; keep the current set as default | proposed (agent) |
| Font-metrics abstraction in layout-core | Replace the current width *estimate* (not renderer measurement) with measured metrics behind one seam | A custom font would otherwise break ellipsis/bubble width; the estimate is a known approximation (see BACKLOG FP3-4 note) | proposed (agent) |
| Rail position top/left/right/bottom | Full `LayoutConfig.rail_side` support incl. horizontal rails | Top/bottom currently fall back to left/right edges | proposed (agent) |
| TUI frontend | ratatui + crossterm over the same `tg-app` seam (`Worker`/`State`/`Delta`); media via kitty/sixel where supported | Only after the GUI proves the seam; no protocol duplication (reuse `TgClient`) | proposed (agent), deferred until seam proven |
| WASM plugin tiers | UI → events → actions tiers; import section as the capability declaration (what the host grants is declared, not inferred) | **Deferred** per owner direction; capability model must be designed before any loader | deferred (owner direction) |
| Flatpak packaging for Linux | Package a vendored `libtdjson.so` with the same SHA-256 pin discipline as Windows | Packaging format remains open. Any Linux release requires [graphics API selection](MVP.md#linux-graphics). | proposed (agent), stretch |
| CodeGraph trial (agent tooling) | Pre-indexed code graph MCP server for OpenCode (`github.com/colbymchenry/codegraph`, MIT, Rust kernel, local SQLite, auto-sync): callers/callees + blast radius in 1–3 calls instead of grep/read crawls. Trial discipline: install via npm (not `irm\|iex`), wire MCP with `--no-telemetry`, `codegraph init` with `vendor/` excluded, `.codegraph/` gitignored; measure on one architecture question vs grep; drop it (`codegraph uninstall`) if context footprint outweighs the win. Owner decision before any install (global binary + OpenCode config change) | proposed (agent), awaiting owner |

## Deferred experiments in risky areas (owner direction 2026-12-16)

Ideas that touch a risky zone (renderer start-up, read state, session, the
update stream) and are therefore **not** backlog order. Each one waits for the
owner, runs on its own branch and gets the owner's review of the diff before
it can land. Numbers below are measured, not estimates.

| Experiment | Touch point | Measurement | Status |
|---|---|---|---|
| Windows wgpu backend `gl` instead of the pinned `dx12` | `resolve` in [graphics.rs](../crates/tg-ui/src/graphics.rs) (renderer start-up) | release `--mock`, process start → visible window, warm: tiny-skia 433–449 ms, wgpu `gl` 663–678 ms, wgpu `vulkan` 1141–1221 ms, wgpu `dx12` 1671–1735 ms (one 2241 ms cold-ish). Evidence in [PROGRESS.md](PROGRESS.md) 2026-12-16 08:36 | deferred (owner), own branch |

The [API picker](ROADMAP.md#graphics-api-selection) lets users select
OpenGL explicitly. The experiment above concerns changing the Windows default.
Possible follow-ups: manual GPU selection on hybrid systems, frame-time and
FPS diagnostics, and an independent hardware video decoding switch.

The renderer stays a user-visible setting with both backends compiled in: the
owner keeps wgpu because tiny-skia cannot keep up while dragging over adjacent
messages (the context menu starts to go black) and lags on send, so the ~1.0 s
start-up saving is not worth it on that machine.

## Do not implement

- Delete-for-everyone checked by default: irreversible default.
- Spoofing the client platform for web apps.
- Fake or local Premium.
- Faking read/online state: ToS-sensitive.
- More accounts and raised upload speed: out of scope.

OWNER DECISION: Do not implement fake read/online state unless the owner explicitly revisits this ToS-sensitive exclusion.
