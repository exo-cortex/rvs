# Assets

Files rvs ships with. Built into the binaries (`rvs-engine/src/assets.rs`),
so tools and tests find them from any directory.

```text
assets/
├── fonts/
│   ├── LiberationSans-Regular.ttf    the font for every text (metric-compatible with Arial)
│   └── LiberationSans-LICENSE.txt    SIL Open Font License 1.1
└── textures/
    └── dot-soft-21.bmp               the texture for every image a preset asks for
```

For now (2026-12-30): an image a preset names is looked up next to the
preset (BMP or PNG; file names match case-insensitively, as on Windows); if it isn't there, `dot-soft-21.bmp` is used. Every font
name maps to Liberation Sans.

Later (Lukas): a few bundled fonts with fallback lists in presets (like code
editors); a vocabulary of generated textures (dots of different sizes and edge
hardness, stars, …) used as built-ins, which then stand in for the generic
textures presets ship with.

## Generated textures

| file | size | formula (v = grey value, d = distance from the centre / radius) |
|---|---|---|
| `dot-soft-21.bmp` | 21×21, 24-bit (the size of Texer II's built-in sprite; particle size = image size) | `v = 255·(1 − d²)²` for `d < 1`, else 0 (pixel centres) |
