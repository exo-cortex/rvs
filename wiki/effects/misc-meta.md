# Misc, containers and frame history

> Status: draft · 2026-12-26 · Legend in `wiki/README.md`.

---

## Effect List · meta · container · ★★ · ✓

The heart of preset structure.

```text
 parent fb ──input blend──► list fb ──[children…]──► list fb ──output blend──► parent fb
               (14 modes)     │  (clear every frame?)                (14 modes)
                              └─ persists across frames if not cleared and input = Ignore
```

* Blend modes: Ignore, Replace, 50/50, Maximum, Additive, Subtractive 1/2,
  Every other line/pixel, XOR, Adjustable, Multiply, Buffer (+invert), Minimum.
* "Enabled on beat for N frames"; **eval override** (EEL init/frame code can set
  `enabled`, `clear`, `beat`, `alphain`, `alphaout`, `w`, `h`).
* **Control:** beat/frames counters, EEL, decides whether children run (all in `prepare`).
* **GPU:** each list owns a framebuffer pair; input/output blend = pointwise
  kernels (fusable into neighbours). A list with input Replace + output Replace
  + no clear is **transparent** and is flattened by the planner.
* Lists can nest arbitrarily, so the frame plan is a tree.

## Root · meta · ★ · ✓

Top-level list; "clear every frame"; preset metadata (name, authors,
predecessors in vis_avs JSON).

## Transition · meta · ★★ · ✓

Blends from the old to the new preset over N ms with one of ~15 transition
effects (cross-dissolve, push, wipes, …). Optionally keeps rendering the old
preset and pre-inits the new one (`c_transition.h`). On the GPU it is two
frame plans plus one pointwise or gather composite. This is the seed of VJ "decks"
(PLAN.md P8).

## Buffer Save · 18 · H · ★ · ✓

Save/restore/alternate between the current fb and one of 8 global buffers,
with 12 blend modes; "nudge parity" action. GPU: global buffers are textures,
so this is a blit with blend. These create **cross edges** in the frame graph.

## Video Delay · APE · H · ★★ · ✓

Outputs the frame from N frames (or N beats) ago; ring buffer of frames.
**VRAM warning:** 4K × 4 B × 400 frames ≈ 13 GB. Exact tier must cap and
warn. Fast tier could store at lower resolution or compressed (BC7 / half res).

## Multi Delay · APE · H · ★★ · ✓

Six **global** delay buffers shared by all Multi Delay instances in a preset
(delay in frames or beats, per buffer). Each instance is "Input" (write into
buffer k) or "Output" (read from buffer k). Same VRAM concern as Video Delay.

## Custom BPM · 33 · C

Rewrites the beat for all following effects: fixed BPM, skip N beats, invert,
skip first N. Control only (`FrameCx::beat`).

## Set Render Mode · 40 · C

Sets the line blend mode (incl. adjustable alpha) and line width for all
following renderers. Control only (`FrameCx::render`).

## Global Variables · APE · C

EEL code with load timing (none/once/code control/every frame), reads and
writes `reg`/`gmegabuf` ranges from/to files. Control only. File I/O is a
security surface: restrict paths to the preset directory.

## AVS Trans Automation · APE · C

Preprocesses EEL source in the whole preset (C-like syntax → EEL), optionally
reading comment codes. Compile-time only, so it runs in `rvs-eel` before parsing.

## Framerate Limiter · APE · C

Limits FPS. Becomes an engine pacing hint (`Command::SetFpsLimit`), with no pixel work.

## Comment · 21 · C

No-op; keeps its text.

## Unknown · meta

Any effect id we don't know (e.g. third-party APEs): passthrough, raw config
bytes kept for lossless save. Does not block the GPU backend.
