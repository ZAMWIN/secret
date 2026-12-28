# ADR 0011 — renderer backend default (tiny-skia)

Status: accepted by owner direction, 2026-12-11 (measurements below).

Addendum (2026-12-28): [selectable wgpu API on Windows and Linux](../ROADMAP.md#graphics-api-selection).
The defaults below still apply.

## Context

Release GUI memory measured 2026-12-11 on the owner's machine
(Working Set via `Get-Process`; the `Working Set - Private`
performance counter is unavailable in this environment — no Process
counter set exists):

| Scenario | Working Set | Private (commit) |
| --- | --- | --- |
| mock, wgpu default (Vulkan) | 197 MB | 247 MB |
| mock, wgpu DX12 (`WGPU_BACKEND=dx12`) | 132 MB | 177 MB |
| mock, wgpu Vulkan | 181 MB | 236 MB |
| mock, tiny-skia | 33 MB | 16 MB |
| real TDLib, wgpu default | 280 MB | 310 MB |
| real TDLib, wgpu DX12 | 220 MB | 235 MB |
| real TDLib, tiny-skia | 110 MB | 66 MB |
| real grammers, wgpu default | 253 MB | 303 MB |

The data model is not the cause (headless `--mem-report` workload is
14.5 MiB) and neither adapter is (TDLib vs grammers delta ≈ 7 MB
Private). The wgpu stack costs ~230 MB Private on this machine's old
Intel driver; DX12 mitigates but real-world DX12 (220 MB WS) still
exceeds the ≤150 MB rule for keeping wgpu as default.

## Decision

- Default renderer is **tiny-skia** (`RendererPref::Auto` resolves to
  it). wgpu remains available via the preference or `ICED_BACKEND=wgpu`.
- Precedence: explicit `ICED_BACKEND` env > persisted preference >
  default. An explicit renderer list bypasses saved graphics preferences.
  For saved wgpu, `WGPU_BACKEND` takes precedence over the saved API.
  API Auto uses `dx12` on Windows and wgpu selection on Linux.
- Iced tries the saved wgpu choice followed by tiny-skia on initialization
  error. A saved DX12 choice on Linux goes directly to tiny-skia unless an
  environment override applies. The active compositor is reported after window creation.

## Consequences

- CPU rendering cost must be validated by the owner at their display
  scale: feed scroll smoothness with images and lightbox zoom at
  400% are Manual-pending (PROGRESS.md).
- Removing the `wgpu` feature entirely (build-time win) is a separate
  decision; the preference keeps both compiled in for now.
- Memory budget: ≤200 MB Private after scrolling remains the proposed
  ADR 0010 gate criterion; tiny-skia real idle is 66 MB Private /
  110 MB WS, so the gate becomes reachable. After-scroll sample is
  still outstanding.
