# rvs

A native Rust re-implementation of Winamp's **Advanced Visualization Studio**
(AVS), based on the modernised C++ fork [vis_avs](../vis_avs).

* plays legacy presets (goal: ~100 % identical to vis_avs)
* whole-preset GPU rendering via wgpu, with a bit-exact and a fast tier
* headless and remotely controllable: every change is a serde `Command`
* an MCP server so agents can author presets

```text
rvs/
├── ARCHITECTURE.md   how it fits together (start here)
├── PLAN.md           phases + research (kernel fusion, inputs, VJ mode)
├── CLAUDE.md         conventions for agents (and humans)
├── crates/           libraries  (rvs-core holds the traits)
├── apps/             rvs (player+editor), rvs-headless, rvs-mcp
└── wiki/             knowledge base: every effect analysed for GPU porting
```

**Try it:** [SHOWCASE.md](SHOWCASE.md) — build, viewer, demos, remote playlist.

```sh
cargo build --release && cargo test
```

Status: CPU renderer, 60 of 64 legacy effects ported, 96 % of an
11 157-preset corpus renders completely (details in `PLAN.md`). GPU: not yet.
