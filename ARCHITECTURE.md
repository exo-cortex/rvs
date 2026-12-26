# rvs — Architecture

> Status: **draft for discussion** (2026-12-26). Everything marked ❓ is an open
> question for Lukas & co, collected in §14.

rvs is a native Rust reimplementation of Winamp's Advanced Visualization Studio:
it plays legacy presets, adds a GPU backend, and can be controlled headless.
It uses [vis_avs](../vis_avs) (the modernised C++ fork) as reference and oracle.

```text
          ┌──────── clients ────────┐
          │ editor  MCP  socket  …  │
          └───────────┬─────────────┘
                      │ Command / Query / Event   (rvs-protocol, serde)
                      ▼
          ┌───────────────────────────────┐
          │ Engine (render thread)        │
          │  preset tree ── effects       │
          │      │ prepare()  CPU only    │ ◄── audio inputs (rvs-audio)
          │      ▼                        │
          │  FramePlan ── backend ────────┼──► Cpu  (reference, exact)
          │                               │──► Gpu  (wgpu, Exact | Fast, fused)
          └───────────────────────────────┘
```

---

## 1. Goals and non-goals

| | |
|---|---|
| ✅ | ~100 % of legacy presets render the same as vis_avs (bit-exact on CPU and GPU-Exact) |
| ✅ | Whole-preset GPU rendering, never a mixed CPU/GPU chain per frame |
| ✅ | Headless operation, controlled by messages (socket, MCP, in-process) |
| ✅ | One schema per effect drives UI, protocol, MCP and preset JSON |
| ✅ | 64-bit native first; nothing prevents 32-bit builds |
| ✅ | A "modern" effect set later (merged and faster effects, see `wiki/modern/`) |
| ❌ | Loading binary APE DLLs or SVP/Sonique plugins (native Windows code) |
| ❌ | Reproducing Win32 GDI text rendering pixel for pixel |

## 2. Workspace layout

```text
rvs/
├── ARCHITECTURE.md        ← this file
├── PLAN.md                ← phases, fusion research, open experiments
├── CLAUDE.md              ← conventions for agents working in this repo
├── Cargo.toml             ← workspace: shared deps, lints, profiles
├── crates/
│   ├── rvs-core/          traits + vocabulary: Effect, Pixels<B>, Params, Px, types.rs
│   ├── rvs-protocol/      Command / Query / Event / Reply (serde)
│   ├── rvs-preset/        PresetDoc, vis_avs JSON, legacy .avs container
│   ├── rvs-audio/         inputs, legacy 576 analysis, modern FFT, beat detection
│   ├── rvs-eel/           EEL2: parser, interpreter, JIT, WGSL transpiler
│   ├── rvs-effects/       every legacy effect: control + CPU reference pixels
│   ├── rvs-gpu/           wgpu backend: Pixels<Gpu> impls, fusion compiler
│   ├── rvs-engine/        runtime: tree, command loop, planning, backend choice
│   └── rvs-oracle/        (dev) FFI to vis_avs libavs for golden frames
├── apps/
│   ├── rvs/               windowed player + egui editor
│   ├── rvs-headless/      render to window/file, control socket
│   └── rvs-mcp/           MCP server for agents to author presets
└── wiki/                  knowledge base (markdown, one topic per file)
```

Dependency graph (arrows = "depends on"):

```text
                    rvs-core
          ┌────────┬───┴────┬──────────┬─────────┐
     rvs-audio  rvs-eel  rvs-preset  rvs-protocol│
          │        │        │    └──────┤        │
          │        ▼        │           │        │
          │   rvs-effects ◄─┘           │        │
          │        │                    │        │
          │     rvs-gpu                 │        │
          │        │                    │        │
          └──► rvs-engine ◄─────────────┘        │
                   │                             │
       ┌───────────┼──────────────┐              │
     apps/rvs  rvs-headless   rvs-mcp ───────────┘ (protocol only; talks over the socket)
```

Rules: `rvs-core` has no I/O and no GPU. Clients that only control rvs
(`rvs-mcp`, future remote editors) depend on `rvs-protocol`, not on the engine.
`rvs-gpu` may depend on `rvs-effects` to reuse each effect's `Frame` type.

## 3. The effect model — the central decision

Every effect is split into a **control** half and a **pixel** half.

```text
              ┌──────────────── Effect (CPU, every backend) ─────────────┐
 Config ─────►│ new / reconfigure / run_action                           │
 (serde data) │ prepare(&Config, &mut FrameCx) ─► Prepared<Frame>        │
              │   • runs EEL, beat logic, rand, geometry, tables         │
              │   • FrameCx has audio, beat, time, globals — NO pixels   │
              └───────────────────────────┬──────────────────────────────┘
                                          │ Frame (small: uniforms, vertices, LUTs)
               ┌──────────────────────────┴──────────────────────────┐
               ▼                                                     ▼
     impl Pixels<Cpu> for E                                 impl Pixels<Gpu> for E
     (rvs-effects, reference)                               (rvs-gpu, Exact/Fast)
```

Why:

1. **GPU all-or-nothing becomes structural.** `prepare` cannot read pixels, so
   no effect can force a GPU→CPU readback. Whether a preset runs on the GPU only
   depends on whether every effect *type* has a `Pixels<Gpu>` impl, which is
   known at load time (`Registry::<Gpu>::supports`).
2. **One control implementation** is shared by both backends, and so are the
   subtle legacy behaviours (beat counters, EEL, `rand()` sequence).
3. **Pipelining**: `prepare` for frame N+1 can run while the GPU renders frame N.
4. **Fusion** works on the list of pixel stages for a frame (`FramePlan`),
   with no EEL or control flow inside it.

The analysis behind this (every legacy effect checked against the rule) is in
`wiki/gpu/all-or-nothing.md`. Verdict: all built-in effects fit except SVP
(native plugin, dropped) and Text (glyphs rasterised on the CPU when the text
changes, uploaded like a picture, which is fine).

The traits (full code: `crates/rvs-core/src/{effect,backend}.rs`):

```rust
pub trait Effect: Sized + Send + 'static {
    type Config: Config;            // Params + serde + Default + Clone
    type Frame: Send + 'static;     // CPU → pixel-stage handoff
    const INFO: EffectInfo;         // key, group, name, help, legacy id

    fn new(config: &Self::Config, cx: &mut SetupCx<'_>) -> Self;
    fn reconfigure(&mut self, config: &Self::Config, changed: &ParamPath, cx: &mut SetupCx<'_>) {}
    fn run_action(&mut self, config: &mut Self::Config, action: &ParamPath, cx: &mut SetupCx<'_>)
        -> Result<(), ParamError>;
    fn prepare(&mut self, config: &Self::Config, cx: &mut FrameCx<'_>) -> Prepared<Self::Frame>;
}

pub trait Backend: 'static { const NAME: &'static str; type Device; type Target<'a>; }

pub trait Pixels<B: Backend>: Effect {
    type State: Send;
    fn create_state(config: &Self::Config, device: &mut B::Device) -> Self::State;
    fn reconfigure_state(state: &mut Self::State, config: &Self::Config, device: &mut B::Device) {}
    fn render(state: &mut Self::State, frame: &Self::Frame, target: &mut B::Target<'_>);
}
```

The engine stores effects type-erased as `Box<dyn Node<B>>`. One generic
`Slot<E, B>` implements `Node<B>` for every `E: Pixels<B>`, so effects never
write erasure boilerplate.

**Containers.** Effect List implements `Effect` for its own settings (blend in
and out, clear, eval override, on-beat enable). The engine recurses into its
children and produces a nested `FramePlan`. Root is the top-level list.

**Preset-global state that legacy keeps in C globals** is made explicit:

| legacy global | rvs |
|---|---|
| `g_line_blend_mode` (Set Render Mode) | `FrameCx::render: &mut RenderState`, threaded in chain order |
| `is_beat` rewritten by Custom BPM | `FrameCx::beat` (mutable, chain order) |
| `reg00..99`, `gmegabuf` | `FrameCx::globals: &mut Globals` |
| 8 global buffers (Buffer Save, DM source) | `Target::buffers` (CPU images / GPU textures) |
| MSVC `rand()` | `FrameCx::rng: &mut LegacyRng` (exact sequence, tested) |

### Comparison with the first RVS sketch (`__old_rvs_lukas`)

| old sketch | here | note |
|---|---|---|
| `Effect` + `GpuEffect: Effect` | `Effect` + `Pixels<B>` | GPU is not a sub-kind of effect but a backend; the same effect gets a CPU *and* a GPU impl |
| `EffectParameter` enum holding values | `ParamSpec` (static schema) + typed `Config` struct | values live in plain structs; the schema is generated, not hand-kept |
| `EffectType {Render, Trans, Misc}` | `Group` (+ `Meta`) | |
| `EffectInner::{Single, WithChildren}` | `EffectInfo::can_have_children` + engine recursion | |
| `ChangeEffect::handle_parameter` | `Effect::reconfigure` + `Command::SetParam` | |
| `types.rs` aliases (`AvsInt`, …) | kept: `rvs-core/src/types.rs` | §4 |

## 4. Parameters and domain types

`types.rs` is the single place where numeric widths are chosen:

```text
AvsInt = i64          AvsFloat = f64        ListIndex = i64 (negative = from end)
ScreenCoordinate = u32  ColorIntensity = u8  BufferIndex = u8   NodeIdRaw = u64
EelNum = f64   ← fixed (EEL semantics)       PxRaw = u32  ← fixed (legacy pixel bits)
```

* **Aliases for widths** (free conversion, change in one line).
* **Newtypes for identities** (`NodeId`, `Revision`, `ClientId`, `EffectKey`), so ids never mix with numbers.
* vis_avs uses 64-bit storage "so nothing is capped". We keep that as the
  default and can narrow per domain later. The `ParamSpec` min and max are what
  actually limit values.

Each effect's config is a plain struct:

```rust
#[derive(Clone, Default, Serialize, Deserialize, Params)]   // Params = planned derive macro
pub struct MovementConfig {
    #[param(label = "Effect", select = MOVEMENT_PRESETS)]  pub effect: AvsInt,
    #[param(label = "Code", code = Eel2)]                   pub code: String,
    #[param(label = "Bilinear")]                            pub bilinear: bool,
    #[param(label = "Blend Mode", group = "Output")]        pub blend: BlendMode,
    …
}
```

The schema (`&'static [ParamSpec]`) drives the editor widgets, protocol
validation, MCP JSON schemas and preset JSON keys. That is the vis_avs
`Effect_Info` idea without the `offsetof` hacks.

## 5. A frame, step by step

```text
 ┌ render thread ─────────────────────────────────────────────────────────────┐
 │ 1 drain command queue → apply → emit Events (document revision += 1 each)  │
 │ 2 audio: pull samples from every active input → AudioFrame per input       │
 │ 3 prepare: walk tree in order; each node: prepare(cfg, cx) → Frame | Skip  │
 │      (RenderState, beat, globals mutate in chain order, like legacy)       │
 │ 4 plan: FramePlan = tree of (node, Frame) + list blend ops; drop skipped   │
 │ 5 backend:                                                                 │
 │      Cpu: run Pixels<Cpu>::render in order (rayon rows for heavy effects)  │
 │      Gpu: plan → (cached) fused pipeline set → one command encoder → submit│
 │ 6 present / encode / hand frame to the client                              │
 └────────────────────────────────────────────────────────────────────────────┘
```

## 6. Backends

```text
                     Auto (default)
                  ┌───────┴────────┐
   every effect has Pixels<Gpu>?   no ──► Cpu  (reason sent as Event::BackendChanged)
                  │yes
          Gpu ── Precision::Exact  r32uint packed pixels, integer WGSL, manual
               │                   bilinear, compute rasteriser → bit-identical
               └ Precision::Fast   rgba16float, hardware sampling/blending/raster,
                                   fused kernels → "looks the same", much faster
```

* **Uploads are fine, readbacks are not.** Per-frame CPU→GPU traffic
  (uniforms, superscope vertices, DM grids, LUTs, video frames) is small and
  asynchronous. GPU→CPU only happens for screenshots, tests and `RenderStill`.
* The CPU backend is the **reference**; GPU-Exact is tested against it bit for
  bit, and GPU-Fast with a perceptual tolerance.
* Each effect's porting difficulty and exactness traps are in `wiki/effects/`.

## 7. Control: message passing (and direct calls)

**Opinion: yes, message passing should be *the* way state changes.** Direct
function calls stay available, but as a thin layer over the same messages, not
as a second API:

```text
                       ┌─────────────────────────────┐
 engine.apply(cmd) ───►│                             │   one code path for:
 Handle::call(cmd) ───►│  Engine::apply(Envelope)    │   • validation (schema)
 socket JSON line  ───►│      → Reply + Events       │   • undo/redo (inverse cmds)
 MCP tool call     ───►│                             │   • revision bump
 MIDI/OSC bridge   ───►│                             │   • event broadcast
                       └─────────────────────────────┘
```

What we gain:

| benefit | because |
|---|---|
| no locks in effects | commands are applied between frames on the render thread |
| undo/redo for free | each applied command records its inverse |
| several clients at once (editor + agent + MIDI) | events keep every client's mirror in sync |
| safe concurrent editing | `Envelope::expect: Option<Revision>` = optimistic concurrency |
| headless / remote / MCP | it's all serde; transports are a few dozen lines each |
| record → replay | deterministic regression tests and macro recording |
| algebraic types | exhaustive `match`; a new command is a compile error everywhere it's unhandled |

Costs and mitigations:

* *Latency of one frame* for a change. Fine for UI; MIDI knobs are coalesced
  (last value per `(node, path)` per frame).
* *Reading state* needs `Query`/`Event`s instead of field access. The editor
  keeps a local mirror of the `PresetDoc`, Elm-style.
* *High-rate data* (audio, video) does **not** go through commands. It has its
  own lock-free ring buffers.

The vis_avs C API (`avs_editor.h`: `avs_parameter_set_*` and component
insert/move by handle) is the same idea expressed as function calls with
numeric handles. The protocol mirrors it closely, which helps when porting
frontends.

Transports (phase order): in-process (`Engine::apply`), `Handle` over
`std::sync::mpsc`, JSON lines over TCP/Unix socket (`rvs-headless --listen`),
MCP (`rvs-mcp`), then optionally WebSocket for a browser remote.

**Built in from the start, used much later:**

* **Decks (VJ mode).** The engine should not assume "one preset". Internally it
  holds `decks: Vec<Deck>` (today always one), plus a mixer that composites
  deck textures. Adding `deck: Option<DeckId>` to node-addressing commands
  later is then non-breaking. See PLAN.md P8.
* **Controller bridges** (MIDI, SpaceMouse, Steam controller, OSC) are just
  more protocol clients that turn device events into `Command`s through a
  mapping. They need no engine changes (PLAN.md P9).

## 8. MCP server and agent collaboration

```text
 ┌ rvs-mcp (product) ─────────────────┐
 │ agent ──► tools ──► rvs-protocol ──┼─► engine
 │  list_effects   describe_effect    │   (headless
 │  add_effect     set_param          │    or GUI)
 │  get_preset     render_still → PNG │
 └────────────────────────────────────┘
```

**Agent collaboration** on the wiki is plain git for now: markdown files in
`wiki/`, one topic per file, shared remote (`wiki/decisions/0002`).

**rvs-mcp** (later): tools generated from `rvs-protocol`. Parameter tools carry
the JSON schema from `ParamSpec`. `render_still` returns an image so the agent
can look at what it built and iterate.

## 9. Planned external crates

| area | crate | why |
|---|---|---|
| GPU | `wgpu`, `naga` | portable GPU API, runtime WGSL compilation |
| shader composition | `naga_oil` *or* own codegen | compose per-effect WGSL fragments for fusion |
| maybe kernels in Rust | `cubecl` | write kernels once in Rust, JIT to WGSL/SPIR-V (burn's approach) — evaluate in phase 3 |
| window / UI | `winit`, `egui` + `egui-wgpu` | immediate-mode editor generated from the schema |
| audio | `cpal`, (`pipewire`), `symphonia`, `realfft` | capture, file decode, FFT |
| EEL JIT | `cranelift` | fast EEL on the CPU (phase 3) |
| parsing | `logos` + hand-written Pratt parser (or `chumsky`) | EEL2 grammar |
| parallel CPU | `rayon` | row-parallel pixel loops (legacy `smp_render`) |
| channels | `std::sync::mpsc` → `crossbeam-channel` if needed | command queue |
| MCP | `rmcp` | official Rust MCP SDK (stdio + Streamable HTTP) |
| serialization | `serde`, `serde_json` | protocol, presets |
| errors | `thiserror` (libs), `anyhow` (apps) | |
| tests | `insta`, `proptest`, `criterion`/`divan`, `image` | snapshots, fuzzing EEL, benches, PNG I/O |

## 10. UI

The original editor (from `res.rc`, details in `wiki/legacy/old-editor-ui.md`):

```text
┌ Winamp AVS Editor ─────────────────────────────────────────────────┐
│ Preset  Edit  Settings  Help                                       │
│ [+][x2]            [-] ┌ Trans / Movement ─────────────────────────┐│
│ ┌ Main ────────────┐   │  (the selected effect's own dialog:       ││
│ │ ├ Effect list    │   │   checkboxes, radio groups, sliders,      ││
│ │ │ ├ Superscope   │   │   colour buttons, EEL code boxes,         ││
│ │ │ └ Blur         │   │   "Load example…", "expression help")     ││
│ │ └ Movement       │   │                                           ││
│ └──────────────────┘   │                                           ││
│ [ drag/drop target ]   └───────────────────────────────────────────┘│
│ 60.0 fps                                                           │
└────────────────────────────────────────────────────────────────────┘
```

rvs keeps that mental model (tree on the left, settings on the right) and adds:

* Widgets **generated from `ParamSpec`**: bool → checkbox, select → radio
  group (≤ 4 options) or combo, int range → slider + number, colour → swatch,
  list → reorderable rows, EEL → code editor with highlighting and inline
  compile errors (`Event::CodeDiagnostics`), action → button. `group` gives the
  group boxes of the old dialogs ("Input blending", "On Beat", …).
* Per-node badges: **GPU ✓/✗**, frame time per node, fusion group colour.
* The editor is a *protocol client*, so it can control a headless instance
  on another machine (VJ laptop → stage PC).

## 11. Audio and other inputs

```text
 inputs (any number, named)        analysis (only what's requested)       consumers
 ───────────────────────────       ────────────────────────────────       ─────────
 cpal / pipewire capture  ┐        legacy: 576 osc + 576 spec (8 bit) ──► legacy effects
 file (symphonia)         ├─ ring ─ modern: FFT 512…16384, window,     ──► modern effects,
 network / test signal    ┘  buf    log/mel bands, RMS, onsets            EEL getspec()
 MIDI / OSC / keyboard ────────────► control values (EEL vars, params)
 video / camera ───────────────────► textures (Video effect, modern sources)
```

* The **legacy view is bit-compatible** with Winamp's `visdata[2][2][576]`
  (`rvs_core::audio::LegacyVisData`) and its beat detector. Legacy effects see
  only that.
* Modern effects declare an `AnalysisRequest` (FFT size, bands, source). The
  analyser computes each distinct request once per frame.

## 12. Testing

```text
 vis_avs libavs ═══ rvs Cpu ═══ rvs Gpu(Exact)     exact equality, per effect & per preset
                                rvs Gpu(Fast)      PSNR / SSIM threshold
 scripted input: fixed audio file + fixed beat track + LegacyRng seed
```

* `rvs-oracle` renders reference frames through vis_avs' C API.
* Per-effect unit tests with tiny framebuffers (8×8) and `insta` snapshots.
* `proptest` for EEL (parser round-trip; interpreter vs JIT vs WGSL agreement).
* Benchmarks per effect and per preset (`criterion`), tracked in CI.

## 13. Idiomatic Rust: conventions and agent tooling

Conventions (also in `CLAUDE.md`, so every agent follows them):

* Workspace lints: `clippy::pedantic` warn, `unsafe_code = deny` (FFI and SIMD
  crates opt out locally, with a `// SAFETY:` comment per block).
* No global mutable state; legacy globals become context fields (§3).
* Enums over bool flags and magic ints; newtypes for ids; `#[non_exhaustive]`
  on protocol enums.
* `thiserror` in libraries, `anyhow` only in binaries; no `unwrap()` outside tests.
* Data-oriented pixel code: slices + iterators, `chunks_exact`, then
  `std::simd`/`wide` only where benchmarks show it.
* Effect modules have the same shape: `Config` → `Effect` impl → `Pixels<Cpu>` impl → tests.

Agent tooling worth using:

| tool | use |
|---|---|
| `cargo clippy --all-targets`, `cargo fmt`, `cargo test` | the main feedback loop; run after every change |
| rust-analyzer via an LSP plugin/skill for Claude Code | go-to-definition, diagnostics, references for large refactors |
| `cargo-nextest`, `cargo-deny`, `cargo-machete` | fast tests, license/advisory check, unused deps |
| `cargo-semver-checks` (later) | once crates are published |
| Community "Rust idioms" skills (e.g. zhanghandong/rust-skills, rust-patterns) | optional; review before installing (small community projects) |
| Official Rust API Guidelines | the reference the conventions above come from |

## 14. Open questions ❓

1. **Exactness target for GPU**: is bit-exact GPU output (Exact tier) a hard
   goal, or is "CPU exact + GPU visually equal" enough? Exact costs roughly 2×
   GPU effort.
2. **EEL**: write our own EEL2 in Rust (interpreter first, Cranelift later), or
   link the existing C `nseel` through FFI first to unblock effects?
3. **UI toolkit**: egui (recommended: immediate mode fits the generated
   widgets and shares the wgpu device), or something else (iced, slint, gtk4)?
4. **License**: rvs ports vis_avs code, so BSD-3 inheritance is the simple path.
   OK?
5. **JSON preset format**: adopt vis_avs' format unchanged (recommended), or
   fork it for modern effects with a version field?
6. **Repo hosting**: should `rvs/` live in its own GitHub repo (the friend
   included), or inside the vis_avs repo as a subdirectory?
