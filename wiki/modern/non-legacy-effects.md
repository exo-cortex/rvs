# Modern (non-legacy) effects

> Status: draft · 2026-12-26 · Ideas for a future effect set that does not need to match legacy pixels.

Principle: **legacy presets stay legacy** (exact, original effects). A modern
preset (versioned JSON) may use these instead. A converter can offer to rewrite
legacy presets when the rewrite is exact (`fusion/effect-merging.md` §Exact
merges) or, with a warning, when it is approximate.

## Proposed modern effects

| modern effect | replaces | what gets faster / better | trade-off |
|---|---|---|---|
| **Color** | 15 pointwise colour effects | one kernel, LUT + matrix + gradient + blend; HDR-ready | not bit-exact for channel-mixing parts |
| **Warp** | 10 gather effects | composable coordinate fields, one sample per chain; EEL per pixel on the GPU (transpiled) | bilinear composition differs from legacy |
| **Shape** | 14 render effects | GPU-generated geometry, instancing, 100k+ points, anti-aliased lines, real thick lines | different raster rules than `linedraw.cpp` |
| **Layer** | Picture, Picture II, Video, Text | hardware video decode, camera input, proper text shaping | no GDI look |
| **Convolve** | Blur, Convolution | separable/Gaussian/bilateral, any radius | different rounding |
| **Frame Store** | Buffer Save, Video Delay, Multi Delay | named buffers, ring buffers, half-res storage | VRAM policy needed |
| **Feedback** | Movement + Blur + Fadeout combos ("trails") | one fused feedback loop with decay | — |
| **Sim** | Water, Water Bump | float height fields, better stability | — |

## Cross-cutting upgrades for modern presets

* **Float pipeline** (`rgba16float`): no banding in long feedback chains, HDR output.
* **Resolution independence**: effects work in normalised coordinates;
  internal render scale (e.g. render at 0.5×, upscale) as a global knob.
* **Per-effect blend mode** everywhere instead of the global Set Render Mode.
* **Multiple audio inputs and FFT sizes** (PLAN.md §inputs), **modulation
  sources** (MIDI, OSC, LFOs) bindable to any parameter.
* **Time-based instead of frame-based** animation (legacy logic is frame-rate dependent).

## Open questions

* How do modern presets coexist in the editor (separate menu group "Modern", or a toggle)?
* Should EEL get a "modern" dialect (types, functions per input) or stay EEL2?
