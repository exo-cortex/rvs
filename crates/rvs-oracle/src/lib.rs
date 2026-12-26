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
