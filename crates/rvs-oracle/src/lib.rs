//! # rvs-oracle (dev only)
//!
//! Loads vis_avs' `libavs.so` and renders a preset with scripted audio and
//! beats, producing reference frames. The golden-frame test suite compares:
//!
//! ```text
//!   libavs (C++) ══ rvs Cpu ══ rvs Gpu(Exact)      bit-identical
//!                              rvs Gpu(Fast)       within tolerance (PSNR)
//! ```
//!
//! Needs `unsafe` (FFI) and therefore opts out of the workspace lint.
//!
//! Today it provides [`eel`]: vis_avs' WDL-EEL2, compiled by `build.rs` for
//! 32-bit x86 only (`cargo test -p rvs-oracle --target i686-unknown-linux-gnu`).

#[cfg(eel_oracle)]
pub mod eel;
