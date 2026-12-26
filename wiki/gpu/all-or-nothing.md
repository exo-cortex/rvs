# GPU all-or-nothing: can every preset run GPU-only?

> Status: draft · 2026-12-26 · Decision record: `decisions/0001-control-pixel-split.md`.

## The question

A preset should run entirely on the GPU or entirely on the CPU. A mixed
chain (`GPU effect → readback → CPU effect → upload → GPU effect`) stalls the
pipeline every frame and defeats the purpose. So: does any legacy effect
*need* the CPU to see pixels?

## Verdict

**No built-in effect needs a GPU→CPU readback.** Every effect splits into:

```text
 CPU control  (EEL, beat, rand, geometry, tables)   ──upload (small)──►   GPU pixels
 never reads pixels                                                    reads/writes pixels
```

The only things the CPU needs are audio, beat, time and the effect's own
state. Data that does depend on pixels (Normalise's min/max, Texer's
"first N lit pixels") is computed on the GPU and consumed there.

| effect | why it looked like it needs the CPU | GPU answer |
|---|---|---|
| SuperScope, Triangle, Texer II, DM, DDM, Bump, Dyn. Shift, Color Modifier | EEL code | EEL runs on CPU; its *outputs* (vertices, grid, LUT, uniforms) are uploaded |
| Movement (custom code) | per-pixel EEL | evaluated once per resize into a table, uploaded once |
| Movement source map | scatter writes | invert static table on CPU once → gather |
| Normalise | needs global min/max before stretching | GPU reduction → storage buffer → stretch kernel |
| Texer | scans for the first N non-black pixels in raster order | GPU stream compaction (prefix sum) → indirect draw of N sprites |
| Scatter, Grain | `rand()` per pixel, sequential | LCG jump-ahead per pixel (exact) or hash noise (Fast) |
| Picture, Video, Text | decoding / font rasterisation | CPU decodes on change (or per video frame) → upload |
| Timescope | needs persistent framebuffer | framebuffers live on the GPU anyway |
| Water, Water Bump, delays, Buffer Save | frame history | textures; ping-pong / ring buffers in VRAM |
| SVP | native DLL | unsupported everywhere → no-op node, does not block GPU |

## Rules that make it hold

1. `Effect::prepare` receives `FrameCx`, which has **no framebuffer access**.
   This is enforced by types, not by convention.
2. Per-frame **uploads are fine** (they're asynchronous and small). Budget per
   frame on the GPU backend, typical preset: < 100 KB. Worst cases: full-res
   DM grid (w×h×12 B), video frames.
3. **Readbacks are only allowed outside rendering** (screenshots, tests,
   `RenderStill`).
4. A preset runs on the GPU iff every node's effect type has `Pixels<Gpu>`
   (`Registry::<Gpu>::supports`). Decided at load time, with an
   `Event::BackendChanged { reason }` telling the user which effect blocks it.

## Hard cases (cost, not feasibility)

| case | issue | plan |
|---|---|---|
| Superscope/Triangle with 50/50 or Adjustable blend and overlapping primitives | order-dependent | serial draw loop in one workgroup (Exact) / ignore order (Fast) |
| DM with a huge grid | per-pixel EEL on the CPU | purity analysis → transpile to WGSL (Fast) |
| Video Delay / Multi Delay at 4K | VRAM (GBs) | cap + warn (Exact), half-res/compressed (Fast) |
| Transition | two presets render at once | expected, 2× cost during the transition |
| Text | font rasterisation differs per platform | visual parity only |

## Future effects that *want* pixel data on the CPU

E.g. "average brightness drives EEL". Options, in order of preference:

1. Do it on the GPU (reduction → uniform for later kernels).
2. **Asynchronous readback with ≥ 1 frame latency** feeding *control* only
   (non-blocking, so it doesn't stall). Allowed for modern effects, marked as
   such.
3. No `Pixels<Gpu>` impl: the preset falls back to the CPU.
