# Trans: pointwise colour effects

> Status: draft · 2026-12-26 · Legend in `wiki/README.md`.

All effects here are **P** (`out(x) = f(in(x), …)`). They are the easiest to
port and the best fusion material.

```text
 per-channel LUT            (exactly composable, CPU and GPU)
   Fadeout · Fast Brightness · Multiplier · Color Reduction · Invert
   Color Modifier · Brightness (without exclusion) · Multi Filter (chrome modes)
 channel-mixing             (needs all 3 channels, still pointwise)
   Colorfade · Unique Tone · Color Clip · Color Map · Channel Shift
   Brightness (with exclusion) · Normalise (after a reduction) · Grain (+noise)
```

**Key insight:** a chain of per-channel LUT effects is *one* LUT
(`lut3 ∘ lut2 ∘ lut1`, 3 × 256 bytes), which is exact on CPU and GPU. Ten
consecutive colour effects cost the same as one.

---

## Invert · 37 · ★ · ✓
`c ^ 0xffffff`. Trivial.

## Fadeout · 3 · LUT · ★ · ✓
Moves each channel towards a target colour by a fixed step per frame. Per-channel LUT.

## Fast Brightness · 44 · LUT · ★ · ✓
×2 or ×0.5 with saturation (vis_avs recently replaced the asm with intrinsics).
Check the ×0.5 rounding (shift vs average). LUT.

## Multiplier · APE · LUT · ★ · ✓
×8, ×4, ×2, ×0.5, ×0.25, ×0.125, "infinite root" (any non-zero → 255),
"infinite square" (anything < 255 → 0). Per-channel LUT.

## Color Reduction · APE · LUT · ★ · ✓
Keep 1..8 bits per channel (mask). LUT.

## Brightness · 22 · P · ★ · ✓
Per-channel factor (−4096..4096 in fixed point), blend replace/additive/50-50,
optional **exclusion**: pixels within a distance of a base colour are left
untouched. Without exclusion it is a LUT; with exclusion it is a branch on all 3 channels.

## Color Modifier · 45 · LUT (EEL) · ★ · ✓
EEL per-point code maps `red, green, blue` (0..1) → new values. vis_avs
evaluates it for 256 levels to build 3 tables (once, or every frame if
"Recompute every frame"). **Control produces 3×256 LUT → upload.** Exact.
The evaluation feeds `red = green = blue = i/255` and rounds with `+0.5`
(`vis_avs/avs/vis_avs/e_colormodifier.cpp:107-111`), so channels cannot
cross-mix: it really is three independent per-channel LUTs.

## Unique Tone · 38 · P · ★ · ✓
`depth = max(r,g,b)`, output `colour × depth / 255` (LUT on depth), blend
replace/additive/50-50, optional invert.

## Colorfade · 11 · P · ★ · ✓
Classifies each pixel by channel ordering (which is max etc.) and adds one of
three signed offsets per channel, with saturation; on-beat offsets / random.
Branchy but pure integer, so exact on GPU.

## Color Clip · 12 · P · ★ · ✓
Off / below / above / near a colour → replace by output colour. "Near" uses a
colour distance (check: squared Euclidean? (verify)).

## Channel Shift · APE · P · ★ · ✓
Permute channels (RGB, GBR, BRG, RBG, BGR, GRB), optionally random on beat
(uses `rand()` in control, which matters for exactness of the sequence).

## Color Map · APE · P (LUT) · ★ · ✓
Key = R, G, B, (R+G+B)/2, max, or (R+G+B)/3 → 256-entry colour gradient
(baked from stops) → blend (10 modes). Up to 8 maps, cycling on beat with a
cross-fade (cycle speed). Control bakes the map(s), GPU does key + lookup + blend.
Uses SIMD in vis_avs, but plain integer semantics.

## Multi Filter · APE · P / S · ★ · ✓
"Chrome", "Double/Triple Chrome" (triangle-wave LUTs), and "Infinite root
multiplier + small border convolution" (the last one has a small
neighbourhood part, so S). Toggle on beat.

## Normalise · APE · Rd+P · ★★ · ✓
Scan min/max channel value over the whole frame, then stretch to 0..255.
**GPU:** reduction pass (workgroup min/max → atomics) → stretch pass reads the
result from a storage buffer. Two dispatches, no readback. The stretch is a LUT
that the GPU builds from (min, max).

## Grain · 24 · P (rand) · ★★ · ~
Adds noise from a random table (static or changing every frame) with blend modes.
Exact requires reproducing the `rand()` sequence (see `gpu/exactness.md` §rand).
Fast tier: hash-based GPU noise.
