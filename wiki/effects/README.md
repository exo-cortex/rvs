# Effect matrix

> Status: draft · 2026-12-26 · source: vis_avs `e_*.h` headers (names, legacy ids, parameters) and render code.
> Legend: see `wiki/README.md`. "Upload/frame" = CPU→GPU data per frame on the GPU backend.

Overall: 67 effect types. Every one with pixels can be ported without a GPU→CPU
readback, except **SVP** (native Sonique DLL, dropped). Details in `gpu/all-or-nothing.md`.

## Render

| effect | key | legacy | class | GPU | exact | upload/frame | family (modern) |
|---|---|---|---|---|---|---|---|
| Simple | render/simple | 0 | R | ★★ | ~ | ≤ 576 vertices | Scope |
| Dot Plane | render/dot-plane | 1 | R | ★ | ~ | 64×64 points | Scope |
| Oscilloscope Star | render/oscilloscope-star | 2 | R | ★★ | ~ | ≤ 5×64 vertices | Scope |
| On Beat Clear | render/on-beat-clear | 5 | P | ★ | ✓ | uniform | Fill |
| Bass Spin | render/bass-spin | 7 | R | ★★ | ~ | a few triangles | Scope |
| Moving Particle | render/moving-particle | 8 | R | ★ | ✓ | uniform | Scope |
| SVP | render/svp | 10 | — | n/a | n/a | — native DLL: no-op node, doesn't block GPU | dropped |
| Rotating Stars | render/rotating-stars | 13 | R | ★★ | ~ | ≤ 2×5 lines | Scope |
| Ring | render/ring | 14 | R | ★★ | ~ | ≤ 2×80 vertices | Scope |
| Dot Grid | render/dot-grid | 17 | R→P | ★ | ✓ | uniform | Fill |
| Dot Fountain | render/dot-fountain | 19 | R | ★ | ~ | ≤ 30×256 points | Scope |
| Clear Screen | render/clear-screen | 25 | P | ★ | ✓ | uniform | Fill |
| Starfield | render/starfield | 27 | R | ★ | ~ | ≤ 4096 points | Scope |
| Text | render/text | 28 | R | ★★ | ✗ (font raster) | glyph atlas on change | Layer |
| Picture | render/picture | 34 | P | ★ | ✓ | image once | Layer |
| SuperScope | render/superscope | 36 | R | ★★★ | ~ | ≤ n vertices (EEL) | Scope |
| Timescope | render/timescope | 39 | R+H | ★ | ✓ | 1 column | Scope |
| Video | render/video | 32 | P | ★★ | ~ (decoder) | 1 decoded frame | Layer |
| Add Borders | render/add-borders | APE | P | ★ | ✓ | uniform | Fill |
| Picture II | render/picture-ii | APE | P/G | ★ | ~ (bilinear) | image once | Layer |
| Texer II | render/texer-ii | APE | R | ★★ | ~ | ≤ n sprites (EEL) | Scope |
| Triangle | render/triangle | APE | R | ★★★ | ~ | ≤ n triangles (EEL) | Scope |

## Trans

| effect | key | legacy | class | GPU | exact | upload/frame | family |
|---|---|---|---|---|---|---|---|
| Fadeout | trans/fadeout | 3 | P (LUT) | ★ | ✓ | LUT | Color |
| Blitter Feedback | trans/blitter-feedback | 4 | G | ★ | ~ | uniform | Warp |
| Blur | trans/blur | 6 | S | ★★ | ✓ | uniform | Convolve |
| Roto Blitter | trans/roto-blitter | 9 | G | ★ | ~ | uniform | Warp |
| Colorfade | trans/colorfade | 11 | P | ★ | ✓ | uniform | Color |
| Color Clip | trans/color-clip | 12 | P | ★ | ✓ | uniform | Color |
| Movement | trans/movement | 15 | G | ★★ | ✓ | table on change | Warp |
| Scatter | trans/scatter | 16 | G (rand) | ★★ | ~ (rng jump-ahead) | rng state | Warp |
| Water | trans/water | 20 | S+H | ★★ | ✓ | — | Sim |
| Brightness | trans/brightness | 22 | P | ★ | ✓ | uniform | Color |
| Interleave | trans/interleave | 23 | P | ★ | ✓ | uniform | Fill |
| Grain | trans/grain | 24 | P (rand) | ★★ | ~ | rng state | Color |
| Mirror | trans/mirror | 26 | G | ★ | ✓ | uniform | Warp |
| Bump | trans/bump | 29 | S | ★★ | ✓ | uniform (EEL) | Light |
| Mosaic | trans/mosaic | 30 | G | ★ | ✓ | uniform | Warp |
| Water Bump | trans/water-bump | 31 | S+G+H | ★★ | ~ (rand drops) | drop list | Sim |
| Dynamic Distance Modifier | trans/dynamic-distance-modifier | 35 | G | ★★ | ✓ | distance LUT (EEL) | Warp |
| Invert | trans/invert | 37 | P | ★ | ✓ | — | Color |
| Unique Tone | trans/unique-tone | 38 | P | ★ | ✓ | LUT | Color |
| Interferences | trans/interferences | 41 | G×N | ★★ | ✓ | uniform | Warp |
| Dynamic Shift | trans/dynamic-shift | 42 | G | ★ | ~ (bilinear) | uniform (EEL) | Warp |
| Dynamic Movement | trans/dynamic-movement | 43 | G | ★★★ | ~ | grid (EEL) | Warp |
| Fast Brightness | trans/fast-brightness | 44 | P (LUT) | ★ | ✓ | — | Color |
| Color Modifier | trans/color-modifier | 45 | P (LUT) | ★ | ✓ | 3×256 LUT (EEL) | Color |
| Channel Shift | trans/channel-shift | APE | P | ★ | ✓ | uniform | Color |
| Color Map | trans/color-map | APE | P (LUT) | ★ | ✓ | 256-colour map | Color |
| Color Reduction | trans/color-reduction | APE | P (LUT) | ★ | ✓ | — | Color |
| Convolution Filter | trans/convolution | APE | S | ★★ | ✓ | 7×7 kernel | Convolve |
| Multi Delay | trans/multi-delay | APE | H | ★★ | ✓ | — (VRAM!) | Store |
| Multi Filter | trans/multi-filter | APE | P / S | ★ | ✓ | — | Color |
| Multiplier | trans/multiplier | APE | P (LUT) | ★ | ✓ | — | Color |
| Normalise | trans/normalise | APE | Rd+P | ★★ | ✓ | — | Color |
| Texer | trans/texer | APE | Rd+R | ★★★ | ✓ (compaction) | image once | Scope |
| Video Delay | trans/video-delay | APE | H | ★★ | ✓ | — (VRAM!) | Store |

## Misc and Meta

| effect | key | legacy | class | GPU | exact | notes |
|---|---|---|---|---|---|---|
| Buffer Save | misc/buffer-save | 18 | H | ★ | ✓ | global buffer textures |
| Comment | misc/comment | 21 | C | — | ✓ | no-op |
| Custom BPM | misc/custom-bpm | 33 | C | — | ✓ | rewrites `FrameCx::beat` |
| Set Render Mode | misc/set-render-mode | 40 | C | — | ✓ | rewrites `RenderState` |
| AVS Trans Automation | misc/avs-trans | APE | C | — | ✓ | EEL source preprocessor |
| Framerate Limiter | misc/framerate-limiter | APE | C | — | ✓ | engine pacing |
| Global Variables | misc/global-variables | APE | C | — | ✓ | EEL + file I/O |
| Effect List | meta/effect-list | -2 | container | ★★ | ✓ | own buffers, in/out blend |
| Root | meta/root | -4 | container | ★ | ✓ | clear every frame |
| Transition | meta/transition | — | container | ★★ | ✓ | renders two presets |
| Unknown | meta/unknown | -3 | — | ★ | ✓ | passthrough, keeps raw bytes |

## Summary counts

Total: 67 effect types (incl. Root, Effect List, Transition, Unknown).

```text
primary pixel class
  P    █████████████████████ 21
  G    ██████████ 10
  S    █████ 5
  R    ███████████████ 15
  Rd   ██ 2
  H    ███ 3
  C    ██████ 6
  meta+none █████ 5   (containers, Unknown, SVP)
GPU difficulty
  ★                   █████████████████████████████████ 33
  ★★                  ███████████████████████ 23
  ★★★                 ████ 4
  none (control only) ██████ 6
  n/a                 █ 1
```

Where each effect is ported from (original 2.81 source or vis_avs): [provenance.md](provenance.md), generated by `effect-sources`.
