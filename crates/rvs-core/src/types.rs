//! Domain number types — the one place where widths are decided.
//!
//! vis_avs stores most parameters as `int64_t` / `double` on purpose, so that
//! no value range is ever artificially capped. rvs keeps that *policy* but
//! names each domain, so the width can be changed here without touching the
//! rest of the code base.
//!
//! Rules:
//! * Aliases (`type X = …`) are for **widths**: they stay freely convertible
//!   and cost nothing. Changing one is a one-line edit plus a recompile.
//! * Newtypes (`struct X(…)`) are for **identities** that must never be mixed
//!   up with plain numbers (e.g. [`NodeId`](crate::NodeId)). They wrap an
//!   alias from this file.
//! * Values with fixed external meaning are *not* configurable and say so:
//!   the legacy pixel layout and EEL's number type.
//!
//! Nothing in rvs assumes a 32-bit target. 64-bit native is the primary
//! build; 32-bit builds should work because nothing here depends on
//! `usize` width (vis_avs was 32-bit-only mainly due to inline `__asm`).

/// Integer parameter values (ranges, counts, select indices on the wire).
/// Signed: legacy ranges go negative (e.g. Roto Blitter rotate −32..32).
pub type AvsInt = i64;

/// Float parameter values.
pub type AvsFloat = f64;

/// Index into a list parameter. Signed on purpose: negative counts from the
/// end (`-1` = last), matching the vis_avs editor API.
pub type ListIndex = i64;

/// Screen/framebuffer coordinates and sizes. `u16` would cap at 65 535 px.
pub type ScreenCoordinate = u32;

/// One colour channel of a legacy framebuffer pixel.
pub type ColorIntensity = u8;

/// Raw representation of [`NodeId`](crate::NodeId).
pub type NodeIdRaw = u64;

/// Index of one of the global buffers used by Buffer Save, Dynamic Movement, etc.
pub type BufferIndex = u8;

/// Number of global buffers. Legacy AVS has 8; raising it only matters for
/// modern presets.
pub const GLOBAL_BUFFERS: usize = 8;

/// **Fixed — do not change.** EEL2 numbers. Preset code relies on f64
/// semantics (precision, `==` with epsilon, integer ops on doubles).
pub type EelNum = f64;

/// **Fixed — do not change.** Bit layout of a legacy pixel, `0x00RRGGBB`.
/// High-precision pipelines use other formats (see `wiki/gpu/exactness.md`),
/// not a wider `Px`.
pub type PxRaw = u32;
