# Which effects are "the same effect with different parameters"?

> Status: draft · 2026-12-26 · Input for `modern/non-legacy-effects.md` and the fusion planner (PLAN.md).

Two different questions, often confused:

| | **merging** (design time) | **fusion** (run time) |
|---|---|---|
| what | one modern effect type replaces several legacy types | adjacent effects in one chain compile into one GPU kernel |
| where | `modern/` effect set, preset converter | `rvs-gpu` planner, works on legacy presets too |
| exact? | modern effects need not be legacy-exact | must preserve the chosen tier's semantics |

## Families

```text
 Color ────── Invert · Fadeout · Fast Brightness · Multiplier · Color Reduction · Brightness
 (pointwise)  Color Modifier · Unique Tone · Colorfade · Color Clip · Channel Shift
              Color Map · Multi Filter · Normalise · Grain
              ⇒ one "Color" effect = per-channel LUT  → 3×3 matrix → key-indexed gradient
                                     → conditional replace → noise → blend

 Warp ─────── Movement · Dynamic Movement · DDM · Dynamic Shift · Roto Blitter
 (gather)     Blitter Feedback · Mirror · Mosaic · Scatter · Interferences
              ⇒ one "Warp" effect = coordinate source × sampler × edge mode × blend

 Scope ────── SuperScope · Simple · Ring · Oscilloscope Star · Rotating Stars · Bass Spin
 (raster)     Dot Plane · Dot Fountain · Starfield · Moving Particle · Timescope
              Triangle · Texer II · Texer
              ⇒ one "Shape" effect = point generator (EEL or built-in) × primitive
                                     (dot, line, triangle, sprite) × instancing

 Fill ─────── Clear Screen · On Beat Clear · Add Borders · Interleave · Dot Grid
              ⇒ one "Fill/Pattern" effect = colour × mask(position, beat)

 Layer ────── Picture · Picture II · Video · Text
              ⇒ one "Layer" effect = texture source (image/video/text/camera) × fit × blend

 Convolve ─── Blur · Convolution · Multi Filter border mode
              ⇒ one "Convolve" effect = kernel (presets + custom) × passes

 Sim ──────── Water · Water Bump        (stateful PDE steps; keep separate)
 Store ────── Buffer Save · Video Delay · Multi Delay  ⇒ one "Frame Store" with ring indexing
 Light ────── Bump                       (could join Convolve as gradient + lighting)
```

## Exact merges (legacy semantics preserved)

These merges lose nothing, so a converter can rewrite legacy presets:

* **Consecutive per-channel LUT effects → one LUT.** Fadeout, Fast Brightness,
  Multiplier, Color Reduction, Invert, Color Modifier, Brightness (without
  exclusion), Multi Filter chrome modes. Composition is exact.
* **Channel Shift ∘ LUT** → LUT with permuted channels. Exact.
* **Simple, Ring, Oscilloscope Star, Rotating Stars → Superscope with fixed
  code**: exact *if* the generated vertices match bit for bit (the same float
  ops in the same order). Worth testing; useful as "show me the code" in the editor.
* **Clear Screen / On Beat Clear / Add Borders / Interleave** → one fill
  kernel with a mask. Exact.
* **Dynamic Shift, Roto Blitter, Blitter Feedback → Warp with an affine
  coordinate source**: exact only if the fixed-point stepping is reproduced per
  source type. In practice keep separate coordinate generators inside one kernel.

## Approximate merges (modern only)

* Chains of **different warps** → one composed coordinate field (one sample
  instead of N). Bilinear∘bilinear ≠ bilinear, so the image is slightly sharper
  than legacy. A big speed win for feedback-heavy presets.
* **Channel-mixing colour effects** (Colorfade, Unique Tone, Color Map) → one
  3-D LUT (e.g. 33³ with trilinear interpolation). Fast, approximate.
* **Blur ∘ Blur** → one wider Gaussian.
* **Water + Water Bump** → one wave simulation with a "render as ripple / displacement" option.

## Cheap wins inside the legacy tier

| pattern in presets | rewrite |
|---|---|
| `Brightness` with all factors 0, `Blur: None`, `Fast Brightness` disabled… | drop (identity) |
| Everything before an opaque `Clear Screen (Replace)` with no stateful nodes | drop (dead pixels) |
| Effect List: in Replace, out Replace, no clear | inline |
| 3 consecutive colour effects | one LUT kernel (and one CPU pass!) |

The LUT merge also speeds up the **CPU** backend, so it is not only a GPU optimisation.
