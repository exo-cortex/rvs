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
| **P1** CPU core | preset JSON + legacy `.avs` reader ✅; EEL (see section "EEL", branch `eel`); CPU tree executor + Effect List ✅, Comment/Set Render Mode/Custom BPM ✅, Clear Screen/Fadeout/Invert/Blur/Buffer Save/Unique Tone/Fast Brightness/Water/Mirror (simple version) ✅; line drawing (original `linedraw.cpp`) + Simple, Moving Particle, Ring, Oscilloscope Star, Rotating Stars, Dot Grid, Dot Fountain, Dot Plane, Bass Spin, Timescope ✅; `eel` merged into main, SuperScope, Dynamic Movement, Movement run EEL (legacy quirks) ✅ (1 061 corpus presets now run completely; `tree-smoke` ranks the remaining gaps); Brightness, Color Clip, Interleave, Colorfade, On Beat Clear, Mosaic, Blitter Feedback, Roto Blitter ✅ (2 033); Bump, Starfield, Interferences, Dynamic Shift, Color Modifier, Dynamic Distance Modifier, Grain, Scatter, Water Bump ✅ (3 427 = 31 %). Plug-ins from vis_avs (marked in `EffectInfo::reference`, table `wiki/effects/provenance.md`): Color Map, Convolution ✅ (5 821 = 52 %). `assets/` (one font, one 21×21 texture; images looked up next to the preset) + Texer II ✅ (6 607 = 59 %). Channel Shift, Text (ab_glyph + the one font) ✅ (7 840 = 70 %). Multiplier, Color Reduction, Add Borders, Video Delay ✅ (9 163 = 82 %). Picture ✅ (9 280 = 83 %). Framerate Limiter (deliberate no-op), Multi Filter, Texer, Triangle ✅ (9 966 = 89 %). AVS Trans Automation (EEL preprocessor, `wiki/legacy/avs-trans.md` with questions for the EEL owner) ✅ (10 390 = 93 %). Global Variables (file features not run), Normalise, Picture II ✅ (10 751 = 96 %). Left: unknown APEs (344), Video (needs video files), Multi Delay, SVP. Left from the 2.81 source: Text, Picture (fonts/images), AVI, SVP. The rest are APEs (Color Map, Convolution, Channel Shift, Multiplier, Color Reduction, Triangle, Texer II, …): vis_avs reference, see 'Later: vis_avs dev branch'; `rvs-headless` PNG output and the `rvs` live viewer ✅; the ~12 most-used effects; `rvs-oracle` golden frames | 20 reference presets bit-exact vs vis_avs, rendered headless to PNG |
| **P2** engine + control | `Engine::apply`, undo/redo, events; socket transport; windowed player; schema-generated egui editor | edit a preset live from the editor *and* from a socket client at the same time |
| **P3** all effects (CPU) | remaining legacy effects; `rayon` rows; Cranelift EEL JIT | ≥ 99 % of a preset corpus loads; perf ≥ vis_avs |
| **P4** GPU Exact | `Pixels<Gpu>` for every effect, integer WGSL, `Backend::Auto` | every effect bit-exact on GPU; whole presets run GPU-only |
| **P5** fusion + Fast | `FramePlan` optimiser, WGSL codegen, async pipeline cache, float tier; decide on EEL → WGSL (see "Preset code on the GPU") | measurable speed-up on heavy presets at 4K |
| **P6** rvs-mcp | tools from protocol, `render_still` | an agent builds a preset from a text description and iterates on screenshots |
| **P7** modern effects | merged effect families (`wiki/modern/`); modern preset code (see "EEL", question 4) | modern versions of the color/warp/scope families |
| P8 VJ mode *(later)* | several presets at once ("decks"), mixer with per-deck colour filters + crossfade/blend, hot-slotting a new preset while others run | a live set: load deck B while A plays, fade A→B from a controller |
| P9 controllers *(much later)* | bridges for MIDI controllers, SpaceMouse, Steam controller/gamepads, OSC → protocol commands | a hardware knob moves a parameter or a mixer fader |

**Revisit later (speed and quality):** effects ported literally for legacy presets
may get a faster modern default next to the "legacy" variant. First candidate:
**Blur** (legacy blur stays bit-exact; new blur via SIMD on the CPU and a different
algorithm on the GPU; see `wiki/effects/trans-stencil.md`). A thorough performance
pass is planned in general.

**Prioritise by data:** port in order of usage × difficulty. Usage comes from
`tools/preset-stats` over the corpus (`wiki/corpus/effect-usage.md`),
difficulty from `wiki/effects/README.md`.

---

## Status and next steps (2026-12-28)

```text
main (pushed)                          branch eel (pushed, for the EEL owner)
├─ legacy .avs reader, Win-1252        ├─ rvs-eel parser (M1) + interpreter (M2)
├─ CPU tree executor (original AVS     └─ rvs-oracle + eel-oracle vs vis_avs' EEL2
│  list semantics) + CpuPlayer             (9 678 presets identical, 445 differ)
├─ 16 effects on the CPU: Effect List, Comment, Set Render Mode, Custom BPM,
│  Clear Screen, Fadeout, Invert, Blur, Buffer Save, Unique Tone,
│  Fast Brightness, Water, Mirror (simple)
├─ tools: rvs-headless (PNG), rvs (live viewer), preset-stats, tree-smoke
└─ docs: wiki/legacy/deviations.md (every difference from the original)
```

How to look at something:

```sh
cargo run --release -p rvs -- examples/demo-water.json                  # window
cargo run --release -p rvs-headless -- preset.avs --png out.png --scale 2
cargo run --release -p preset-stats --bin tree-smoke -- ../preset_corpus/avs/presets
```

Next, in suggested order:

| # | what | why |
|---|---|---|
| 1 | by `tree-smoke` ranking: original-source effects first (Bump, Roto Blitter, Blitter Feedback, Brightness, Interleave, Colorfade, Starfield, Channel Shift, Mosaic, Interferences, Color Clip, On Beat Clear, Color Modifier, Dynamic Shift); then APEs (Color Map, Convolution, Triangle, Texer II: vis_avs only reference) and resources (Text, Texer II) | each unblocks 30–300 presets |
| 2 | viewer remote control ✅ (playlist: `rvs-ctl`, MCP server `rvs-mcp`, socket `~/.mcp_sockets/rvs.sock` (`$RVS_SOCKET` overrides); next: screenshot, set param) | Claude can show Lukas presets with notes |
| 2b | alpha TUI editor ✅ (`rvs-tui`; crates `rvs-tree-nav`, `rvs-theme`, `rvs-editor`; plan `wiki/modern/tui-editor.md`); next: add/remove effects, undo, inline code editing | edit presets with live rendering |
| 3 | Color Map (47 % of presets), Convolution (37.5 %) | most common effects without EEL |
| 4 | golden frames: render presets with the original AVS DLL (Windows/Wine harness), compare pixel by pixel | turns "ported from the source" into "verified"; done before by Lukas' friend |
| — | EEL decisions (section below) | unblocks SuperScope, Dynamic Movement, Movement |

Later: Blur as "legacy blur" plus a fast default; a thorough performance pass;
the GPU phases.

---

## EEL (preset code) — handoff

> 2026-12-28 · All EEL work lives on branch **`eel`** (main stays EEL-free).
> Written so the EEL owner can review everything in one place and decide the
> open questions below. Nothing here is settled.

### What exists on branch `eel`

```text
crates/rvs-eel        M1 parser   statements, lexer, grammar, function check (vis_avs' rules)
                      M2 interp.  variables, megabuf/gmegabuf/regs, built-ins, AVS functions
crates/rvs-core       memory.rs (paged megabuf/gmegabuf), EelRng (vis_avs' MT19937) in Globals
crates/rvs-oracle     M3 (WIP)    vis_avs' WDL-EEL2 built for i686 (static), safe Rust wrapper
tools/preset-stats    eel-corpus  compile (+ --run) all corpus code, report
                      eel-oracle  rvs-eel vs WDL-EEL2 per preset, or --expr 'code'
wiki/legacy/eel.md            verified syntax + runtime rules, with source citations
wiki/corpus/eel-compile.md    what EEL drops in the corpus and why
wiki/corpus/eel-oracle.md     oracle results
wiki/decisions/0003           draft: IEEE maths + syntax modes (status: proposed)
```

| step | status |
|---|---|
| M1 parser: 1.39 M corpus statements, 2.5 s; drops match EEL1 compat behaviour | ✅ |
| M2 interpreter: whole corpus runs (init, frame, beat, point × 3) in 4.5 s, no panics | ✅ |
| M3 oracle: 9 678 presets identical, **445 differ**, 546 skipped (AVS Trans) | started |
| M4 purity analysis (per-point code without carried state → GPU candidate) | not started |
| AVS Trans Automation preprocessor (542 presets, 4.9 %) | not started |

### What vis_avs actually runs

WDL-EEL2 in **EEL1 compat mode**, compiled to **x86-32 machine code on the x87
FPU** (vis_avs is 32-bit only). Consequences:

* **Precedence quirks**: `-` binds tighter than `+`, `/` tighter than `*`
  (`a+b-c` = `a+(b-c)`), `^` is left-associative, `&&`/`||` share a level,
  and assignment binds inside operands: `a + b = 1 + 2` sets `b = 3`.
* **Failed statements are dropped one by one**; authors rely on it (`£ comment;`).
* **Stores flush denormals/inf/NaN to 0** — but only when the compiler thinks
  the value may be denormal (`canHaveDenormalOutput`), so `x = 1/0` → 0 while
  `y /= 0` → NaN.
* NaN in comparisons, `==` with tolerance 0.00001, integer ops round half to
  even (x87 `fistp`), `%` on absolute values, out-of-range memory hits one
  shared dummy cell.
* `reg00..99` and the `rand()` generator are **process-wide** statics.
* Maths: x87 `fsin`/`fcos`/… and an FPU precision **left to the host
  process** (MinGW and MSVC builds of vis_avs can already disagree). The
  x86-64 build of EEL2 uses SSE and behaves differently again.

### Challenges

1. Exact replication means emulating x87 (80-bit intermediates, `fsin`) and
   EEL2's compile-time denormal analysis — costly, and impossible on the GPU.
2. Many presets depend on quirks (precedence, dropped statements, flush), so
   "clean" semantics change how some presets look.
3. The oracle differences (445 presets) are not triaged yet: some are real
   rvs bugs (NaN comparisons, `sign(NaN)`, flush selection), some may be
   x87-vs-IEEE noise amplified by feedback.
4. AVS Trans Automation rewrites source before EEL sees it (macros); its
   presets can't be compared until it is ported.

### Questions for the EEL owner

(AVS Trans Automation has its own list: `wiki/legacy/avs-trans.md`.)

1. **Maths**: IEEE f64 + `libm` (draft ADR 0003), x87 emulation, or a
   switchable "authentic" mode? What tolerance counts as "the same"?
2. **How many quirks to replicate** for legacy presets: precedence (needed for
   correct results), flush selection, NaN rules, process-wide regs/rand?
3. **Legacy code in an editor**: run quirky code as-is, or **rewrite
   ambiguous constructs automatically** into unambiguous code
   (`a + b = 1 + 2` → `b = 1 + 2; a + b`), telling the user what changed?
4. **New presets**: a modern EEL dialect (conventional precedence, legacy
   grammar opt-in), or **a different language that transpiles to EEL** (and
   maybe to WGSL)? This decides how much of the legacy grammar the parser has
   to carry forward.
5. **Own interpreter vs linking nseel** (ARCHITECTURE.md §14): note vis_avs'
   behaviour is the x86-32 JIT; linking nseel on x86-64 would not match it either.
6. Is the oracle approach (corpus + `--expr` probes) the right acceptance
   test, and which presets should become fixed regression cases?

### How to try it

```sh
git switch eel
cargo run --release -p preset-stats --bin eel-corpus -- --run ../preset_corpus/avs/presets
rustup target add i686-unknown-linux-gnu
cargo run --release -p preset-stats --bin eel-oracle --target i686-unknown-linux-gnu -- --expr 'a = 0/0 < 1; y = 0; y /= 0'
cargo run --release -p preset-stats --bin eel-oracle --target i686-unknown-linux-gnu -- ../preset_corpus/avs/presets
```

---

## Later: vis_avs `dev` branch (64-bit)

`vis_avs` `origin/dev` (86 commits past `main`, 2026-02) builds 64-bit on
Linux and Windows (`a2f28c1`, `55b2336`) with updated WDL/EEL2 (`3805259`).
Use it for: an x86-64 EEL oracle (no i686 target), x87-vs-SSE comparison to
sort the 445 oracle differences into noise and real bugs. Branches
`draft/colormap`, `draft/texer2`, `draft/triangle`: references for the APEs.

## Research: partly parallel per-point code (later)

Carried state isn't just yes/no (Lukas, 2026-12-29). Middle cases to look at:

| pattern | example | parallel via |
|---|---|---|
| linear recurrence | `fv = fv*0.9 + v` | parallel prefix scan (affine maps compose) |
| accumulator / counter | `k = k + 1`, `s = s + v` | prefix sum, or closed form from `i` |
| state used only after the loop | `mx = max(mx, v)` | parallel reduction |
| small dependent part | colour carries, position doesn't | split: CPU scan for the carried vars, GPU for the rest |
| genuinely sequential | `x = sin(x*3)` chains | CPU (or GPU with one thread per scope) |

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

### Preset code (EEL) on the GPU — to discuss in P5

Can per-point code (SuperScope, Dynamic Movement, DDM, Color Modifier, Texer
II, Triangle) be transpiled to WGSL, fully or in part? Questions to settle:

1. **Which blocks qualify?** M4's purity analysis gives the share of per-point
   code with no carried state (`fv = fv + …` forces serial order).
2. **Partial offload.** Split a block into a serial CPU prefix (carried state,
   `rand`, `megabuf` writes) and a pure per-point tail on the GPU?
3. **Precision.** WGSL has no portable f64. Is f32 acceptable for the Fast tier
   (coordinates, colours), and which presets visibly break?
4. **Uniform-only code.** init/frame/beat blocks stay on the CPU; their results
   are uniforms. Does that alone cover most presets?
5. **Fallback.** Per-point CPU evaluation with an upload of the results (vertex
   buffer, DM grid) is cheap when the point count is small. Where is the
   break-even?
6. **Prior art to evaluate**: [pleasant](https://github.com/friendlymatthew/pleasant) (flagged by Lukas as a possible route for GPU code).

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
