# The original AVS editor (Win32)

> Status: draft · 2026-12-26 · Source: `vis_avs/avs/vis_avs/res.rc` (dialog
> resources), plus the AVS FAQ. No screenshots were found online during
> research; the layouts below are reconstructed from the dialog definitions.

## Main window — `IDD_DIALOG1` "Winamp AVS Editor" (378×238 dialog units)

```text
┌ Winamp AVS Editor ───────────────────────────────────────────────── [x] ┐
│ Preset  Edit  Settings  Help                                            │
│ [+] [x2]               [-] ┌ <effect name> ─────────────────────────────┐│
│ ┌ SysTreeView ──────────┐  │                                            ││
│ │ Main                  │  │   IDC_EFFECTRECT: the selected effect's    ││
│ │ ├─ Effect list        │  │   child dialog (IDD_CFG_*) is placed here  ││
│ │ │  ├─ Render/SuperScope│  │                                            ││
│ │ │  └─ Trans/Blur      │  │                                            ││
│ │ └─ Trans/Movement     │  │                                            ││
│ └───────────────────────┘  │                                            ││
│ ┌ IDC_RRECT ────────────┐  │                                            ││
│ │ (drag & drop zone)    │  │                                            ││
│ └───────────────────────┘  └────────────────────────────────────────────┘│
│ 59.9 fps / status line (IDC_FPS)                                        │
└─────────────────────────────────────────────────────────────────────────┘
```

* `+` opens the effect menu (grouped Render / Trans / Misc), `x2` clones the
  selection, `-` removes it. The tree supports drag & drop reordering.
* Menus: **Preset** (Load…, Save…, New) · **Edit** (Undo, Redo) ·
  **Settings** (Display, Fullscreen, Presets/Hotkeys, Beat Detection,
  Transitions, Debug Window…) · **Help** (About).
* Selecting "Main" shows the root settings (`IDD_CFG_LISTROOT`: clear every frame).
* Settings pages are dialogs too: `IDD_GCFG_DISP`, `IDD_GCFG_FS`,
  `IDD_GCFG_PRESET`, `IDD_GCFG_BPM`, `IDD_GCFG_TRANSITIONS`, `IDD_DEBUG`
  (EEL variable inspector, per-effect timings).

## Per-effect dialogs (examples)

**SuperScope** — `IDD_CFG_SSCOPE`

```text
┌───────────────────────────────────────────┐
│ init   [ n=800                          ] │
│ frame  [ t=t-0.05                       ] │
│ beat   [                                ] │
│ point  [ d=i+v*0.2; r=t+i*$PI*4; …      ] │
│        [                                ] │
│ Source data: (•) Waveform ( ) Spectrum    │
│              ( ) Left (•) Center ( ) Right│
│ Draw as:     ( ) Dots (•) Lines           │
│ Cycle through [ 1] colors (max 16) [■■■■] │
│ [Load example...]       [expression help] │
└───────────────────────────────────────────┘
```

**Effect List** — `IDD_CFG_LIST`

```text
┌───────────────────────────────────────────────┐
│ [x] Enabled          [ ] Clear every frame    │
│ [ ] Enabled OnBeat for [  1] frames           │
│ ┌ Input blending ──────┐ ┌ Output blending ───┐│
│ │ [Ignore        ▾]    │ │ [Replace       ▾]  ││
│ │ ──────○───── (adj.)  │ │ ──────○─────       ││
│ │ [Buffer 1 ▾] [ ]Inv. │ │ [Buffer 1 ▾] [ ]Inv││
│ └──────────────────────┘ └────────────────────┘│
│ [ ] Use evaluation override (can change        │
│     enabled, clear, etc):                      │
│ init  [                                      ] │
│ frame [                                      ] │
│                              [expression help] │
└───────────────────────────────────────────────┘
```

**Dynamic Movement** — `IDD_CFG_DMOVE`

```text
┌───────────────────────────────────────────────┐
│ init  [            ]   frame [              ] │
│ beat  [            ]   pixel [              ] │
│ Grid size: [16] x [16]   source: [current ▾]  │
│ [x] Rectangular coordinates  [x] Bilinear     │
│ [ ] Blend  [ ] Wrap  [ ] No movement (just blend)
│ [Load example...]             [expression help]│
└───────────────────────────────────────────────┘
```

Recurring widget vocabulary across all `IDD_CFG_*` dialogs:

| Win32 control | meaning | rvs `ParamKind` → egui widget |
|---|---|---|
| checkbox | on/off | `Bool` → checkbox |
| radio group | small enum | `Select` (≤ 4 options) → radio row |
| combobox | larger enum, buffer index | `Select` → combo box |
| trackbar (slider) | ranges (blend alpha, speeds, sizes) | `Int`/`Float` → slider + value |
| colour button / strip | colours, colour cycles | `Color` / `List<Color>` → swatches |
| multiline edit | EEL code | `Text{code: Eel2}` → code editor |
| push button | "Load example…", "Clear", "Save" | `Action` → button |
| group box | sections ("Input blending", "On beat") | `ParamSpec::group` |

## What to keep and what to improve

| keep | improve |
|---|---|
| tree left, settings right | resizable panes; larger code editors with highlighting and error markers |
| `+` grouped effect menu | searchable effect palette (type "blur") |
| clone / drag & drop | multi-select, copy/paste between presets (as JSON) |
| debug window (vars, timings) | live per-node timings, GPU badge, fusion groups, variable watch |
| undo/redo | unlimited, shared with protocol clients (agents, MIDI) |

Dialog list (all in `res.rc`): SIMPLE, FADE, BLT, DOTPLANE, DOTFOUNTAIN,
OSCSTAR, NFC, BLUR, BSPIN, PARTS, ROTBLT, SVP, COLORFADE, COLORCLIP, ROTSTAR,
RING, SCAT, DOTGRID, STACK, WATER, COMMENT, BRIGHTNESS, INTERLEAVE, GRAIN,
CLEAR, MIRROR, STARFIELD, TEXT, BUMP, MOSAIC, WATERBUMP, VIDEO, UNKN, BPM,
PICTURE, TRANS, DDM, SSCOPE, INVERT, ONETONE, TIMESCOPE, INTERF, LIST,
LISTROOT, LINEMODE, SHIFT, DMOVE, FASTBRIGHT, COLORMOD, CHANSHIFT,
COLORREDUCTION, MULT, MULTIDELAY, VIDEODELAY, CONVOLUTION, TEXERII, NORMALISE,
COLORMAP, ADDBORDERS, TRIANGLE, EELTRANS, GLOBALVARS, MULTIFILTER, PICTUREII,
FPSLIMITER, TEXER.
