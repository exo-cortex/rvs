//! # rvs-effects
//!
//! One module per legacy effect, grouped like the AVS menu:
//!
//! ```text
//! rvs-effects/src
//! ├── render/   superscope, simple, dot_plane, ring, text, picture, …
//! ├── trans/    movement, dynamic_movement, blur, water, color_map, …
//! ├── misc/     buffer_save, custom_bpm, set_render_mode, global_vars, …
//! └── meta/     effect_list, root
//! ```
//!
//! Each module provides `impl Effect` (control) and `impl Pixels<Cpu>`.
//! The CPU impls are the *reference*: golden-frame tests compare them to
//! vis_avs (`rvs-oracle`), and GPU impls are compared to them.
//!
//! Status and porting notes per effect: `wiki/effects/`.
