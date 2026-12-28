# Trans: coordinate-remapping effects (the "Warp" family)

> Status: draft · 2026-12-26 · Legend in `wiki/README.md`.

All are **G**: `out(x) = blend(in(g(x)), prev(x))`, with nearest or bilinear
sampling and wrap or clamp. They differ only in *how `g` is produced*:

```text
 g(x) source                          effect
 ─────────────────────────────────    ─────────────────────────
 static table (EEL once / builtin)    Movement
 EEL on a coarse grid, interpolated   Dynamic Movement
 EEL on distance → radial LUT         Dynamic Distance Modifier
 EEL per frame → constant offset      Dynamic Shift
 affine (rotate + zoom)               Roto Blitter, Blitter Feedback (zoom only)
 piecewise reflection                 Mirror
 quantisation to blocks               Mosaic
 random jitter (rand per pixel)       Scatter
 N shifted copies, summed             Interferences
```

So on the GPU one **generic warp kernel** (coordinate source × sampler × wrap
× blend) covers the family. This is also the basis of the modern "Warp" effect
(`modern/non-legacy-effects.md`).

---

## Movement · 15 · G · ★★ · ✓

* **Does:** classic "Trans / Movement": 23 built-in transforms (zoom, swirl,
  tunnel, …) or custom EEL code (polar or rectangular), evaluated **once per
  resolution/parameter change** into a per-pixel offset table; then each frame
  `out = in[table[i]]` with optional bilinear (sub-pixel weights stored in the
  table's high bits), wrap, blend mode.
* **Control:** build the table when config/size changes. EEL runs per pixel
  then, but only once.
* **GPU:** upload the table once (u32 per pixel, same encoding), gather per frame. Exact.
* **"Source map" mode** is a **scatter**: `dest[table[i]] = max(dest, src[i])`
  (see `e_movement.cpp:453`). On the GPU either use per-channel `atomicMax`, or
  better: the table is static, so **invert it on the CPU once** into a gather
  list (for each destination, the sources that hit it). Exact, no atomics.
  "On-beat toggle source map" flips between two precomputed tables.

## Dynamic Movement · 43 · G · ★★★ · ~

* **Does:** EEL per-point code evaluated on a `grid_w × grid_h` grid
  every frame (polar `d, r` or rectangular `x, y`), displacement interpolated
  between grid points per pixel; bilinear, wrap, blend, `alpha` per point,
  source = framebuffer or one of the 8 global buffers.
* **Control:** EEL over the grid (serial: point code can carry state). Typical
  grids are small (e.g. 32×24).
* **GPU:** upload grid (`x, y, alpha` per point), interpolate + gather per pixel.
* **Exactness traps:** vis_avs' grid interpolation is fixed-point with specific
  rounding (and SSE paths). Replicate the integer stepping exactly in WGSL.
* **Hard case:** grid size is unbounded (`INT64_MAX`). A full-resolution grid
  means per-pixel EEL on the CPU each frame, plus an upload of w×h×12 bytes.
  Still no readback, but slow. Speed-up: if the point code is **pure** (no
  carried state, `rvs-eel` purity analysis), transpile it to WGSL and evaluate
  per pixel on the GPU (Fast tier, f32).

## Dynamic Distance Modifier · 35 · G · ★★ · ✓

* EEL maps distance from centre `d` → new `d`. Evaluated per distinct distance
  (a 1-D LUT of length ≈ half the diagonal), then a radial gather. Upload the LUT.

## Dynamic Shift · 42 · G · ★ · ~

* EEL per frame sets `x, y` → translate the whole image (bilinear optional),
  blend. One uniform. Exact needs AVS' sub-pixel weight computation.

## Roto Blitter · 9 · G · ★ · ~

* Rotate + zoom around the centre, on-beat reverse and zoom, bilinear, blend.
  Fixed-point affine stepping in vis_avs; replicate it for Exact.

## Blitter Feedback · 4 · G · ★ · ~

* Zoom in/out (scale around the centre), on-beat zoom, blend, bilinear. Uses
  SIMD in vis_avs; replicate the integer semantics.

## Mirror · 26 · G · ★ · ✓

* Copy one half onto the other (top↔bottom, left↔right, combinations), on-beat
  random with smooth transition duration. Pure index math.
* **Ported (CPU), simple version** from the original `r_mirror.cpp`
  (`crates/rvs-effects/src/trans/mirror.rs`): four directions in the original
  order, on-beat random subset (`rand() % 16 & enabled`, MSVC rand), smooth
  16-step fades with the original 4-bit `BLEND_ADAPT`, "transition duration" frames
  per step (0 treated as 1; the original divides by zero).
* **Differences** (also in `wiki/legacy/deviations.md`): the original keeps the fade state
  in C `static`s shared by *all* Mirror effects (two Mirrors interfere); with an odd
  width its row pointer drifts one pixel per row (image skews).

## Mosaic · 30 · G · ★ · ✓

* Blocks of `size`: samples one source pixel per block using 16.16 fixed-point
  stepping (`e_mosaic.cpp`), blend replace/additive/50-50, on-beat size change.
  Replicate the stepping, exact.

## Scatter · 16 · G (rand) · ★★ · ~

* Each pixel (except 4 rows top/bottom) takes a random neighbour from an 8×8
  window: `fbout = fb[fudgetable[rand() & 511]]` in raster order.
* **Exactness:** needs the exact `rand()` sequence *per pixel in raster order*.
  An LCG can jump ahead: state after *k* steps = `A_k·s + C_k (mod 2³²)`, so
  each GPU thread computes its own state from the frame's start state in
  O(log k), or from a small table of precomputed jumps. The control step
  reserves `w·(h−8)` draws from `LegacyRng` so later effects see the right
  sequence. See `gpu/exactness.md` §rand.
* Fast tier: hash noise.

## Interferences · 41 · G×N · ★★ · ✓

* N layers (≤ 8) of the image shifted on a rotating circle (distance,
  rotation, alpha, on-beat values), summed; "separate RGB" uses one channel per
  layer. N fetches per pixel, integer weights. Exact.
