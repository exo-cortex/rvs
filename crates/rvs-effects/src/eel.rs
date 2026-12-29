//! Glue between effects and `rvs-eel`: what EEL code sees of the frame, and
//! the original's double → int conversion.

use rvs_core::audio::{AudioFrame, LegacyVisData};
use rvs_core::frame::FrameTime;
use rvs_core::types::EelNum;
use rvs_eel::Host;

/// Audio and time for `getosc`, `getspec`, `gettime`.
#[derive(Debug, Clone, Copy)]
pub struct FrameHost<'a> {
    pub audio: &'a AudioFrame,
    pub time: FrameTime,
}

impl Host for FrameHost<'_> {
    fn visdata(&self) -> &LegacyVisData {
        &self.audio.legacy
    }
    fn time_ms(&self) -> EelNum {
        self.time.seconds * 1000.0
    }
}

/// C's `(int)` on x86 (MSVC `_ftol`, SSE `cvttsd2si`): truncate toward zero;
/// NaN and out-of-range values give `0x80000000` (Rust's `as` would give 0
/// or saturate, putting off-screen points on the edge).
#[expect(clippy::cast_possible_truncation, reason = "range checked")]
pub fn x86_int(v: f64) -> i32 {
    if v.is_nan() || !(-2_147_483_648.0..2_147_483_648.0).contains(&v) {
        i32::MIN
    } else {
        v as i32
    }
}

#[cfg(test)]
mod tests {
    use super::x86_int;

    #[test]
    fn int_conversion() {
        assert_eq!([x86_int(-1.9), x86_int(1.9)], [-1, 1]);
        assert_eq!(
            [x86_int(f64::NAN), x86_int(3e9), x86_int(-3e9)],
            [i32::MIN; 3]
        );
    }
}
