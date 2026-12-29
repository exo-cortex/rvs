//! # rvs-core
//!
//! The shared vocabulary of rvs. Everything here is plain data or a trait;
//! there is no I/O, no GPU and no audio capture in this crate.
//!
//! ```text
//!   Effect ─────────── Config (serde + Params: the schema-described settings)
//!     │
//!     ├─ prepare()  ── CPU only, never sees pixels ──►  Effect::Frame (small data)
//!     │
//!     └─ Pixels<B>  ── backend specific (Cpu, Gpu) ──►  writes the framebuffer
//! ```
//!
//! The split between `prepare` (control) and [`Pixels`] (pixel work) is the
//! central design decision; see `ARCHITECTURE.md` §3.

pub mod audio;
pub mod backend;
pub mod blend;
pub mod effect;
pub mod frame;
pub mod memory;
pub mod params;
pub mod pixel;
pub mod types;

pub use backend::{Backend, Cpu, CpuTarget, Pixels};
pub use blend::BlendMode;
pub use effect::{Config, Effect, EffectInfo, EffectKey, Group, LegacyId, Prepared, Reference};
pub use frame::{FrameCx, FrameTime, RenderState, SetupCx};
pub use params::{ParamError, ParamKind, ParamPath, ParamSpec, ParamValue, Params};
pub use pixel::{Image, Px, Rgb, Size};

use serde::{Deserialize, Serialize};

/// Stable identity of one node in a preset's effect tree.
///
/// Handed out by the engine, never reused within a session. Paths (indices)
/// shift when nodes are inserted, ids do not — the protocol addresses nodes
/// by id for exactly that reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NodeId(pub types::NodeIdRaw);
