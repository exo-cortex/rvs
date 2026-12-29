//! Blends on the CPU, as the **original AVS 2.81** computes them (the
//! reference for rendered output; sources: vis_avs' first commit,
//! `avs/vis_avs/r_defs.h`, `r_list.cpp`).
//!
//! Two families with different arithmetic:
//!
//! | | Effect List in/out ([`list_blend`]) | lines, Clear Screen "Default" ([`line_blend`]) |
//! |---|---|---|
//! | code | MMX blocks (`mmx_*blend_block`) and C macros | `BLEND_LINE`: C macros only |
//! | multiply | `(a·b) >> 8` per byte | float table `(a/255.0)·b`, colour bytes |
//! | adjustable `v` | `(src·v + dst·(255−v)) >> 8`, v weights the **new** layer | table: `t[dst][v] + t[src][255−v]`, v weights the **existing** pixel |
//! | tails | 50/50, Additive skip the last `n % 4` pixels; Multiply, Adjustable the last `n % 2` | — |
//!
//! vis_avs differs (SSE kernels, broken Every Other Line/Pixel, off-by-one
//! buffer index); see `wiki/effects/misc-meta.md`.

use std::sync::LazyLock;

use rvs_core::{BlendMode, Image, Px};

/// `g_blendtable[i][j] = (unsigned char)((i / 255.0) * (float)j)`
/// (`render.cpp:79`).
static TABLE: LazyLock<Box<[[u8; 256]; 256]>> = LazyLock::new(|| {
    let mut t = Box::new([[0u8; 256]; 256]);
    for (i, row) in t.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            #[expect(
                clippy::cast_precision_loss,
                clippy::cast_possible_truncation,
                reason = "table values 0..=255"
            )]
            {
                *v = ((i as f64 / 255.0) * j as f64) as u8;
            }
        }
    }
    t
});

/// `g_blendtable[i][j]` = `(unsigned char)((i / 255.0) * (float)j)`.
pub(crate) fn blend_table() -> &'static [[u8; 256]; 256] {
    &TABLE
}

#[inline]
fn byte(p: u32, i: u32) -> u32 {
    (p >> (8 * i)) & 0xff
}

/// Apply `op` to the bytes `0..n` of two pixels; bytes above `n` are 0.
#[inline]
fn bytes(a: Px, b: Px, n: u32, op: impl Fn(u32, u32) -> u32) -> Px {
    Px((0..n).fold(0, |out, i| {
        out | ((op(byte(a.0, i), byte(b.0, i)) & 0xff) << (8 * i))
    }))
}

/// `BLEND`: saturating add of all four bytes.
fn add(a: Px, b: Px) -> Px {
    bytes(a, b, 4, |x, y| (x + y).min(0xff))
}

/// `BLEND_AVG`: halves added, the low bit of each byte dropped.
pub(crate) fn avg(a: Px, b: Px) -> Px {
    Px(((a.0 >> 1) & 0x7f7f_7f7f) + ((b.0 >> 1) & 0x7f7f_7f7f))
}

/// `BLEND_SUB(a, b)`: `a − b` per byte, all four, clamped at 0.
fn sub(a: Px, b: Px) -> Px {
    bytes(a, b, 4, u32::saturating_sub)
}

/// `BLEND_MAX` / `BLEND_MIN`: colour bytes only, top byte 0.
pub(crate) fn max(a: Px, b: Px) -> Px {
    bytes(a, b, 3, u32::max)
}

fn min(a: Px, b: Px) -> Px {
    bytes(a, b, 3, u32::min)
}

/// MMX `pmullw` + `psrlw 8`: `(a·b) >> 8` per byte, all four.
fn mul_mmx(a: Px, b: Px) -> Px {
    bytes(a, b, 4, |x, y| (x * y) >> 8)
}

/// MMX adjustable blend (`mmx_adjblend_block`, `BLEND_ADJ`): `v` weights `a`.
pub(crate) fn adj_mmx(a: Px, b: Px, v: u32) -> Px {
    let v = v.min(255);
    bytes(a, b, 4, |x, y| (x * v + y * (255 - v)) >> 8)
}

/// MMX `BLEND4` (`r_defs.h:328`): bilinear sample with 8-bit weights `fx`,
/// `fy` from `src[i]`, `src[i+1]`, `src[i+w]`, `src[i+w+1]`. Unlike the C
/// fallback (one table weight per corner), MMX blends the two rows first,
/// then those, each with `>> 8` and weights `255 − f` / `f` (so even
/// `f = 0` darkens slightly: `mmx_blend4_revn` is 0xff, not 0x100).
pub(crate) fn blend4_mmx(src: &[Px], i: usize, w: usize, fx: u32, fy: u32) -> Px {
    let get = |k: usize| src.get(k).map_or(0, |p| p.0);
    let (p0, p1, p2, p3) = (get(i), get(i + 1), get(i + w), get(i + w + 1));
    let mut out = 0;
    for s in [0, 8, 16, 24] {
        let c = |p: u32| (p >> s) & 0xff;
        let r0 = (c(p0) * (255 - fx) + c(p1) * fx) >> 8;
        let r1 = (c(p2) * (255 - fx) + c(p3) * fx) >> 8;
        out |= (((r0 * (255 - fy) + r1 * fy) >> 8) & 0xff) << s;
    }
    Px(out)
}

/// MMX `BLEND4_16` (`r_defs.h:412`): [`blend4_mmx`] at 16.16 `xp`, `yp`.
pub(crate) fn blend4_16_mmx(src: &[Px], i: usize, w: usize, xp: i32, yp: i32) -> Px {
    let f = |v: i32| ((v >> 8) & 0xff).cast_unsigned();
    blend4_mmx(src, i, w, f(xp), f(yp))
}

/// `dst = mode(src, dst)` over whole buffers: the Effect List's input and
/// output blends (`r_list.cpp:576`, `:756`). `src` is the layer being
/// blended in (`tfb`), `dst` the destination (`o`).
pub fn list_blend(
    mode: BlendMode,
    src: &[Px],
    dst: &mut [Px],
    width: usize,
    buffers: &[Option<Image>],
) {
    debug_assert_eq!(src.len(), dst.len());
    let n = dst.len();
    let each = |dst: &mut [Px], len: usize, f: &dyn Fn(Px, Px) -> Px| {
        for (d, &s) in dst[..len].iter_mut().zip(src) {
            *d = f(s, *d);
        }
    };
    match mode {
        BlendMode::Ignore => {}
        BlendMode::Replace => dst.copy_from_slice(src),
        BlendMode::FiftyFifty => each(dst, n / 4 * 4, &avg),
        BlendMode::Additive => each(dst, n / 4 * 4, &add),
        BlendMode::Maximum => each(dst, n, &|s, d| max(d, s)),
        BlendMode::Minimum => each(dst, n, &|s, d| min(d, s)),
        BlendMode::Subtractive1 => each(dst, n, &|s, d| sub(d, s)),
        BlendMode::Subtractive2 => each(dst, n, &sub),
        BlendMode::Xor => each(dst, n, &|s, d| Px(s.0 ^ d.0)),
        BlendMode::Multiply => each(dst, n / 2 * 2, &mul_mmx),
        BlendMode::Adjustable(v) => each(dst, n / 2 * 2, &|s, d| adj_mmx(s, d, u32::from(v))),
        BlendMode::EveryOtherLine => {
            // Rows 0, 2, 4, …: `h / 2` copies.
            if let Some(rows) = n.checked_div(width) {
                for pair in 0..rows / 2 {
                    let r = pair * 2 * width;
                    dst[r..r + width].copy_from_slice(&src[r..r + width]);
                }
            }
        }
        BlendMode::EveryOtherPixel => {
            // Checkerboard, `w / 2` pixels per row starting at 0 or 1.
            if width > 0 {
                for (y, (d_row, s_row)) in dst.chunks_mut(width).zip(src.chunks(width)).enumerate()
                {
                    for k in 0..width / 2 {
                        let x = (y & 1) + 2 * k;
                        d_row[x] = s_row[x];
                    }
                }
            }
        }
        BlendMode::Buffer { index, invert } => {
            if let Some(Some(mask)) = buffers.get(usize::from(index))
                && mask.data.len() == n
            {
                for ((d, &s), &m) in dst.iter_mut().zip(src).zip(&mask.data) {
                    *d = adj_mmx(s, *d, depth(m, invert));
                }
            }
        }
    }
}

/// `depthof` (`r_list.cpp:349`): brightest colour byte, optionally inverted.
fn depth(c: Px, invert: bool) -> u32 {
    let r = byte(c.0, 0).max(byte(c.0, 1)).max(byte(c.0, 2));
    if invert { 255 - r } else { r }
}

/// One pixel with the line blend mode (`BLEND_LINE`, `r_defs.h:267`):
/// `dst` is the existing pixel, `color` the one being drawn.
pub fn line_blend(mode: BlendMode, dst: Px, color: Px) -> Px {
    let t = &**TABLE;
    match mode {
        BlendMode::Additive => add(dst, color),
        BlendMode::Maximum => max(dst, color),
        BlendMode::FiftyFifty => avg(dst, color),
        BlendMode::Subtractive1 => sub(dst, color),
        BlendMode::Subtractive2 => sub(color, dst),
        BlendMode::Multiply => bytes(dst, color, 3, |x, y| u32::from(t[x as usize][y as usize])),
        BlendMode::Adjustable(v) => {
            let v = usize::from(v);
            bytes(dst, color, 3, |x, y| {
                u32::from(t[x as usize][v]) + u32::from(t[y as usize][255 - v])
            })
        }
        BlendMode::Xor => Px(dst.0 ^ color.0),
        BlendMode::Minimum => min(dst, color),
        _ => color,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(mode: BlendMode, s: u32, d: u32) -> u32 {
        // Four pixels so the MMX block loops cover them.
        let mut dst = [Px(d); 4];
        list_blend(mode, &[Px(s); 4], &mut dst, 4, &[]);
        dst[0].0
    }

    #[test]
    fn list_blends() {
        assert_eq!(
            list(BlendMode::Additive, 0x00f0_1020, 0x0020_f010),
            0x00ff_ff30
        );
        assert_eq!(
            list(BlendMode::FiftyFifty, 0x00ff_0101, 0x00ff_0303),
            0x00fe_0101
        );
        assert_eq!(
            list(BlendMode::Subtractive1, 0x0010_2030, 0x0020_1040),
            0x0010_0010
        );
        assert_eq!(
            list(BlendMode::Multiply, 0x00ff_8000, 0x00ff_80ff),
            0x00fe_4000
        );
        // v weights the new layer; v = 0 darkens the destination slightly.
        assert_eq!(
            list(BlendMode::Adjustable(0), 0x00ff_ffff, 0x0080_4020),
            0x007f_3f1f
        );
        assert_eq!(
            list(BlendMode::Maximum, 0x1100_0001, 0x2200_0100),
            0x0000_0101
        );
    }

    #[test]
    fn mmx_tails_stay_untouched() {
        let mut dst = [Px(0); 7];
        list_blend(BlendMode::Additive, &[Px(1); 7], &mut dst, 7, &[]);
        assert_eq!(dst.map(|p| p.0), [1, 1, 1, 1, 0, 0, 0]);
    }

    #[test]
    fn every_other_line_and_pixel() {
        let src = [Px(1); 12];
        let mut dst = [Px(0); 12];
        list_blend(BlendMode::EveryOtherLine, &src, &mut dst, 4, &[]); // 4×3: only row 0 (3 / 2 = 1 pair)
        assert_eq!(dst.map(|p| p.0), [1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0]);
        let mut dst = [Px(0); 12];
        list_blend(BlendMode::EveryOtherPixel, &src, &mut dst, 4, &[]);
        assert_eq!(dst.map(|p| p.0), [1, 0, 1, 0, 0, 1, 0, 1, 1, 0, 1, 0]);
    }

    #[test]
    fn buffer_mask() {
        let mask = Image {
            size: rvs_core::Size { w: 2, h: 1 },
            data: vec![Px(0x0000_ff00); 2],
        };
        let mut dst = [Px(0x0010_1010); 2];
        list_blend(
            BlendMode::Buffer {
                index: 0,
                invert: false,
            },
            &[Px(0x00ff_ffff); 2],
            &mut dst,
            2,
            &[Some(mask)],
        );
        assert_eq!(dst[0].0, 0x00fe_fefe);
    }

    #[test]
    fn line_blends_use_the_float_table() {
        // (255/255.0)·128 = 128; (128/255.0)·255 = 128.
        assert_eq!(
            line_blend(BlendMode::Multiply, Px(0x00ff_ff80), Px(0x0080_80ff)).0,
            0x0080_8080
        );
        // Adjustable 255 keeps the existing pixel.
        assert_eq!(
            line_blend(BlendMode::Adjustable(255), Px(0x0012_3456), Px(0x00ff_ffff)).0,
            0x0012_3456
        );
        assert_eq!(line_blend(BlendMode::Replace, Px(1), Px(2)).0, 2);
    }
}
