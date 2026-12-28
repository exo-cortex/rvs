# Misc, containers and frame history

> Status: draft · 2026-12-28 · Legend in `wiki/README.md`. Effect List, Root, Custom BPM, Set Render Mode and Comment are ported (CPU, `crates/rvs-effects`, `crates/rvs-engine/src/cpu.rs`).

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

### Ported: behaviour verified in the vis_avs source

| finding | source |
|---|---|
| Disabled list: children don't run, own framebuffer freed (re-enabled → starts black) | `e_effectlist.cpp:254` |
| Input = output = Replace: children run on the parent's buffers, no own buffer; the clear check in that branch can never fire (`input != Replace` inside `input == Replace`) | `e_effectlist.cpp:150` |
| On-beat frames count down every frame the list runs, may go negative, and enable a disabled list | `:117` |
| Beat changes (Custom BPM) and `g_line_blend_mode` (Set Render Mode) are local to one list run; each list, the root included, resets the render mode to 0 for its children | `:165`, `:367` |
| Resize: new buffer black, or nearest-neighbour resample of the old one if the list doesn't clear (`config_reuseonresize`, default on) | `:269` |
| List blends (original, MMX): multiply `(a·b)>>8`, adjustable `(src·v + dst·(255−v))>>8` (v = 0 darkens slightly, not Ignore), 50/50 and Additive skip the last `n % 4` pixels, Multiply/Adjustable the last `n % 2`. Line blends (`BLEND_LINE`: lines, Clear Screen "Default") use a float table `(a/255.0)·b` and weight the *existing* pixel by `v` | `r_defs.h`, `r_list.cpp:576` |
| Every Other Line copies rows 0, 2, 4, …; Every Other Pixel is a checkerboard (`(y & 1) + 2k`). vis_avs breaks both (copies every row; drifting pattern) | `r_list.cpp:617` |
| Buffer blend: the saved buffer index is 0-based (combo box index); vis_avs subtracts 1 again, so its default never blends | `r_list.cpp:1149` |
| Not on `main`: the 2.8+ list code (EEL); decoded and kept | PLAN.md "EEL" |

**rvs follows the original AVS 2.81 here, not vis_avs** (original sources:
vis_avs' first commit, `avs/vis_avs/r_list.cpp`, `r_clear.cpp`):

| | original AVS (rvs) | vis_avs today |
|---|---|---|
| disabled effect inside a list | skipped: every effect checks its own flag (`r_clear.cpp:115`) | still runs: 64 of 68 effects don't check `enabled` |
| root | a list with `isroot`: clear, render mode reset, beat flags propagate | `E_Root`: skips disabled children, ignores beat flags, no render-mode reset |
| disabled list with on-beat at the root | runs on beats | never runs |

Golden frames from vis_avs will differ for presets that hit these cases;
worth reporting upstream.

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
