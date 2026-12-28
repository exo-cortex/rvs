//! Whole-buffer blends on the CPU, as vis_avs computes them.
//!
//! vis_avs is built with `SIMD_MODE_X86_SSE`, so full-buffer blends run the
//! `*_x86v128` kernels of `vis_avs/avs/vis_avs/blend.cpp`, not the plain C
//! ones. They differ where it shows:
//!
//! | mode | SSE (used here) | C fallback (used by `*_1px`, i.e. line drawing) |
//! |---|---|---|
//! | multiply | `(a·b) >> 8` per byte | `(a·b) / 255` LUT, and only the blue byte survives (`uint8_t` result) |
//! | adjustable | `sat16(a·v + b·(255−v)) >> 8` | LUT `/255` per term |
//! | buffer | mask = max of all 4 bytes, alpha byte keeps `b·255>>8` | mask = max of r, g, b |
//!
//! All SSE kernels work on all four bytes of a pixel, including the unused
//! top byte; it is kept here so outputs match bit for bit.

use rvs_core::{BlendMode, Image, Px};

/// Apply one byte operation to all four bytes of two pixels.
#[inline]
fn per_byte(a: Px, b: Px, op: impl Fn(u32, u32) -> u32) -> Px {
    let mut out = 0;
    for shift in [0, 8, 16, 24] {
        out |= (op((a.0 >> shift) & 0xff, (b.0 >> shift) & 0xff) & 0xff) << shift;
    }
    Px(out)
}

/// `blend_adjustable_rgb0_8_x86v128`: `_mm_adds_epu16(a·v, b·(v^0xff)) >> 8`.
#[inline]
fn adjustable(a: Px, b: Px, v: u32) -> Px {
    let iv = v ^ 0xff;
    per_byte(a, b, |x, y| (x * v + y * iv).min(0xffff) >> 8)
}

/// `blend_buffer_rgb0_8_x86v128`: lerp by the brightest byte of `mask`.
#[expect(clippy::many_single_char_names, reason = "names follow the SSE kernel")]
#[inline]
fn buffer(a: Px, b: Px, mask: Px, invert: bool) -> Px {
    let m = mask.0;
    let v = (m & 0xff)
        .max((m >> 8) & 0xff)
        .max((m >> 16) & 0xff)
        .max(m >> 24);
    // Colour bytes get v, the top byte gets 0 (the shuffle zeroes it).
    let (v, v_top) = if invert { (v ^ 0xff, 0xff) } else { (v, 0) };
    let mut out = 0;
    for shift in [0, 8, 16, 24] {
        let w = if shift == 24 { v_top } else { v };
        let x = (a.0 >> shift) & 0xff;
        let y = (b.0 >> shift) & 0xff;
        out |= (((x * w + y * (w ^ 0xff)) & 0xffff) >> 8) << shift;
    }
    Px(out)
}

/// `dst = mode(src, dst)` over whole buffers, as the Effect List blends its
/// input and output (`e_effectlist.cpp:318`, `:483`). `Ignore` does nothing.
///
/// `src` is the "src1" side of vis_avs' kernels (the layer being blended
/// in), `dst` the "src2"/destination side.
pub fn blend_buffers(
    mode: BlendMode,
    src: &[Px],
    dst: &mut [Px],
    width: usize,
    buffers: &[Option<Image>],
) {
    debug_assert_eq!(src.len(), dst.len());
    let zip = |dst: &mut [Px], f: &dyn Fn(Px, Px) -> Px| {
        for (d, &s) in dst.iter_mut().zip(src) {
            *d = f(s, *d);
        }
    };
    match mode {
        BlendMode::Ignore => {}
        // blend_every_other_line copies every row (its loop steps one row at
        // a time), so in vis_avs it is the same as Replace.
        BlendMode::Replace | BlendMode::EveryOtherLine => dst.copy_from_slice(src),
        BlendMode::Additive => zip(dst, &|s, d| per_byte(s, d, |x, y| (x + y).min(0xff))),
        BlendMode::Maximum => zip(dst, &|s, d| per_byte(s, d, u32::max)),
        BlendMode::Minimum => zip(dst, &|s, d| per_byte(s, d, u32::min)),
        BlendMode::FiftyFifty => zip(dst, &|s, d| per_byte(s, d, |x, y| (x >> 1) + (y >> 1))),
        // blend_sub_src1_from_src2: dst − src; Subtractive2: src − dst.
        BlendMode::Subtractive1 => zip(dst, &|s, d| per_byte(s, d, |x, y| y.saturating_sub(x))),
        BlendMode::Subtractive2 => zip(dst, &|s, d| per_byte(s, d, u32::saturating_sub)),
        BlendMode::Multiply => zip(dst, &|s, d| per_byte(s, d, |x, y| (x * y) >> 8)),
        BlendMode::Xor => zip(dst, &|s, d| Px(s.0 ^ d.0)),
        BlendMode::Adjustable(v) => zip(dst, &|s, d| adjustable(s, d, u32::from(v))),
        BlendMode::EveryOtherPixel => every_other_pixel(src, dst, width),
        BlendMode::Buffer { index, invert } => {
            if let Some(Some(mask)) = buffers.get(usize::from(index))
                && mask.data.len() == dst.len()
            {
                for ((d, &s), &m) in dst.iter_mut().zip(src).zip(&mask.data) {
                    *d = buffer(s, *d, m, invert);
                }
            }
        }
    }
}

/// `blend_every_other_pixel` (`blend.cpp:521`), pointer walk included: the
/// pointers advance by 2 *before* each copy and are never reset per row,
/// so the pattern starts at index 2 and drifts by one each odd row. Writes
/// past the end (undefined in C) are skipped.
fn every_other_pixel(src: &[Px], dst: &mut [Px], width: usize) {
    if width == 0 {
        return;
    }
    let rows = dst.len() / width;
    let mut i = 0usize;
    let mut odd = 0usize;
    for _ in 0..rows {
        i += odd;
        let mut l = odd;
        while l < width {
            i += 2;
            if i < dst.len() {
                dst[i] = src[i];
            }
            l += 2;
        }
        odd ^= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(mode: BlendMode, s: u32, d: u32) -> u32 {
        let mut dst = [Px(d)];
        blend_buffers(mode, &[Px(s)], &mut dst, 1, &[]);
        dst[0].0
    }

    #[test]
    fn sse_kernels() {
        assert_eq!(
            one(BlendMode::Additive, 0x00f0_1020, 0x0020_f010),
            0x00ff_ff30
        );
        assert_eq!(
            one(BlendMode::FiftyFifty, 0x00ff_0101, 0x00ff_0303),
            0x00fe_0101
        );
        assert_eq!(
            one(BlendMode::Subtractive1, 0x0010_2030, 0x0020_1040),
            0x0010_0010
        );
        assert_eq!(
            one(BlendMode::Multiply, 0x00ff_8000, 0x00ff_80ff),
            0x00fe_4000
        );
        // v = 255 keeps src almost unchanged: (x·255 + y·0) >> 8.
        assert_eq!(
            one(BlendMode::Adjustable(255), 0x00ff_8040, 0x0000_0000),
            0x00fe_7f3f
        );
        assert_eq!(
            one(BlendMode::Adjustable(0), 0x00ff_ffff, 0x0080_4020),
            0x007f_3f1f
        );
    }

    #[test]
    fn buffer_mask_uses_brightest_byte() {
        let mask = Image {
            size: rvs_core::Size { w: 1, h: 1 },
            data: vec![Px(0x0000_ff00)],
        };
        let mut dst = [Px(0x0010_1010)];
        blend_buffers(
            BlendMode::Buffer {
                index: 0,
                invert: false,
            },
            &[Px(0x00ff_ffff)],
            &mut dst,
            1,
            &[Some(mask)],
        );
        assert_eq!(dst[0].0, 0x00fe_fefe);
    }

    #[test]
    fn every_other_pixel_walk() {
        let src = [Px(1); 8];
        let mut dst = [Px(0); 8];
        every_other_pixel(&src, &mut dst, 4); // 4×2
        let got: Vec<u32> = dst.iter().map(|p| p.0).collect();
        // Row 0 writes 2, 4; row 1 starts at 5 and writes 7 (9 is out of range).
        assert_eq!(got, [0, 0, 1, 0, 1, 0, 0, 1]);
    }
}
