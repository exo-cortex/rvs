# Render effects

> Status: draft · 2026-12-26 · per-effect porting notes. Legend in `wiki/README.md`.

Common to all line/dot renderers:

* They draw with the **global line blend mode** and **line width** from
  *Set Render Mode* (`g_line_blend_mode` in vis_avs, `RenderState` in rvs).
* Geometry is computed on the CPU (control step) and is tiny (hundreds to a few
  thousand vertices), so uploading it each frame is free.
* The hard part is **rasterisation exactness**: AVS' own `line()`
  (`vis_avs/avs/vis_avs/linedraw.cpp`) with thickness, and the order
  dependence of some blend modes. See `gpu/exactness.md` §Lines.
* Shared GPU building block: **one compute rasteriser** for points, lines and
  thick lines that emulates `linedraw.cpp`, plus the "index-max then write"
  trick for order-dependent Replace. All scope-like effects reuse it.

---

## SuperScope · `render/superscope` · 36 · R · ★★★ · exact ~

* **Does:** EEL code generates `n` points per frame (`x, y` in −1..1, colour,
  `linesize`, `skip`, `drawmode`), drawn as dots or connected lines. Audio
  input is `v` (waveform or spectrum sample at `i`).
* **Control:** init/frame/beat once, then **per point sequentially**. Point
  code often carries state between points (`fv = fv + …`, `lx = x`), so
  evaluation is inherently serial → CPU (interpreter, later JIT). Colour cycling
  through up to 16 colours.
* **GPU:** upload vertex array (pos, colour, size, skip) and rasterise.
* **Exactness traps:** line algorithm, thick lines, per-point `linesize`; draw
  order for 50/50 and Adjustable blending (serial fallback in one workgroup).
* **Speed-ups:** EEL purity analysis: if per-point code carries no state,
  transpile it to WGSL and evaluate all points in parallel on the GPU (Fast
  tier, f32). Typical scopes with `n` ≤ 1000 do not need it, but 100k-point
  scopes would.

## Simple · `render/simple` · 0 · R · ★★ · exact ~

* **Does:** classic spectrum/oscilloscope: lines, solid (filled bars), or dots;
  position top/bottom/centre; left/right/centre channel; colour cycling.
* **Control:** builds ≤ 576 vertices from `LegacyVisData`.
* **GPU:** shared rasteriser. "Solid" = vertical spans, trivially parallel.
* **Modern:** a Superscope preset with fixed code (see `fusion/effect-merging.md`).

## Dot Plane · `render/dot-plane` · 1 · R · ★ · exact ~

* **Does:** 64×64 height field of spectrum history, rotated in 3D, drawn as dots with colour by height.
* **Control:** keeps the history table, projects points (float math; replicate
  the C order of operations for exactness).
* **GPU:** points. Projection could move to the GPU (Fast).

## Oscilloscope Star · `render/oscilloscope-star` · 2 · R · ★★ · exact ~

* **Does:** 5 rotating arms drawn from the waveform. Lines.
* **Control/GPU:** as Simple.

## Rotating Stars · `render/rotating-stars` · 13 · R · ★★ · exact ~

* Two 5-pointed stars whose size follows the spectrum. Lines. As Simple.

## Ring · `render/ring` · 14 · R · ★★ · exact ~

* Circle modulated by waveform/spectrum, ~80 segments. Lines. As Simple.

## Bass Spin · `render/bass-spin` · 7 · R · ★★ · exact ~

* **Does:** two spinning shapes (left/right channel), outline or **filled
  triangles**, speed from bass.
* **GPU:** filled triangles need AVS' own triangle fill rules for Exact
  (compute rasteriser); Fast uses hardware triangles.

## Moving Particle · `render/moving-particle` · 8 · R · ★ · exact ✓

* A filled circle moving on a spring towards beat-driven targets; size can jump on beat.
* **Control:** physics state, `rand()` for new targets (legacy RNG sequence matters).
* **GPU:** one circle → pointwise inside-test shader, exact.

## Dot Grid · `render/dot-grid` · 17 · R→P · ★ · exact ✓

* **Does:** regular grid of dots, scrolling with speed x/y, colour cycling.
* **GPU:** **better as a pointwise shader** (`(x + offset) % spacing == 0`)
  than as millions of points at small spacing. Exact, since it is integer.

## Dot Fountain · `render/dot-fountain` · 19 · R · ★ · exact ~

* 3D particle fountain driven by spectrum. CPU simulates and projects, GPU draws points.

## Starfield · `render/starfield` · 27 · R · ★ · exact ~

* Up to 4096 stars, z-speed with on-beat boost, brightness by depth. `rand()` respawns.
* CPU updates, GPU draws points.

## Clear Screen · `render/clear-screen` · 25 · P · ★ · exact ✓

* Fill with colour using blend mode; "only first" = only on the first frame.
* A fusion barrier for everything *before* it (dead-pixel elimination when blend = Replace).

## On Beat Clear · `render/on-beat-clear` · 5 · P · ★ · exact ✓

* Clear on every Nth beat; otherwise `Prepared::Passthrough`.

## Add Borders · `render/add-borders` · APE · P · ★ · exact ✓

* Coloured frame of N pixels. Pointwise by position.

## Picture · `render/picture` · 34 · P · ★ · exact ✓

* Image stretched/fitted, blended (replace, additive, 50/50, on-beat additive).
* **Control:** decode once (CPU), resample to screen size **on the CPU** in
  the legacy way, upload once per resize. Exact for free.

## Picture II · `render/picture-ii` · APE · P/G · ★ · exact ~

* Picture with more blend modes, separate on-beat settings, bilinear option.
* Exact needs the effect's own bilinear (manual in shader).

## Video · `render/video` · 32 · P · ★★ · exact ~

* Video file (vis_avs: FFmpeg) blended with options. Decode on the CPU (or HW
  decode later), upload one frame per frame. Exactness depends on the decoder and
  scaler (5 resampling modes), so match vis_avs' libav settings.

## Text · `render/text` · 28 · R · ★★ · exact ✗

* Text with font, outline/shadow, position, on-beat word cycling.
* Legacy uses Win32 GDI. Cross-platform exactness is unrealistic. Rasterise
  glyphs on the CPU (`cosmic-text`/`fontdue`) when the text changes, upload an
  atlas, blit on the GPU. **Visual parity, not bit parity.**

## Timescope · `render/timescope` · 39 · R+H · ★ · exact ✓

* Each frame draws one vertical column of the spectrum at a moving x. Relies
  on the framebuffer persisting. Upload 1 column, write it. Trivial.

## Texer II · `render/texer-ii` · APE · R · ★★ · exact ~

* EEL places `n` sprites (an image, optionally resized/colourised/wrapped) per
  point, like Superscope with sprites. Uses SSE paths in vis_avs.
* **GPU:** instanced quads. Exact needs replicated sprite scaling/rounding;
  colourise = multiply. Blend through the line blend mode.

## Triangle · `render/triangle` · APE · R · ★★★ · exact ~

* EEL code per triangle (3 vertices + colour), filled. Serial EEL as in Superscope.
* **GPU:** exact fill rules plus order dependence → compute rasteriser; Fast uses hardware.
* (verify) whether it has a depth buffer / z-ordering option.

## SVP · `render/svp` · 10 · — · ✗

* Loads a **Sonique visualization plugin DLL**. Not portable, not safe.
  rvs keeps the node (round-trips the bytes) and renders nothing; the preset
  stays GPU-capable. Document as "unsupported" in the UI.
