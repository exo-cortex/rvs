//! Convolution Filter (APE "Holden03: Convolution Filter", no 2.81 source):
//! a 7×7 kernel plus bias, divided by a scale; optionally a second pass with
//! the kernel rotated by 90° and added.
//!
//! Reference: vis_avs `e_convolution.cpp` (`dev`), which generates MMX
//! machine code like the original. Ported from the emitted bytes, not the
//! comments (several comments name the wrong instruction):
//!
//! ```text
//! per pixel, per byte (B, G, R, A) in 16-bit lanes:
//!   pos = Σ byte·|k| over k > 0   (wrapping while Σ|k|+bias < 256, else saturating)
//!   neg = Σ byte·|k| over k < 0   (same rule);  bias: saturating 256·|bias|
//!   v = pos − neg   (saturating at 0 | wrapping | "absolute": signed-saturating, top bit cleared)
//!   two pass: v = v₀ + v₉₀ (saturating)
//!   scale: >> k for powers of two, else (v·⌊65536/scale⌋) >> 16 (not the A lane)
//!   out = clamp(v as i16, 0, 255)
//! ```
//!
//! Edges as in the generated code: columns and rows extend at the left and
//! top but clamp at `w − 2` / `h − 2` (the last row and column are never
//! read). When the first 24 kernel entries are zero it filters in place.

#![expect(
    clippy::many_single_char_names,
    reason = "names as in the reference (i, j, w, h, …)"
)]

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px};
use serde::{Deserialize, Serialize};

use crate::codec::Payload;

const DIM: usize = 7;
const SIZE: usize = DIM * DIM;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ConvolutionConfig {
    /// Negative results wrap around (to white).
    pub wrap: bool,
    /// Negative results lose their sign.
    pub absolute: bool,
    /// Add a second pass with the kernel rotated by 90°.
    pub two_pass: bool,
    pub bias: i64,
    pub scale: i64,
    /// 7×7, row by row.
    pub kernel: Vec<i64>,
}

impl Default for ConvolutionConfig {
    fn default() -> Self {
        let mut kernel = vec![0; SIZE];
        kernel[SIZE / 2] = 1;
        ConvolutionConfig {
            wrap: false,
            absolute: false,
            two_pass: false,
            bias: 0,
            scale: 1,
            kernel,
        }
    }
}

const SCHEMA: &[ParamSpec] = &[
    ParamSpec {
        key: "wrap",
        label: "Wrap",
        help: None,
        kind: ParamKind::Bool,
        group: None,
    },
    ParamSpec {
        key: "absolute",
        label: "Absolute",
        help: None,
        kind: ParamKind::Bool,
        group: None,
    },
    ParamSpec {
        key: "two_pass",
        label: "Two Pass",
        help: None,
        kind: ParamKind::Bool,
        group: None,
    },
    ParamSpec {
        key: "bias",
        label: "Bias",
        help: None,
        kind: ParamKind::Int {
            min: -32768,
            max: 32767,
        },
        group: None,
    },
    ParamSpec {
        key: "scale",
        label: "Scale",
        help: None,
        kind: ParamKind::Int {
            min: -32768,
            max: 32767,
        },
        group: None,
    },
    ParamSpec {
        key: "kernel",
        label: "Kernel",
        help: None,
        kind: ParamKind::List {
            item: &[ParamSpec {
                key: "value",
                label: "Value",
                help: None,
                kind: ParamKind::Int {
                    min: -32768,
                    max: 32767,
                },
                group: None,
            }],
            min_len: 49,
            max_len: 49,
        },
        group: None,
    },
];
rvs_core::impl_params_via_serde!(ConvolutionConfig, SCHEMA);

impl ConvolutionConfig {
    /// `load_legacy`: enabled, wrap, absolute, two pass (each only when
    /// exactly 1), 49 kernel values, bias, scale (0 → 1), then a file name.
    pub fn from_legacy(data: &[u8]) -> (Self, bool) {
        let mut p = Payload::new(data);
        let mut c = Self::default();
        let enabled = p.i32().is_none_or(|v| v == 1);
        c.wrap = p.i32() == Some(1);
        c.absolute = p.i32() == Some(1);
        c.two_pass = p.i32() == Some(1);
        for k in &mut c.kernel {
            if let Some(v) = p.i32() {
                *k = i64::from(v);
            }
        }
        if let Some(v) = p.i32() {
            c.bias = i64::from(v);
        }
        if let Some(v) = p.i32() {
            c.scale = i64::from(v);
        }
        if c.scale == 0 {
            c.scale = 1;
        }
        (c, enabled)
    }
}

#[derive(Debug, Default)]
pub struct Convolution;

/// One summand: kernel position (or the bias) and its absolute value.
#[derive(Debug, Clone, Copy)]
enum Tap {
    At { x: usize, y: usize, v: u16 },
    Bias(u16),
}

/// What the generator decides once per settings change.
#[expect(clippy::struct_excessive_bools, reason = "the generator's switches")]
#[derive(Debug, Clone)]
pub struct Plan {
    /// Per pass: positive and negative summands.
    taps: Vec<(Vec<Tap>, Vec<Tap>)>,
    pos_saturates: bool,
    neg_saturates: bool,
    any_negative: bool,
    wrap: bool,
    absolute: bool,
    divisor: u32,
    in_place: bool,
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the original's int16 MMX constants"
)]
fn plan(c: &ConvolutionConfig) -> Plan {
    let k = |i: usize| c.kernel.get(i).copied().unwrap_or(0);
    let (mut possum, mut negsum) = (0i64, 0i64);
    for i in 0..SIZE {
        if k(i) < 0 {
            negsum -= k(i);
        } else {
            possum += k(i);
        }
    }
    if c.bias < 0 {
        negsum -= c.bias;
    } else {
        possum += c.bias;
    }
    let zeros = (0..SIZE).take_while(|&i| k(i) == 0).count();
    let swap = c.scale <= 0;
    let passes = if c.two_pass { 2 } else { 1 };
    let bias16 = (256 * c.bias.abs()) as i16 as u16;
    let taps = (0..passes)
        .map(|pass| {
            let (mut pos, mut neg) = (Vec::new(), Vec::new());
            for i in 0..SIZE {
                let (kx, ky) = (i % DIM, i / DIM);
                let (x, y) = if pass == 0 { (kx, ky) } else { (6 - ky, kx) };
                let tap = Tap::At {
                    x,
                    y,
                    v: k(i).abs() as i16 as u16,
                };
                if (k(i) > 0) != swap && k(i) != 0 {
                    pos.push(tap);
                } else if k(i) != 0 {
                    neg.push(tap);
                }
            }
            if c.bias != 0 {
                if (c.bias > 0) == swap {
                    neg.push(Tap::Bias(bias16));
                } else {
                    pos.push(Tap::Bias(bias16));
                }
            }
            (pos, neg)
        })
        .collect::<Vec<_>>();
    let any_negative = !taps[0].1.is_empty();
    Plan {
        taps,
        pos_saturates: possum >= 256,
        neg_saturates: negsum >= 256,
        any_negative,
        wrap: c.wrap,
        absolute: c.absolute,
        divisor: c.scale.unsigned_abs().clamp(1, u64::from(u32::MAX)) as u32,
        in_place: zeros >= SIZE / 2,
    }
}

impl Effect for Convolution {
    type Config = ConvolutionConfig;
    type Frame = Plan;

    const INFO: EffectInfo = EffectInfo {
        key: "trans/convolution",
        group: Group::Trans,
        name: "Convolution Filter",
        help: "A 7×7 convolution kernel.",
        legacy: Some(LegacyId::Ape("Holden03: Convolution Filter")),
        reference: rvs_core::Reference::VisAvs("e_convolution.cpp"),
        can_have_children: false,
    };

    fn new(_: &ConvolutionConfig, _: &mut SetupCx<'_>) -> Self {
        Convolution
    }

    fn prepare(&mut self, c: &ConvolutionConfig, cx: &mut FrameCx<'_>) -> Prepared<Plan> {
        if cx.preinit {
            return Prepared::Passthrough;
        }
        Prepared::Render(plan(c))
    }
}

/// One output pixel, reading from `src`.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "16-bit MMX lanes"
)]
fn pixel(src: &[Px], w: usize, h: usize, i: usize, j: usize, p: &Plan) -> Px {
    let row = |ky: usize| (j + ky).saturating_sub(3).min(h - 2);
    let col = |kx: usize| {
        let c = (i + kx).saturating_sub(3);
        if i + 3 >= w { c.min(w - 2) } else { c }
    };
    let sum = |taps: &[Tap], saturates: bool, lane: u32| -> u16 {
        let mut acc = 0u16;
        for t in taps {
            match *t {
                Tap::Bias(b) => acc = acc.saturating_add(b),
                Tap::At { x, y, v } => {
                    let byte = ((src[row(y) * w + col(x)].0 >> (8 * lane)) & 0xff) as u16;
                    let prod = byte.wrapping_mul(v);
                    acc = if saturates {
                        acc.saturating_add(prod)
                    } else {
                        acc.wrapping_add(prod)
                    };
                }
            }
        }
        acc
    };
    let mut out = 0u32;
    for lane in 0..4 {
        let mut total: Option<u16> = None;
        for (pos, neg) in &p.taps {
            let mut v = sum(pos, p.pos_saturates, lane);
            if p.any_negative {
                let n = sum(neg, p.neg_saturates, lane);
                v = if p.absolute {
                    ((v as i16).saturating_sub(n as i16) as u16) & 0x7fff
                } else if p.wrap {
                    v.wrapping_sub(n)
                } else {
                    v.saturating_sub(n)
                };
            }
            total = Some(total.map_or(v, |t: u16| v.saturating_add(t)));
        }
        let mut v = total.unwrap_or(0);
        if p.divisor != 1 {
            if p.divisor.is_power_of_two() {
                v = v.checked_shr(p.divisor.trailing_zeros()).unwrap_or(0);
            } else if lane < 3 {
                let m = (65536 / p.divisor) as u16;
                v = ((u32::from(v) * u32::from(m)) >> 16) as u16;
            }
        }
        out |= ((v as i16).clamp(0, 255) as u32) << (8 * lane);
    }
    Px(out)
}

impl Pixels<Cpu> for Convolution {
    type State = ();
    fn create_state(_: &ConvolutionConfig, _: &mut rvs_core::backend::CpuDevice) {}
    fn render((): &mut (), p: &Plan, t: &mut CpuTarget<'_>) {
        let (w, h) = (t.size.w as usize, t.size.h as usize);
        // The generated code assumes room for the 7×7 edge cases.
        if w < 8 || h < 5 {
            return;
        }
        if p.in_place {
            let fb = t.front_mut();
            for j in 0..h {
                for i in 0..w {
                    let v = pixel(fb, w, h, i, j, p);
                    fb[j * w + i] = v;
                }
            }
        } else {
            let (src, dst) = t.src_dst();
            for j in 0..h {
                for i in 0..w {
                    dst[j * w + i] = pixel(src, w, h, i, j, p);
                }
            }
            t.swap();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(c: &ConvolutionConfig, src: &[Px], w: usize, h: usize) -> Vec<Px> {
        let p = plan(c);
        (0..h)
            .flat_map(|j| (0..w).map(move |i| (i, j)))
            .map(|(i, j)| pixel(src, w, h, i, j, &p))
            .collect()
    }

    #[test]
    fn identity_kernel_reads_the_clamped_edges() {
        let (w, h) = (8, 5);
        let src: Vec<Px> = (0..(w * h) as u32).map(Px).collect();
        let out = run(&ConvolutionConfig::default(), &src, w, h);
        // Interior unchanged; the last column reads w−2, the last row h−2.
        assert_eq!(out[w + 3], src[w + 3]);
        assert_eq!(out[w + 7], src[w + 6]);
        assert_eq!(out[4 * w + 2], src[3 * w + 2]);
    }

    #[test]
    fn two_pass_adds_and_scale_divides() {
        let mut c = ConvolutionConfig {
            two_pass: true,
            scale: 3,
            ..ConvolutionConfig::default()
        };
        c.kernel[SIZE / 2] = 1;
        let src = vec![Px(90); 8 * 5];
        // (90 + 90) · ⌊65536/3⌋ >> 16 = 59 (blue lane).
        assert_eq!(run(&c, &src, 8, 5)[8 + 3].0 & 0xff, 59);
    }
}
