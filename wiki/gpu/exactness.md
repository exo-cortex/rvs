# Bit-exact GPU rendering

> Status: draft · 2026-12-26 · Applies to the `Precision::Exact` tier.

Goal: GPU output `==` CPU reference `==` vis_avs, pixel for pixel. Whether this
is a hard goal is open question 1 in ARCHITECTURE.md §14.

## Storage format

| tier | texture | math | why |
|---|---|---|---|
| Exact | `r32uint` storage textures holding packed `0x00RRGGBB` | integer WGSL (`u32` shifts, masks, saturating ops) | same bits as CPU `Px`, so legacy SWAR tricks port 1:1 |
| Fast | `rgba16float` (or `rgba8unorm`) | float | hardware sampling, blending, MSAA, HDR |

`r32uint` supports read-write storage access in core WebGPU, so a kernel can
read and write the same pixel.

## Traps, by topic

### Truncation order
Legacy code divides channels *before* summing: Blur's `DIV_n` macros, and
50/50 as `((a>>1) & 0x7f7f7f) + ((b>>1) & 0x7f7f7f)`
(`vis_avs/avs/vis_avs/blend.cpp:105-110`). So 255 ⊕ 255 = 254, not 255. vis_avs
deliberately does *not* use SSE's `_mm_avg_epu8` (which rounds up) to stay
compatible. Port the exact expression, never the "mathematical" kernel. The
Fast tier may use the correct average; the difference is a textbook
exactness-vs-speed trade-off.

### Saturation and MMX semantics
MMX `paddusb`/`psubusb` = per-channel saturating add/sub. Emulate per channel
in WGSL (`min(a+b, 255)` on extracted bytes). Check effects whose C and MMX
paths differ; the MMX path is what Windows users saw.

### Multiply
`lut_u8_multiply[256][256]` in `blend.cpp`. Upload the 64 KB table or
replicate its formula exactly.

### Bilinear filtering
AVS computes its own weights (8-bit fractions, fixed-point stepping per
effect). GPU samplers use implementation-defined sub-texel precision, so
**Exact must filter manually** (4 integer loads + integer weights). Fast uses
the hardware sampler.

### Lines and primitives
* Port `linedraw.cpp` (Bresenham-like, thick lines via `lw`) to a compute
  rasteriser: one invocation per line → pixel spans.
* Order-independent blends (Additive, Max, Min, Subtractive 1, XOR — see
  `BlendMode::is_order_independent`) → parallel with atomics.
* **Replace** ("last line wins"): two passes. Pass 1 does `atomicMax(owner[px],
  primitive_index)`; pass 2 has each primitive write its colour where it owns
  the pixel. Exact and parallel.
* 50/50, Adjustable → truly sequential: one workgroup loops over primitives in order.

### rand()
* Legacy effects (Scatter, Grain, Starfield, Moving Particle, Channel Shift
  on beat, EEL `rand()`) use the **C runtime `rand()`**. On Windows that is
  MSVC's LCG (`state·214013 + 2531011`, output bits 16..30). `LegacyRng` in
  `rvs-core` matches it (unit-tested).
* ⚠ **vis_avs on Linux uses glibc `rand()`**, a different generator, and MSVC's
  CRT keeps per-thread state, so SMP renders were already non-deterministic. To
  compare against the oracle, inject one RNG into vis_avs (a patch on its side)
  or compare only RNG-free effects.
* GPU per-pixel rand: an LCG can jump ahead. After `k` steps:
  `s_k = A^k·s + C·(A^k − 1)/(A − 1) mod 2³²`, computable by
  square-and-multiply in O(log k) per thread, or from a table of 32
  precomputed `(A^(2^i), C_i)` pairs. The control step *reserves* the `k` draws
  so later effects stay in sequence.

### Floats in control code
EEL and geometry run on the CPU in `f64`, identical to the reference.
Transpiled EEL on the GPU is `f32` (WGSL has no portable `f64`), so it is
**Fast tier only**.

### Video, text
Decoder/scaler and font rasteriser differences: visual parity only.

## Test procedure

```text
 for each effect × parameter sample × resolution {64×48, 320×240, 1920×1080}:
     scripted audio + beats + LegacyRng seed
     assert cpu_frame == gpu_exact_frame          (all frames, not just the last)
     assert psnr(cpu_frame, gpu_fast_frame) > 40 dB
```
