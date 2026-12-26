//! # rvs-gpu
//!
//! ```text
//!   FramePlan ─► fusion passes ─► Kernel graph ─► WGSL codegen ─► naga ─► pipeline
//!                (flatten lists,      (pointwise /   (cached by plan     (compiled off
//!                 drop dead nodes,     gather /       shape hash)         the render
//!                 merge LUTs, …)       stencil /                          thread)
//!                                      raster)
//! ```
//!
//! Rules (see `wiki/gpu/all-or-nothing.md`):
//! * CPU→GPU uploads per frame are fine (uniforms, vertices, tables, video).
//! * GPU→CPU readbacks never happen while rendering (only screenshots/tests).
//! * Two precision tiers: `Exact` (packed `r32uint`, integer math, matches
//!   the CPU bit for bit) and `Fast` (`rgba16float`, hardware sampling).
//!
//! Depends on `wgpu`/`naga` once the first kernel lands (not in the skeleton
//! because the build machine is offline).

/// The GPU backend marker type.
#[derive(Debug)]
pub struct Gpu;

/// How closely GPU output must match the CPU reference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Precision {
    /// Bit-identical to `rvs-effects` (integer kernels, manual bilinear).
    #[default]
    Exact,
    /// Float pipeline, hardware filtering and rasterisation. Visually equal.
    Fast,
}
