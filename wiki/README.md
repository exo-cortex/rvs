# rvs wiki

Knowledge base for rvs. It is written for humans *and* agents, and edited by
several of each.

```text
wiki/
├── README.md                     ← you are here (index + editing rules)
├── effects/
│   ├── README.md                 matrix: every legacy effect × class × GPU difficulty × family
│   ├── render.md                 Render/* effects
│   ├── trans-color.md            pointwise colour effects
│   ├── trans-warp.md             coordinate-remapping effects (Movement family)
│   ├── trans-stencil.md          neighbourhood + simulation effects (Blur, Water, Bump, …)
│   └── misc-meta.md              Misc/*, Effect List, Root, Transition, delays, buffers
├── gpu/
│   ├── all-or-nothing.md         can every preset run GPU-only? (verdict + hard cases)
│   └── exactness.md              bit-exact GPU: integer math, rand, bilinear, line raster
├── corpus/
│   ├── effect-usage.md           which effects presets actually use (P1 priority list)
│   ├── eel-compile.md            all corpus EEL code through rvs-eel: what gets dropped and why
│   └── eel-oracle.md             rvs-eel vs vis_avs' EEL on every preset (branch `eel`)
├── fusion/
│   └── effect-merging.md         which effects are "the same effect with other parameters"
├── modern/
│   ├── non-legacy-effects.md     faster/merged effects for a future non-legacy effect set
│   └── tui-editor.md             alpha terminal editor: crates, tree navigation, themes
├── legacy/
│   ├── old-editor-ui.md          the Win32 AVS editor, dialog by dialog
│   ├── deviations.md             every way rvs differs from the original AVS (input for a legacy mode)
│   ├── eel.md                    EEL2 notes: semantics, carried state, transpiling
│   └── audio.md                  visdata, beat detection, what legacy effects see
├── tooling/
│   └── rust-agent-tooling.md     tools/skills/crates for writing idiomatic Rust with agents
└── decisions/                    short ADRs: context → decision → consequences
    ├── 0001-control-pixel-split.md
    ├── 0002-wiki-collab.md
    └── 0003-eel-maths-and-syntax-modes.md
```

## Editing rules (for every agent and human)

1. **One topic per file**, stable `##` headings. Prefer editing one section
   over rewriting a file, because it keeps concurrent edits mergeable.
2. Start each page with `> Status:` (draft / reviewed / stale) and the date
   of the last substantial change.
3. Mark unverified claims with **(verify)**. Remove the mark only after
   checking the vis_avs source, and cite it as `vis_avs/avs/vis_avs/e_blur.cpp:123`.
4. Prefer tables and `tree`/ASCII diagrams over long prose.
5. Decisions go to `decisions/NNNN-title.md`; pages link to them instead of
   re-arguing.
6. Paths in this wiki are relative to the `rvs/` root unless prefixed `vis_avs/`.

## Legend used across pages

| symbol | meaning |
|---|---|
| **P** / **G** / **S** / **R** / **Rd** / **H** / **C** | pixel class: pointwise / gather / stencil / raster / reduce / history / control-only (no pixels) |
| ★ / ★★ / ★★★ | GPU port difficulty (Exact tier) |
| exact: ✓ / ~ / ✗ | bit-exact GPU feasible: straightforward / with care / not realistically |
