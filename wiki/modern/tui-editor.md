# Alpha TUI editor — plan

Status: **plan + alpha** (2026-12-30). Navigation, theme, the editor model and
a first terminal UI exist; editing is limited to the edit list below.

A terminal editor for presets: you navigate and edit in the terminal, and the
viewer window (`rvs`) renders the result live.

```text
 terminal (rvs-tui)                                  window (rvs viewer)
+--------------------------------------------+      +---------------------+
| Effect List --+-- SuperScope  -+- Init     |      |                     |
| Blur          |                +- Frame    | ---> |      rendering      |
| Water         +-- Movement     +- Beat     | live |                     |
|               +-- Fadeout      +- Point    | doc  |                     |
+--------------------------------------------+      +---------------------+
       socket ~/.mcp_sockets/rvs.sock (Request::Live)
```

## Crates

The UI framework stays at the edge, so a GUI (egui, …) can reuse everything
except the last crate.

```text
rvs-tree-nav   (crates/)  generic tree navigation + layout in cells; std only, no rvs, no UI
rvs-theme      (crates/)  semantic roles -> palette -> colours; JSON themes; no UI framework
rvs-editor     (crates/)  PresetDoc + param schemas -> nav tree; edit operations; no UI framework
rvs-tui        (apps/)    ratatui + crossterm: draws the layout, maps keys, sends the doc to the viewer
```

```text
             rvs-core  rvs-preset  rvs-engine (schemas via Registry)
                  \        |        /
rvs-tree-nav ---> rvs-editor <------'        rvs-theme
        \             |                     /
         '------> rvs-tui (ratatui) <------'----> rvs-remote ---> viewer
```

## Navigation model (`rvs-tree-nav`)

Columns are tree levels, left to right. The cursor sits in one column; the
column to its right previews the cursor's children, and further columns
follow the remembered child, as far as the width allows.

```text
 col 0          col 1 (cursor)     col 2 (preview)    col 3 (preview)
 Effect List -+- SuperScope ---+-- Init            
              |                +== Frame  ========+-- (code lines)
              +- [Movement]    +-- Beat
              +- Fadeout       +-- Point
                 ^ cursor          ^ remembered child: same row as the cursor
```

| key            | action                                                          |
|----------------|-----------------------------------------------------------------|
| Up / Down      | previous / next sibling                                         |
| Right          | into the children: lands on the remembered child (default first)|
| Left           | to the parent                                                   |
| Shift+Left     | to the parent, also from inside a widget (grid, …) not at its edge |
| Home / End     | first / last sibling                                            |

Rules:

* **Memory**: every node remembers its last cursored child. Left then Right
  lands on the same child again.
* **Alignment**: a preview column is placed so that the child you would land
  on sits on the row of its parent. Clamped "if possible": a column that
  fits the screen stays entirely on screen; a taller column only keeps the
  landing child visible (alignment wins, empty rows above are fine).
* **Stable cursor column**: Up/Down moves the cursor inside its column; the
  column scrolls only when the cursor would leave the screen. Entering
  (Right) needs no jump because the target already sits beside the cursor.
* **Horizontal window**: only a width section is drawn: the cursor column,
  one preview column if it fits, and as many ancestors to the left as fit.
* **Connectors**: from the parent, a horizontal bar to a vertical trunk that
  spans the children, then a branch to each child. ASCII only (`-`, `|`,
  `+`, `` ` ``). Drawn only for the visible chain.
* **Item sizes**: each item has its own height (a code field shows its
  lines), and each parent sets the gap between its children (code kinds get
  more room).
* **Widgets**: an item can be *enterable* without children (a 7x7 grid, a
  code field). Inside it the host handles the arrow keys; Shift+Left always
  leaves. `rvs-tree-nav` only tracks "inside", it does not know the widget.

The crate computes a `Layout` (columns, item rectangles, connector segments)
in character cells; front ends draw it. Keys are mapped to `Nav` actions by
the front end, so key bindings stay configurable.

## Theme (`rvs-theme`)

Two layers: a **palette** (named colours) and **roles** (what something
*is*), each role mapping to palette names plus attributes. Themes are JSON;
two are built in.

```json
{ "name": "dusk",
  "palette": { "bg": "#16181d", "panel": "#1f232b", "accent": "#e0a040" },
  "roles":   { "cursor": { "fg": "bg", "bg": "accent", "bold": true } } }
```

| role group  | roles                                                                 |
|-------------|-----------------------------------------------------------------------|
| surfaces    | `base` (screen), `item`, `item_path` (ancestors), `item_preview`, `cursor`, `cursor_inside` (inside a widget), `code`, `status_bar` |
| structure   | `connector`, `connector_path`                                         |
| state hints | `disabled` (effect off), `missing` (not ported: no-op), `modified`, `error` |
| values      | `value_on`, `value_off`, `number`, `text`, `choice`, `label`, `group` |
| help        | `hint` (dim helper text), `key` (key names in the help line)          |

No borders around widgets: blocks are told apart by their background colour
(`item` vs `base`, `code` vs `item`, …).

## Editor model (`rvs-editor`)

`PresetDoc` -> a `Tree<Key, Item>` with stable keys (node path + param key):

```text
preset (root, not shown)
├── Effect List                 children: list settings (one item), then its effects
│   ├── (list settings) ── clear_every_frame, input/output blend, …, init, frame
│   ├── SuperScope ─────── params (schema order), code fields as tall items
│   └── Blur
└── Convolution ────────── wrap, absolute, …, kernel (7x7 grid widget)
```

Unported effects (raw legacy bytes) show as `missing` items without
children: ignored, as they are by the renderer.

Edit list (alpha):

| item           | edit                                                        |
|----------------|-------------------------------------------------------------|
| effect         | Space: enabled on/off                                       |
| Bool           | Space: toggle                                               |
| Select         | Space / Shift+Space: next / previous option                 |
| Int / Float    | `+`/`-` step, Shift (`*`/`_`): x10                         |
| Text / code    | Enter: edit in `$EDITOR` (terminal suspended)               |
| grid (kernel)  | Right enters; arrows move; `+`/`-` change the cell          |
| colour, lists  | shown, not editable yet                                     |
| file           | `Ctrl+S`: save as `<name>.json` next to the preset          |

After every edit the whole doc goes to the viewer (`Request::Live`). It is
small (a few KB), so no diffing yet.

## Later

* Add / remove / move effects (a palette of effect keys; `d`, `y`, `p`).
* Undo/redo (the editor keeps a stack of docs).
* An inline code editor (multi-line text widget) instead of `$EDITOR`.
* Colour editing (HSV keys), lists (insert/remove rows), resources (file picker).
* Groups (`ParamSpec::group`) as intermediate nodes when an effect has many params.
* Key-binding config and user themes in `~/.config/rvs/`.
* A GUI front end on the same `rvs-editor` + `rvs-tree-nav` layout.
* `rvs-protocol` commands instead of whole docs, once the engine applies
  `SetParam` live (keeps effect state such as feedback buffers).
