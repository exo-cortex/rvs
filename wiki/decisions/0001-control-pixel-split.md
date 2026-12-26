# 0001 · Split every effect into control (CPU) and pixels (backend)

> Status: **proposed** · 2026-12-26

## Context

We want GPU rendering, but only whole-preset GPU rendering: per-frame
CPU↔GPU framebuffer copies would cost more than they save. Legacy effects mix
EEL, beat logic, `rand()` and pixel loops in one `render()` function.

## Decision

`Effect` (in `rvs-core`) owns control: `prepare(&Config, &mut FrameCx) ->
Prepared<Frame>`. `FrameCx` has **no pixel access**. Pixel work is
`Pixels<B: Backend>`, implemented separately per backend (`Cpu`, `Gpu`). The
engine stores `Box<dyn Node<B>>` built by a generic `Slot<E, B>`.

## Consequences

* ✅ "Preset runs on GPU" = "every effect type has `Pixels<Gpu>`", checked at load.
* ✅ Control logic (EEL, beat, RNG order) exists once and is shared by both backends.
* ✅ The frame plan has no control flow, so fusion is possible.
* ✅ CPU `prepare` of frame N+1 can overlap GPU rendering of frame N.
* ⚠ Effects whose control needs pixel results must compute them on the GPU,
  or use async readback with latency (`gpu/all-or-nothing.md`).
* ⚠ Porting legacy code means separating its two halves, which is extra work
  per effect but also documents the effect.
