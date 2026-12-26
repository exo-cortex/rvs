//! Blend modes — the union of everything AVS effects offer.
//!
//! Individual effects expose different subsets (and, in legacy presets,
//! different numeric encodings — the legacy codec maps those). Inside rvs
//! there is exactly one enum.

use crate::types::BufferIndex;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlendMode {
    /// Effect List only: do not use this side at all.
    Ignore,
    #[default]
    Replace,
    Additive,
    Maximum,
    Minimum,
    /// `(a + b) / 2` per channel.
    FiftyFifty,
    /// `dest - src`, clamped at 0.
    Subtractive1,
    /// `src - dest`, clamped at 0.
    Subtractive2,
    Multiply,
    Xor,
    /// `alpha·src + (1-alpha)·dest`, alpha in 0..=255.
    Adjustable(u8),
    EveryOtherPixel,
    EveryOtherLine,
    /// Mask by one of the 8 global buffers.
    Buffer {
        index: BufferIndex,
        invert: bool,
    },
}

impl BlendMode {
    /// Can many primitives drawn with this mode be applied in any order with
    /// a bit-identical result?
    ///
    /// This decides whether a GPU rasteriser may draw a superscope's lines in
    /// parallel (fixed-function blending or atomics) or must preserve the
    /// sequential draw order of the CPU code. Saturating add is
    /// order-independent because `min(255, a+b+c)` is; `FiftyFifty` and
    /// `Adjustable` are not.
    pub const fn is_order_independent(self) -> bool {
        matches!(
            self,
            BlendMode::Additive
                | BlendMode::Maximum
                | BlendMode::Minimum
                | BlendMode::Subtractive1
                | BlendMode::Xor
        )
    }

    /// Does the mode map onto wgpu fixed-function blending exactly
    /// (on an 8-bit unorm target)?
    pub const fn is_fixed_function(self) -> bool {
        matches!(
            self,
            BlendMode::Replace
                | BlendMode::Additive
                | BlendMode::Maximum
                | BlendMode::Minimum
                | BlendMode::Subtractive1
                | BlendMode::Subtractive2
        )
    }
}
