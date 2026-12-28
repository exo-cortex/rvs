# Trans: neighbourhood and simulation effects

> Status: draft · 2026-12-26 · Legend in `wiki/README.md`.

**S** effects read a fixed neighbourhood; some also keep state across frames
(**H**). On the GPU these are compute kernels with a workgroup tile in shared
memory (tile + halo), which is fast and exact with integer math.

---

## Blur · 6 · S · ★★ · ✓

* None / light / medium / heavy; rounding down or up. vis_avs has MMX and
  SMP paths (`e_blur.cpp`, 1127 lines). Kernels are small cross-shaped
  weightings implemented as **SWAR on packed pixels**: `DIV_2/4/8/16(x) =
  (x & MASK_SHn) >> n` divides all three channels at once, truncating each
  term *before* the sum (`vis_avs/avs/vis_avs/e_blur.cpp:44-56`). So exact
  output depends on where the truncation happens, not on a mathematical kernel.
* **GPU Exact:** replicate the shift/mask arithmetic on packed `u32` in WGSL
  (bit-identical, as shifts/ands on u32 are the same everywhere). Edge rows and
  columns have special cases in the C code, so port them literally.
* **Speed-up (Fast):** a real Gaussian or separable kernel, fused with neighbours.
* Probably the **most used** trans effect, so worth a dedicated test matrix.
* **Ported (CPU)** from the original `r_blur.cpp` (`crates/rvs-effects/src/trans/blur.rs`, weights table there):
  legacy `enabled` is the level (0 off, 1 medium, 2 light, 3 heavy, other → medium); any non-zero
  `roundmode` rounds up (vis_avs: only 1). The rounding constants (`0x05050505` …) also add to the
  unused top byte. Frames smaller than 2×2 are left alone (the original reads outside the buffer).
  The MMX interior matches the C formula except one bit leaking into the top byte **(verify with golden frames)**.
* **To revisit (Lukas, 2026-12-28):** keep this exact port as **"legacy blur"** for old presets, and
  default to a new, faster blur (SIMD on the CPU; on the GPU a different algorithm altogether).
  Open points for that pass:
  * *The rounding constant, explained:* every output colour is a sum of parts that were each rounded
    **down** (the per-byte shifts). "Round up" compensates by adding a small number to each colour,
    e.g. +5 for light blur. The original writes that as one 32-bit constant `0x05050505`, which adds 5
    to all four bytes of a pixel: blue, green, red **and** the fourth, unused byte. That fourth byte is
    invisible, so this only matters for bit-exact comparisons (and must stay in "legacy blur").
  * Whether the MMX interior really equals the C formula (golden frames).

## Convolution Filter · APE · S · ★★ · ✓

* 7×7 integer kernel, bias, scale, wrap, absolute value, "two pass" option,
  auto-scale, load/save kernel files. SIMD in vis_avs.
* **GPU:** tile with 3-px halo. Integer sum in i32, then the same clamping. Exact.
* **Speed-up:** detect separable kernels (rank 1) → 2 passes of 7 taps instead of 49.

## Water · 20 · S+H · ★★ · ✓

* `out = (left + right + up + down) / 2 − previous_frame`, per channel with
  saturation; keeps the last frame as state. SMP + MMX paths.
* **GPU:** ping-pong texture for the previous frame; 4-neighbour stencil. Exact
  with the same per-channel arithmetic (check the MMX saturation order (verify)).

## Bump · 29 · S · ★★ · ✓

* Light position from EEL (init/frame/beat: `x, y, isBeat, bi`), depth taken from
  the brightness of the current image or of a global buffer, light intensity
  from the depth gradient (neighbour differences) and the distance to the light,
  with blend modes, invert depth, on-beat depth.
* **Control:** EEL → light x/y + depth (uniforms).
* **GPU:** stencil (gradient) + pointwise lighting. Exact with integer math.

## Water Bump · 31 · S+G+H · ★★ · ~

* Height-field wave simulation (two height buffers), drops at a position
  (fixed or random) with radius; image displaced by the height gradient.
* **GPU:** sim step (stencil, ping-pong) + displacement gather. Exact except
  for the `rand()` drop positions, which control decides, so they are exact too
  if `LegacyRng` is shared correctly.

## Multi Filter "border convolution" mode

See `trans-color.md`. Small stencil, trivial.
