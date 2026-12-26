# rvs — Plan

> Draft 2026-12-26. Phases are ordered by dependency, not by calendar.

```text
 P0 foundation ─► P1 CPU core ─► P2 engine+control ─► P3 all effects (CPU) ─► P4 GPU Exact ─► P5 fusion + GPU Fast
      │                               │                                                        │
                                       └─────────────► P6 rvs-mcp (preset authoring) ◄──────────┘
                                                                     P7 modern effects ◄────────┤
                                                       (much later)  P8 VJ mode: decks + mixer ◄┘
                                                                     P9 controller bridges
```

## Phases

| phase | goal | done when |
|---|---|---|
| **P0** foundation | workspace, core traits, protocol types, wiki analysis | ✅ skeleton builds; this doc + `wiki/` reviewed by both of you |
| **P1** CPU core | preset JSON + legacy `.avs` reader; EEL interpreter; Effect List; the ~12 most-used effects; `rvs-oracle` golden frames | 20 reference presets bit-exact vs vis_avs, rendered headless to PNG |
| **P2** engine + control | `Engine::apply`, undo/redo, events; socket transport; windowed player; schema-generated egui editor | edit a preset live from the editor *and* from a socket client at the same time |
| **P3** all effects (CPU) | remaining legacy effects; `rayon` rows; Cranelift EEL JIT | ≥ 99 % of a preset corpus loads; perf ≥ vis_avs |
| **P4** GPU Exact | `Pixels<Gpu>` for every effect, integer WGSL, `Backend::Auto` | every effect bit-exact on GPU; whole presets run GPU-only |
| **P5** fusion + Fast | `FramePlan` optimiser, WGSL codegen, async pipeline cache, float tier | measurable speed-up on heavy presets at 4K |
| **P6** rvs-mcp | tools from protocol, `render_still` | an agent builds a preset from a text description and iterates on screenshots |
| **P7** modern effects | merged effect families (`wiki/modern/`) | modern versions of the color/warp/scope families |
| P8 VJ mode *(later)* | several presets at once ("decks"), mixer with per-deck colour filters + crossfade/blend, hot-slotting a new preset while others run | a live set: load deck B while A plays, fade A→B from a controller |
| P9 controllers *(much later)* | bridges for MIDI controllers, SpaceMouse, Steam controller/gamepads, OSC → protocol commands | a hardware knob moves a parameter or a mixer fader |

**Prioritise by data:** in P1, write a small tool that counts effect usage over
a preset corpus (vis_avs `presets/` and Visbot packs). Port in order of usage
×  difficulty (see `wiki/effects/README.md`).

---

## Research: fusing effects on the GPU

### Is it "kernel fusion"? — Yes, almost exactly.

A legacy chain is a sequence of full-framebuffer passes:

```text
 fb ─► [Blur] ─► fb ─► [Color Modifier] ─► fb ─► [Movement] ─► fb ─► [Fadeout] ─► fb
        read+write      read+write             read+write           read+write
```

At 4K (3840×2160×4 B ≈ 33 MB) a 30-effect preset at 60 fps moves about
30 × 66 MB × 60 ≈ **120 GB/s**. That is memory-bandwidth bound, the classic
case for kernel fusion as in ML frameworks: fuse operations so intermediate
images stay in registers instead of going through VRAM.

### Classify every pixel stage

| class | definition | legacy examples |
|---|---|---|
| **P** pointwise | `out(x) = f(in(x), x, uniforms)` | Invert, Brightness, Fadeout, Color Modifier, Color Clip, Unique Tone, Channel Shift, Multiplier, Color Reduction, Clear Screen, Interleave, Grain, Add Borders, Colorfade, Color Map |
| **G** gather | `out(x) = in(g(x))`, one (or 4 = bilinear) fetch | Movement, Dynamic Movement, DDM, Dynamic Shift, Roto Blitter, Blitter Feedback, Mirror, Mosaic, Scatter |
| **S** stencil | fixed neighbourhood | Blur, Convolution, Bump, Water (+ prev frame), Water Bump |
| **R** raster | draws primitives | Superscope, Simple, Dots, Ring, Stars, Triangle, Texer II, Picture, Text |
| **Rd** reduce | needs a global result first | Normalise (min/max), Texer (first N lit pixels) |
| **H** history | reads older frames / buffers | Video Delay, Multi Delay, Buffer Save, Water, Water Bump |

### Fusion rules

```text
 P ∘ P          → one kernel                               exact
 P after  G/S   → epilogue of the G/S kernel                exact
 P before G     → prologue on the fetched value: f(in(g(x)))  exact (P is per-pixel)
 P before S     → prologue on every neighbour fetch        exact, k× ALU, saves bandwidth
 G ∘ G          → compose coordinates g1(g2(x))            exact only for nearest + no clamp/wrap
                                                            differences; bilinear∘bilinear ≈ (Fast only)
 S ∘ S          → barrier (or tiled shared-memory with halo — later, maybe)
 R              → barrier; or raster into a layer, composite in the next P kernel
 Rd             → split: reduce kernel → uniform → P kernel (2 dispatches, still no readback)
 blend modes    → binary P op (result, previous) — fuses as epilogue
```

Example:

```text
 before: [Fadeout]→[Blur]→[Color Mod]→[Movement]→[Invert]          5 passes
 after:  [Blur with Fadeout prologue] → [Movement with ColorMod prologue + Invert epilogue]   2 passes
```

### Graph passes before codegen (compiler-style)

```text
 FramePlan
   │ 1 drop Passthrough / disabled nodes
   │ 2 identity elimination      (Brightness 0/0/0, Blur "None", Fast Brightness ×1, …)
   │ 3 dead-pixel elimination    (everything before a full-screen Replace-clear is dead —
   │                               unless the node has state: Water, Video Delay, Buffer Save)
   │ 4 flatten transparent lists (input Replace, output Replace, no clear → inline)
   │ 5 LUT merging               (per-channel 256-entry LUT effects compose exactly)
   │ 6 group into fusion regions (rules above)
   ▼
 Kernel graph ─► WGSL ─► pipelines
```

Effect lists make this a **tree**, and Buffer Save/Restore plus DM's
"source buffer" add cross edges, so in general it is a **DAG**. Fusion only
happens inside linear segments. List boundaries and buffer accesses are
explicit edges. The list's output blend becomes an epilogue of the list's last
kernel when the parent's framebuffer is still available.

### Can it run live? Yes, with async compilation

```text
 plan shape changes (effect added, on-beat enable flips, blend mode edited)
        │
        ├─► immediately: run the per-effect pipelines (always precompiled, unfused)
        └─► worker thread: codegen WGSL → device.create_shader_module (naga validates)
                           → create_compute_pipeline → swap in when ready
 cache key = hash(op classes + static params: blend modes, wrap, bilinear, precision)
 dynamic values (EEL results, beat-driven numbers) are uniforms → shape stays stable
```

* wgpu compiles WGSL at runtime: `create_shader_module` takes a string, naga
  parses and validates it and translates to SPIR-V/MSL/HLSL, then the driver
  compiles. Expect milliseconds, sometimes ~100 ms on DX12, hence async.
* `wgpu::PipelineCache` (Vulkan) persists driver binaries across runs.
* Pre-warm: compile both variants for nodes that toggle on beat.

### What to borrow from burn

Burn's `burn-fusion` + `burn-cubecl-fusion` (wgpu backend) works like this:

| burn | rvs analogue |
|---|---|
| tensor ops are recorded lazily into a stream instead of executed | `FramePlan` is built by `prepare`, executed after |
| *optimization builders* watch the stream and keep accepting ops while they can fuse; they report open/closed | fusion regions grown greedily with the rules above |
| element-wise fused, plus fuse-on-read / fuse-on-write into matmul & reduce | P fused into G/S prologues/epilogues |
| fused kernel generated by CubeCL JIT, cached by trace shape | WGSL codegen cached by plan shape |
| CubeCL: kernels written in Rust (`#[cube]`), compiled to WGSL/SPIR-V/CUDA | option: write effect kernels once in Rust instead of hand WGSL |

Recommendation: **borrow the architecture, not the dependency, at first.**
Hand-written WGSL fragments per effect with one calling convention
(`fn fx_<name>(c: vec4<u32>, p: vec2<i32>, u: Uniforms) -> vec4<u32>`) are
enough for P/G fusion, and a small codegen concatenates them. Evaluate CubeCL
in P5 as a way to share one kernel source between CPU and GPU.

### Open experiments

1. Bandwidth model vs reality: measure per-effect GPU time with timestamp queries.
2. Do the WGSL fragments for Exact (integer) and Fast (float) share enough code
   to keep them in one source with `override` constants?
3. A tiled S∘S fusion prototype (Blur→Blur) to see if it is worth the complexity.

---

## Later: VJ mode (decks + mixer)

```text
 deck A: preset "groove"   ──► texture A ─► [colour filter A] ─┐
 deck B: preset "fireworks"──► texture B ─► [colour filter B] ─┼─► mixer ─► output(s)
 deck C: loading… (pre-init, │                                  │   crossfade, blend mode,
         compiling pipelines)└─ joins when warm ────────────────┘   per-deck opacity, A/B bus
```

* **Decks** = independent preset instances inside one engine, sharing the
  wgpu device, the audio inputs and the pipeline cache. Commands gain an
  optional `deck` field. Mixer settings are part of a *set*, not of any preset.
* **Hot-slotting**: a new deck loads, runs AVS "pre-init" frames and compiles
  its pipelines *before* it becomes visible, so a running set never stutters.
  Legacy Transition (`misc-meta.md`) is the 2-deck special case.
* **Mixer controls**: per deck a colour filter (it reuses the Color family:
  brightness/contrast/hue/tint as one LUT/matrix kernel) and opacity; global
  crossfader, blend mode (reuses `BlendMode`), A/B buses, optional per-deck
  effect inserts. On the GPU each deck is a texture and the mixer one fused
  pointwise kernel.
* Alternative already possible: two Effect Lists in one preset. Decks add what
  a preset can't: independent loading, independent frame state, live set
  workflow.
* Why the current architecture suits it: control/pixel split (a deck = one
  more `FramePlan`), message passing (controllers and mixer UI are clients),
  GPU-only presets (no per-deck CPU↔GPU copies).

## Much later: controller bridges

* Crate idea `rvs-controllers` (or one small crate per device), each turning
  device input into `Command`s via a user mapping file:
  MIDI (`midir`), gamepads incl. Steam controller (`gilrs`, or `hidapi` for the
  Steam controller's extras), SpaceMouse / 3Dconnexion (`hidapi`), OSC
  (`rosc`).
* Mapping = `(device, control) → (deck?, node, param path, curve, range)`, with
  MIDI-learn in the editor. High-rate input is coalesced per frame (ARCHITECTURE §7).

## Research: multiple inputs and FFT sizes

* Legacy: one input, analysed exactly as Winamp did (576 samples waveform,
  576 bins spectrum, 8-bit) plus the AVS beat detector. Effects receive
  `LegacyVisData` only. That is the compatibility contract.
* Modern: any number of named inputs. Each effect parameter like `source` picks
  one, and each consumer declares an `AnalysisRequest { fft_size, window,
  bands, … }`. Identical requests share one computation per frame.
* Non-audio inputs (MIDI CC, OSC, keyboard/mouse, camera) appear as named
  control values that EEL can read and parameters can be bound to, which is
  modulation in the synth sense.
* Open: should EEL get new functions (`getspec2(input, band, fft)`) or only
  the modern effects? Probably both, gated by "modern preset" version.
