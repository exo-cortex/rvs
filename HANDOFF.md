# Handoff — 2026-12-30

> For the next session (human or Claude). Read this first, then `PLAN.md`
> ("Status and next steps") and `CLAUDE.md`. Memory notes live in
> `~/.claude/projects/-home-lukipuki-Projects-2026-avs-in-native-rust/memory/`.

## Where we are

```text
corpus (11 157 unique presets)
├── 10 751 render completely (96 %)        tools: tree-smoke ranks the gaps
├── 61 of 64 known legacy effects ported   table: wiki/effects/provenance.md
└── left
    ├── 344 presets  unknown APEs (nobody has their code)
    ├──  37          Video (needs video decoding)
    ├──   9          Multi Delay (vis_avs, quick)
    └──   7          SVP (Sonique plug-ins, native DLLs)
```

Not visible in that number: the **Effect List's own EEL code** (2.8+ list
code: `enabled`, `clear`, `beat`, `alphain/out`) is decoded but not run.

`main` is ahead of GitHub; Lukas pushes himself. Everything is committed.

## Just built: viewer playlist + MCP (not yet tried with the window)

```text
Claude ──MCP──► rvs-mcp ──► ~/.mcp_sockets/rvs.sock ──► rvs viewer (playlist panel, P toggles)
                rvs-ctl ──┘
```

Setup (Lukas):

```sh
cd rvs && cargo build --release -p rvs -p rvs-mcp -p rvs-remote
# socket defaults to ~/.mcp_sockets/rvs.sock (Claude runs in bwrap; only this dir is shared)
./target/release/rvs &                       # the viewer, listens on the socket
./target/release/rvs-ctl add examples/demo-text.json --note "test" --play
claude mcp add rvs -s local -- "$PWD/target/release/rvs-mcp"   # done (local scope)
# then /mcp in Claude Code; if rvs isn't connected: restart with `claude --continue`
```

MCP tools: `playlist_add(path, note, play)`, `playlist_list`, `playlist_play(index)`,
`playlist_remove(index)`, `playlist_clear`, `viewer_status`. Claude's Bash
sandbox cannot open the window (no Wayland) and may not reach the socket;
the MCP server runs outside the sandbox. Next ideas: screenshot tool,
`set_param`, saving a list.

## Decisions (Lukas) to keep in mind

* Reference = original AVS 2.81 (vis_avs' first commit); plug-ins (APEs) ported
  from vis_avs (prefer its `dev` branch where it fixes bugs), marked in
  `EffectInfo::reference`; regenerate the table with
  `cargo run -p preset-stats --bin effect-sources > wiki/effects/provenance.md`.
* Basic functionality first; quirk cleanup and a general (non-legacy) design
  later. Port literally, log every difference in `wiki/legacy/deviations.md`.
* Effects are independent (no shared state between instances).
* Random quality doesn't matter.
* Assets: `rvs/assets/` with ONE font (Liberation Sans) and ONE tiny texture
  (`dot-soft-21.bmp`, generated, formula in `assets/README.md`); images are
  looked up next to the preset (case-insensitive), else the built-in. Later:
  bundled fonts with fallbacks, a vocabulary of generated textures.
* EEL decisions belong to Lukas' friend: describe what was done, write
  questions. Legacy EEL keeps all syntax quirks (incl. `a + b = 1 + 2`).
  New-language question still open (maybe several languages, all should
  translate to GPU code easily; partly parallel per-point code — PLAN).
* Commits: separate logical parts, each built + tested in a temp worktree;
  only when Lukas asks (he said "feel free to commit" for this work).

## Open questions for Lukas' friend (EEL owner)

`wiki/legacy/avs-trans.md` — AVS Trans Automation port, corpus results,
questions 1–9 (semicolons inside parentheses, where translation lives,
CRLF, `#include`, legacy vs modern quirks, macros in a new language,
logging, Global Variables' `.gvm` file I/O). Also PLAN.md "EEL" section.

## Alpha TUI editor (2026-12-30)

`rvs-tui preset` navigates a preset as a tree; every edit goes to the
viewer (`Request::Live`). Crates: `rvs-tree-nav` (generic navigation +
layout), `rvs-theme` (roles -> palette, JSON), `rvs-editor` (doc -> tree,
edits), `apps/rvs-tui` (ratatui). `rvs-tui p --dump 100x30 --keys "Down Right"`
prints a frame as text (for checking without a terminal). Plan, key table,
"later" list: `wiki/modern/tui-editor.md`.

## Next options

1. Effect List EEL code (EEL area → describe + questions for the friend).
2. Multi Delay (quick, vis_avs).
3. Viewer remote: screenshot / set_param tools.
4. Cleanup phase: sort quirks into "legacy mode" vs the general design.
5. Later: golden frames from the original AVS DLL, performance (EEL JIT,
   SIMD), GPU backend, dependency-update round (needs network outside
   Claude's sandbox: SSH reaches GitHub, HTTPS fails on certificates inside
   the sandbox, so builds use `--offline`).

## Useful commands

```sh
cargo fmt && cargo clippy --offline --workspace --all-targets && cargo test --offline --workspace
./target/release/tree-smoke ../preset_corpus/avs/presets      # coverage + ranking
./target/release/rvs-headless <preset> --frames 120 --size 320x240 --png out.png
./target/release/avstrans-check ../preset_corpus/avs/presets  # AVS Trans effect
./target/release/rvs <preset>                                 # live viewer
```
