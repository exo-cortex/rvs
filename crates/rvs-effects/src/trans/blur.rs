//! Blur (original `r_blur.cpp`, vis_avs `e_blur.cpp`): a 3×3 cross stencil
//! with per-byte integer weights, out of place (writes the back buffer and
//! swaps).
//!
//! Weights on the centre `c` and the neighbours `l r u d`; `/n` is a per-byte
//! shift (`DIV_n`, low bits dropped *before* summing), `+k` is added to every
//! byte when rounding up:
//!
//! | level | corner | top/bottom row | left/right column | interior |
//! |---|---|---|---|---|
//! | light | c/2+c/4+h/8+v/8 +3 | c/2+c/8+l/8+r/8+v/8 +4 | c/2+c/8+h/8+u/8+d/8 +4 | c/2+c/4+(l+r+u+d)/16 +5 |
//! | medium | c/2+h/4+v/4 +2 | c/4+l/4+r/4+v/4 +3 | c/4+h/4+u/4+d/4 +3 | c/2+(l+r+u+d)/8 +4 |
//! | heavy | h/2+v/2 +1 | l/4+r/4+v/2 +2 | h/2+u/4+d/4 +2 | (l+r+u+d)/4 +3 |
//!
//! (`h` / `v`: the one horizontal / vertical neighbour that exists.) The
//! original runs the interior in MMX with the same arithmetic; only its
//! 64-bit shifts leak one bit into the unused top byte, which rvs ignores.

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px};
use serde::{Deserialize, Serialize};

use crate::codec::Payload;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BlurLevel {
    Light,
    #[default]
    Medium,
    Heavy,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BlurRound {
    #[default]
    Down,
    Up,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BlurConfig {
    pub level: BlurLevel,
    pub round: BlurRound,
}

const SCHEMA: &[ParamSpec] = &[
    ParamSpec {
        key: "level",
        label: "Blur",
        help: None,
        kind: ParamKind::Select {
            options: &["Light", "Medium", "Heavy"],
        },
        group: None,
    },
    ParamSpec {
        key: "round",
        label: "Round",
        help: None,
        kind: ParamKind::Select {
            options: &["Down", "Up"],
        },
        group: None,
    },
];
rvs_core::impl_params_via_serde!(BlurConfig, SCHEMA);

impl BlurConfig {
    /// `load_config` (`r_blur.cpp:70`): `enabled` doubles as the level
    /// (0 off, 1 medium, 2 light, 3 heavy, anything else medium), then
    /// `roundmode` (non-zero rounds up).
    pub fn from_legacy(data: &[u8]) -> (Self, bool) {
        let mut p = Payload::new(data);
        let level = p.i32().unwrap_or(1);
        let round = if p.i32().unwrap_or(0) != 0 {
            BlurRound::Up
        } else {
            BlurRound::Down
        };
        let level = match level {
            2 => BlurLevel::Light,
            3 => BlurLevel::Heavy,
            _ => BlurLevel::Medium,
        };
        (BlurConfig { level, round }, level_enabled(data))
    }
}

fn level_enabled(data: &[u8]) -> bool {
    Payload::new(data).i32().is_none_or(|v| v != 0)
}

/// `DIV_n`: every byte shifted right by `n`.
#[inline]
fn d(x: Px, n: u32) -> u32 {
    let low_bits = ((1u32 << n) - 1) * 0x0101_0100;
    (x.0 & !low_bits) >> n
}

#[derive(Debug)]
pub struct Blur;

impl Effect for Blur {
    type Config = BlurConfig;
    type Frame = BlurConfig;

    const INFO: EffectInfo = EffectInfo {
        key: "trans/blur",
        group: Group::Trans,
        name: "Blur",
        help: "Blurs the frame (light, medium or heavy).",
        legacy: Some(LegacyId::Builtin(6)),
        reference: rvs_core::Reference::Original("r_blur.cpp"),
        can_have_children: false,
    };

    fn new(_: &BlurConfig, _: &mut SetupCx<'_>) -> Self {
        Blur
    }

    fn prepare(&mut self, c: &BlurConfig, cx: &mut FrameCx<'_>) -> Prepared<BlurConfig> {
        if cx.preinit {
            Prepared::Passthrough
        } else {
            Prepared::Render(c.clone())
        }
    }
}

impl Pixels<Cpu> for Blur {
    type State = ();
    fn create_state(_: &BlurConfig, _: &mut rvs_core::backend::CpuDevice) {}

    fn render((): &mut (), c: &BlurConfig, target: &mut CpuTarget<'_>) {
        let (w, h) = (target.size.w as usize, target.size.h as usize);
        // The original reads outside the frame below 2×2; do nothing instead.
        if w < 2 || h < 2 {
            return;
        }
        let (src, dst) = target.src_dst();
        blur(c, src, dst, w, h);
        target.swap();
    }
}

/// One stencil: centre and up to four neighbours → output pixel.
type Kernel = fn(Px, Px, Px, Px, Px) -> u32;

/// `smp_render` for one thread (`r_blur.cpp:113`).
#[expect(
    clippy::many_single_char_names,
    reason = "c l r u d are the stencil taps"
)]
fn blur(c: &BlurConfig, src: &[Px], dst: &mut [Px], w: usize, h: usize) {
    let up = c.round == BlurRound::Up;
    let rnd = |k: u32| if up { k * 0x0101_0101 } else { 0 };
    // (corner, top/bottom row, left/right column, interior) per level.
    let (corner, row, col, inner, adj): (Kernel, Kernel, Kernel, Kernel, [u32; 4]) = match c.level {
        BlurLevel::Light => (
            |c, h, v, _, _| d(c, 1) + d(c, 2) + d(h, 3) + d(v, 3),
            |c, l, r, v, _| d(c, 1) + d(c, 3) + d(l, 3) + d(r, 3) + d(v, 3),
            |c, h, u, dn, _| d(c, 1) + d(c, 3) + d(h, 3) + d(u, 3) + d(dn, 3),
            |c, l, r, u, dn| d(c, 1) + d(c, 2) + d(l, 4) + d(r, 4) + d(u, 4) + d(dn, 4),
            [3, 4, 4, 5],
        ),
        BlurLevel::Medium => (
            |c, h, v, _, _| d(c, 1) + d(h, 2) + d(v, 2),
            |c, l, r, v, _| d(c, 2) + d(l, 2) + d(r, 2) + d(v, 2),
            |c, h, u, dn, _| d(c, 2) + d(h, 2) + d(u, 2) + d(dn, 2),
            |c, l, r, u, dn| d(c, 1) + d(l, 3) + d(r, 3) + d(u, 3) + d(dn, 3),
            [2, 3, 3, 4],
        ),
        BlurLevel::Heavy => (
            |_, h, v, _, _| d(h, 1) + d(v, 1),
            |_, l, r, v, _| d(l, 2) + d(r, 2) + d(v, 1),
            |_, h, u, dn, _| d(h, 1) + d(u, 2) + d(dn, 2),
            |_, l, r, u, dn| d(l, 2) + d(r, 2) + d(u, 2) + d(dn, 2),
            [1, 2, 2, 3],
        ),
    };
    let adj = adj.map(rnd);
    let at = |x: usize, y: usize| src[y * w + x];
    let blank = Px(0);
    for y in 0..h {
        let edge_row = y == 0 || y == h - 1;
        // The vertical neighbour that exists on the top/bottom row.
        let v = if y == 0 { y + 1 } else { y - 1 };
        for x in 0..w {
            let p = at(x, y);
            let out = if edge_row {
                if x == 0 || x == w - 1 {
                    let hx = if x == 0 { 1 } else { x - 1 };
                    corner(p, at(hx, y), at(x, v), blank, blank) + adj[0]
                } else {
                    row(p, at(x - 1, y), at(x + 1, y), at(x, v), blank) + adj[1]
                }
            } else if x == 0 || x == w - 1 {
                let hx = if x == 0 { 1 } else { x - 1 };
                col(p, at(hx, y), at(x, y - 1), at(x, y + 1), blank) + adj[2]
            } else {
                inner(p, at(x - 1, y), at(x + 1, y), at(x, y - 1), at(x, y + 1)) + adj[3]
            };
            dst[y * w + x] = Px(out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(level: BlurLevel, round: BlurRound, src: &[u32], w: usize) -> Vec<u32> {
        let src: Vec<Px> = src.iter().map(|&p| Px(p)).collect();
        let mut dst = vec![Px(0); src.len()];
        blur(
            &BlurConfig { level, round },
            &src,
            &mut dst,
            w,
            src.len() / w,
        );
        dst.iter().map(|p| p.0).collect()
    }

    #[test]
    fn div_n_is_a_per_byte_shift() {
        assert_eq!(d(Px(0x00ff_8001), 1), 0x007f_4000);
        assert_eq!(d(Px(0x00ff_ff0f), 4), 0x000f_0f00);
    }

    #[test]
    fn flat_images_lose_only_the_rounding() {
        // 200 = 0xc8. Medium interior: 100 + 4·25 = 200 exactly; corners: 100+50+50.
        let flat = vec![0x00c8_c8c8; 9];
        assert_eq!(run(BlurLevel::Medium, BlurRound::Down, &flat, 3), flat);
        // Light interior: 100 + 50 + 4·12 = 198; rounding up adds 5 → 203, and
        // the original's constant 0x05050505 also lands in the unused top byte.
        assert_eq!(
            run(BlurLevel::Light, BlurRound::Down, &flat, 3)[4],
            0x00c6_c6c6
        );
        assert_eq!(
            run(BlurLevel::Light, BlurRound::Up, &flat, 3)[4],
            0x05cb_cbcb
        );
    }

    #[test]
    fn heavy_ignores_the_centre() {
        let mut img = vec![0u32; 9];
        img[4] = 0x00ff_ffff;
        let out = run(BlurLevel::Heavy, BlurRound::Down, &img, 3);
        assert_eq!(out[4], 0);
        // Each edge-middle pixel gets the centre as its vertical (/2) or horizontal (/2) neighbour.
        assert_eq!((out[1], out[3]), (0x007f_7f7f, 0x007f_7f7f));
    }
}
