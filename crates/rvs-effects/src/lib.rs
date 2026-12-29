//! # rvs-effects
//!
//! One module per legacy effect, grouped like the AVS menu:
//!
//! ```text
//! rvs-effects/src
//! ├── render/   clear_screen ✓, moving_particle ✓, simple ✓, superscope, dot_plane, ring, text, picture, …
//! ├── trans/    blur ✓, fadeout ✓, fast_brightness ✓, invert ✓, mirror ✓, unique_tone ✓, water ✓, movement, water, color_map, …
//! ├── misc/     buffer_save ✓, comment ✓, custom_bpm ✓, set_render_mode ✓, global_vars, …
//! ├── meta/     effect_list ✓ (control; the engine runs the children)
//! ├── blend.rs  blends as the original AVS computes them
//! ├── draw.rs   lines (original linedraw.cpp)
//! ├── codec.rs  reading legacy payloads
//! └── legacy.rs legacy preset → PresetDoc
//! ```
//!
//! Each module provides `impl Effect` (control) and `impl Pixels<Cpu>`.
//! The CPU impls are the *reference*: golden-frame tests compare them to
//! vis_avs (`rvs-oracle`), and GPU impls are compared to them.
//!
//! Status and porting notes per effect: `wiki/effects/`.

pub mod blend;
pub mod codec;
pub mod draw;
pub mod eel;
pub mod legacy;
pub mod matrix;
pub mod meta;
pub mod misc;
pub mod render;
pub mod trans;
