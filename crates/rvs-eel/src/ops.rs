//! Numeric semantics of WDL-EEL2's x86 code generator
//! (`vis_avs/avs/3rdparty/WDL-EEL2/eel2/asm-nseel-x86-gcc.c`), on IEEE f64
//! (`wiki/decisions/0003`). Where x87 behaviour is observable beyond the
//! last bit (NaN in comparisons, integer conversion, the assignment flush),
//! it is kept.

use rvs_core::audio::{LEGACY_LEN, LegacyVisData};
use rvs_core::types::EelNum;

/// `NSEEL_CLOSEFACTOR` (`ns-eel-int.h:101`).
pub const CLOSE_FACTOR: EelNum = 0.00001;

/// Truthiness (`nseel_asm_fptobool`): |x| ≥ 0.00001; NaN is false.
pub fn truthy(x: EelNum) -> bool {
    x.abs() >= CLOSE_FACTOR
}

pub fn from_bool(b: bool) -> EelNum {
    if b { 1.0 } else { 0.0 }
}

/// Every store through `=`, `+=`, … (`nseel_asm_assign`, `*_op`): a value
/// whose exponent field is 0, 1 or 0x7ff (denormals, the smallest normals,
/// ±inf, NaN) is stored as +0.
pub fn flush(x: EelNum) -> EelNum {
    let exponent = (x.to_bits() >> 52) & 0x7ff;
    if exponent <= 1 || exponent == 0x7ff {
        0.0
    } else {
        x
    }
}

/// x87 `fistp` with the default control word: round half to even; NaN and
/// out-of-range give the "integer indefinite" `i32::MIN`.
pub fn fistp32(x: EelNum) -> i32 {
    let r = x.round_ties_even();
    if (-2_147_483_648.0..=2_147_483_647.0).contains(&r) {
        r as i32
    } else {
        i32::MIN
    }
}

/// 64-bit `fistpll`, as used by `|`, `&`, `~`.
pub fn fistp64(x: EelNum) -> i64 {
    let r = x.round_ties_even();
    // 2^63 is not representable as i64; anything ≥ it is out of range.
    if (-9_223_372_036_854_775_808.0..9_223_372_036_854_775_808.0).contains(&r) {
        r as i64
    } else {
        i64::MIN
    }
}

/// C `(int)x` / `fisttp`: truncation; out of range gives `i32::MIN` (x86).
pub fn trunc_i32(x: EelNum) -> i32 {
    let t = x.trunc();
    if (-2_147_483_648.0..=2_147_483_647.0).contains(&t) {
        t as i32
    } else {
        i32::MIN
    }
}

/// Memory index (`_asm_megabuf`): `fistp(x + 0.00001)`, compared unsigned,
/// so negative indices are out of range.
pub fn mem_index(x: EelNum) -> u32 {
    fistp32(x + CLOSE_FACTOR).cast_unsigned()
}

/// `==` (`nseel_asm_equal`): within 0.00001; NaN counts as equal.
#[expect(
    clippy::neg_cmp_op_on_partial_ord,
    reason = "NaN must compare equal, as on x87"
)]
pub fn eq(a: EelNum, b: EelNum) -> bool {
    !((a - b).abs() >= CLOSE_FACTOR)
}

/// `>` / `<` (`nseel_asm_above`): NaN compares true **(verify operand order)**.
#[expect(
    clippy::neg_cmp_op_on_partial_ord,
    reason = "NaN must compare true, as on x87"
)]
pub fn gt(a: EelNum, b: EelNum) -> bool {
    !(a <= b)
}

/// `>=` / `<=` (`nseel_asm_beloweq`): NaN compares false.
pub fn ge(a: EelNum, b: EelNum) -> bool {
    a >= b
}

/// `%` (`nseel_asm_mod`): |a| mod |b| on 32-bit unsigned integers; 0 if b is 0.
pub fn modulo(a: EelNum, b: EelNum) -> EelNum {
    let a = fistp32(a.abs()).cast_unsigned();
    let b = fistp32(b.abs()).cast_unsigned();
    if b == 0 {
        0.0
    } else {
        EelNum::from((a % b).cast_signed())
    }
}

/// `<<` (`nseel_asm_shl`): 32-bit, shift count masked to 5 bits like `shl %cl`.
pub fn shl(a: EelNum, b: EelNum) -> EelNum {
    EelNum::from(fistp32(a).wrapping_shl(fistp32(b).cast_unsigned()))
}

/// `>>` (`nseel_asm_shr`): arithmetic shift.
pub fn shr(a: EelNum, b: EelNum) -> EelNum {
    EelNum::from(fistp32(a).wrapping_shr(fistp32(b).cast_unsigned()))
}

/// `|`, `&`, `~` (`nseel_asm_or` etc.): on 64-bit integers.
#[expect(clippy::cast_precision_loss, reason = "fildll rounds the same way")]
pub fn bitwise(a: EelNum, b: EelNum, op: fn(i64, i64) -> i64) -> EelNum {
    op(fistp64(a), fistp64(b)) as EelNum
}

/// `sign` (`nseel_asm_sign`): tests the value rounded to f32, so values that
/// underflow f32 are returned unchanged.
pub fn sign(x: EelNum) -> EelNum {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the asm stores as f32 (fsts)"
    )]
    let bits = (x as f32).to_bits();
    if bits.trailing_zeros() >= 31 {
        x
    } else if bits & 0x8000_0000 != 0 {
        -1.0
    } else {
        1.0
    }
}

/// `invsqrt` (`nseel_asm_invsqrt`): the 0x5f3759df approximation with one
/// Newton step.
pub fn invsqrt(x: EelNum) -> EelNum {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the asm stores as f32 (fsts)"
    )]
    let i = (x as f32).to_bits().cast_signed();
    let y = EelNum::from(f32::from_bits((0x5f37_59df - (i >> 1)).cast_unsigned()));
    ((x * -0.5) * y * y + 1.5) * y
}

/// `rand(x)` in compat mode (`nseel-cfunc.c:105`): `genrand % (int)max(floor(x), 1)`.
pub fn rand(x: EelNum, next_u32: u32) -> EelNum {
    let max = x.floor().max(1.0);
    EelNum::from(next_u32 % trunc_i32(max).cast_unsigned())
}

/// `sigmoid` (EEL1, `nseel-compiler.c:495`).
pub fn sigmoid(x: EelNum, constraint: EelNum) -> EelNum {
    let t = 1.0 + libm::exp(-x * constraint);
    if t.abs() > CLOSE_FACTOR { 1.0 / t } else { 0.0 }
}

/// `band` / `bor` (EEL1): both operands evaluated, strict `>`.
pub fn band(a: EelNum, b: EelNum) -> EelNum {
    from_bool(a.abs() > CLOSE_FACTOR && b.abs() > CLOSE_FACTOR)
}

pub fn bor(a: EelNum, b: EelNum) -> EelNum {
    from_bool(a.abs() > CLOSE_FACTOR || b.abs() > CLOSE_FACTOR)
}

/// `getvis` (`vis_avs/avs/vis_avs/avs_eelif.cpp:62`): average of a band of
/// 8-bit samples. `waveform` selects signed samples (the `xorv = 128` case).
fn getvis(
    data: &[[u8; LEGACY_LEN]; 2],
    waveform: bool,
    band: EelNum,
    width: EelNum,
    channel: EelNum,
) -> EelNum {
    #[expect(clippy::cast_possible_wrap, reason = "576")]
    let len = LEGACY_LEN as i32;
    let mut bc = trunc_i32(band * EelNum::from(len));
    let mut bw = trunc_i32(width * EelNum::from(len));
    let ch = trunc_i32(channel + 0.5);
    if !(0..=2).contains(&ch) {
        return 0.0;
    }
    bw = bw.max(1);
    bc -= bw / 2;
    if bc < 0 {
        bw += bc;
        bc = 0;
    }
    bc = bc.min(len - 1);
    if bc + bw > len {
        bw = len - bc;
    }
    let sample = |c: usize, i: i32| {
        let v = data[c][i as usize];
        if waveform {
            i32::from(v.cast_signed())
        } else {
            i32::from(v)
        }
    };
    let range = bc..bc + bw.max(0);
    let bw = EelNum::from(bw);
    if ch == 0 {
        let accum: i32 = range.map(|i| sample(0, i) + sample(1, i)).sum();
        EelNum::from(accum) / (bw * 255.0)
    } else {
        let c = (ch - 1) as usize;
        let accum: i32 = range.map(|i| sample(c, i)).sum();
        EelNum::from(accum) / (bw * 127.5)
    }
}

pub fn getspec(vis: &LegacyVisData, band: EelNum, width: EelNum, channel: EelNum) -> EelNum {
    getvis(&vis.spectrum, false, band, width, channel) * 0.5
}

pub fn getosc(vis: &LegacyVisData, band: EelNum, width: EelNum, channel: EelNum) -> EelNum {
    let wave = vis.waveform.map(|c| c.map(i8::cast_unsigned));
    getvis(&wave, true, band, width, channel)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assignment_flush() {
        assert_eq!(flush(1.0 / 0.0), 0.0);
        assert_eq!(flush(EelNum::NAN), 0.0);
        assert_eq!(flush(5e-324), 0.0);
        assert_eq!(flush(EelNum::MIN_POSITIVE), 0.0); // exponent field 1
        assert_eq!(
            flush(EelNum::MIN_POSITIVE * 2.0),
            EelNum::MIN_POSITIVE * 2.0
        ); // field 2
        assert_eq!(flush(-3.5), -3.5);
    }

    #[test]
    fn integer_ops() {
        assert_eq!(fistp32(2.5), 2);
        assert_eq!(fistp32(3.5), 4);
        assert_eq!(fistp32(1e10), i32::MIN);
        assert_eq!(modulo(-7.0, 3.0), 1.0);
        assert_eq!(modulo(7.4, 0.2), 0.0);
        assert_eq!(shl(1.0, 33.0), 2.0);
        assert_eq!(shr(-8.0, 1.0), -4.0);
        assert_eq!(bitwise(5.0, 3.0, |a, b| a | b), 7.0);
        assert_eq!(mem_index(-0.3), 0); // rounds to 0, in range
        assert_eq!(mem_index(-1.0), u32::MAX);
    }

    #[test]
    fn comparisons_and_nan() {
        assert!(eq(1.0, 1.000_001) && !eq(1.0, 1.1) && eq(EelNum::NAN, 0.0));
        assert!(gt(EelNum::NAN, 0.0) && !ge(EelNum::NAN, 0.0));
        assert!(!truthy(0.000_001) && truthy(0.5) && !truthy(EelNum::NAN));
    }

    #[test]
    fn sign_and_invsqrt() {
        assert_eq!(sign(-0.3), -1.0);
        assert_eq!(sign(1e-50), 1e-50); // underflows f32
        assert!((invsqrt(4.0) - 0.5).abs() < 0.002);
    }

    #[test]
    fn getvis_center_and_channels() {
        let mut vis = LegacyVisData::default();
        vis.spectrum[0] = [255; LEGACY_LEN];
        vis.waveform[1] = [-64; LEGACY_LEN];
        assert!((getspec(&vis, 0.5, 0.1, 1.0) - 1.0).abs() < 1e-12);
        assert!((getspec(&vis, 0.5, 0.1, 0.0) - 0.5).abs() < 1e-12);
        assert!((getosc(&vis, 0.5, 0.1, 2.0) + 64.0 / 127.5).abs() < 1e-12);
        assert_eq!(getosc(&vis, 0.5, 0.1, 3.0), 0.0);
    }
}
