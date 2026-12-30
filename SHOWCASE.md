# rvs showcase — try it

A native Rust re-implementation of Winamp's AVS. It plays legacy `.avs`
presets on the CPU, with the original 2.81 arithmetic.

```text
preset corpus (11 157 unique presets)
├── 10 751 render completely (96 %)
├── 60 of 64 legacy effects ported (incl. SuperScope, Dynamic Movement, Texer II, AVS Trans)
└── missing: unknown APEs, Video, Multi Delay, SVP; the Effect List's own EEL code
```

Audio is a synthetic 120 BPM test signal for now (no audio capture yet).

## Build

Rust ≥ 1.90 (edition 2024). On Linux the viewer needs Wayland or X11.

```sh
git clone git@github.com:exo-cortex/rvs.git && cd rvs
cargo build --release -p rvs -p rvs-headless -p rvs-remote -p rvs-mcp
```

## 1. The viewer

```sh
./target/release/rvs examples/demo-superscope.json
./target/release/rvs "path/to/Some Preset.avs"      # or drop a file on the window
```

| key   | action                                  |
|-------|-----------------------------------------|
| Space | pause                                   |
| R     | reload the preset from disk             |
| 1/2/4 | render at full, half, quarter resolution|
| P     | show/hide the playlist                  |

The top bar shows the fps and lists the effects that aren't ported yet (they
run as no-ops).

Demos in `examples/`:

```text
demo-superscope   SuperScope (EEL)                 demo-dynamic-movement  per-pixel EEL warp
demo-simple       Simple scopes, Moving Particle   demo-shapes            Ring, Bass Spin, Timescope, Dot Grid, …
demo-dots3d       Dot Fountain, Dot Plane          demo-blitters          Roto Blitter feedback, Colorfade
demo-blends       Effect List blend modes          demo-bump-stars        Bump, Water Bump, Starfield
demo-blur         Blur                             demo-water             Water
demo-text         Text (built-in Liberation Sans), Channel Shift
```

## 2. Without a window

```sh
./target/release/rvs-headless preset.avs --frames 120 --size 320x240 --png out.png
./target/release/rvs-headless preset.avs --json      # the decoded preset as JSON
```

## 3. Remote playlist (for an AI assistant, or a script)

The viewer listens on a Unix socket, `~/.mcp_sockets/rvs.sock`
(`RVS_SOCKET` overrides it). Anything can fill the playlist panel through it:

```text
Claude Code ──MCP──► rvs-mcp ──┐
                     rvs-ctl ──┴──► ~/.mcp_sockets/rvs.sock ──► rvs viewer (playlist panel)
```

From a shell:

```sh
./target/release/rvs-ctl add examples/demo-text.json --note "look at the edges" --play
./target/release/rvs-ctl list | status | play 0 | remove 0 | clear
```

With Claude Code (once, from the repo directory):

```sh
claude mcp add rvs -- "$PWD/target/release/rvs-mcp"
```

Start the viewer, then ask Claude e.g. *"show me three SuperScope presets
from my folder and tell me what to look at"*. It adds them with notes;
click an entry to play it. The tools are `playlist_add(path, note, play)`,
`playlist_list`, `playlist_play`, `playlist_remove`, `playlist_clear` and
`viewer_status`.

> If Claude Code runs in a sandbox (bwrap, a container), bind
> `~/.mcp_sockets` into it. That folder is shared on purpose, because
> `$XDG_RUNTIME_DIR` and `/tmp` usually aren't.

## More

`README.md` and `ARCHITECTURE.md` give the overview. `PLAN.md` has the
status and next steps. `wiki/legacy/deviations.md` lists every intentional
difference from the original. `wiki/legacy/avs-trans.md` has open EEL
questions.
