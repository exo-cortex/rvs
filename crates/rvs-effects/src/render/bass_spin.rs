//! Bass Spin (original `r_bspin.cpp`): one spinning arm per channel whose
//! speed and length follow the bass, drawn as lines or as the filled
//! triangles swept since the previous frame.
//!
//! As in the original, the previous bass energy (`last_a`) is shared by the
//! two channels. Differs on purpose (`wiki/legacy/deviations.md`): the
//! triangle filler clips its left edge correctly (the original lengthens the
//! span and writes into the next row).

#![expect(clippy::approx_constant, reason = "the original uses 3.14159, not π")]

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamSpec};
use rvs_core::{
    BlendMode, Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px, Rgb,
};
use serde::{Deserialize, Serialize};

use crate::blend::line_blend;
use crate::codec::Payload;
use crate::draw::Canvas;
use crate::render::clear_screen::rgb_from_legacy;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpinMode {
    Lines,
    #[default]
    Triangles,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BassSpinConfig {
    pub left: bool,
    pub right: bool,
    pub left_color: Rgb,
    pub right_color: Rgb,
    pub mode: SpinMode,
}

impl Default for BassSpinConfig {
    fn default() -> Self {
        let white = Rgb {
            r: 255,
            g: 255,
            b: 255,
        };
        BassSpinConfig {
            left: true,
            right: true,
            left_color: white,
            right_color: white,
            mode: SpinMode::Triangles,
        }
    }
}

const SCHEMA: &[ParamSpec] = &[
    ParamSpec {
        key: "left",
        label: "Left",
        help: None,
        kind: ParamKind::Bool,
        group: None,
    },
    ParamSpec {
        key: "right",
        label: "Right",
        help: None,
        kind: ParamKind::Bool,
        group: None,
    },
    ParamSpec {
        key: "left_color",
        label: "Left Color",
        help: None,
        kind: ParamKind::Color,
        group: None,
    },
    ParamSpec {
        key: "right_color",
        label: "Right Color",
        help: None,
        kind: ParamKind::Color,
        group: None,
    },
    ParamSpec {
        key: "mode",
        label: "Draw",
        help: None,
        kind: ParamKind::Select {
            options: &["Lines", "Triangles"],
        },
        group: None,
    },
];
rvs_core::impl_params_via_serde!(BassSpinConfig, SCHEMA);

impl BassSpinConfig {
    /// `load_config`: enabled (bit 0 left, bit 1 right), two colours, mode.
    pub fn from_legacy(data: &[u8]) -> (Self, bool) {
        let mut p = Payload::new(data);
        let bits = p.i32().unwrap_or(3);
        let mut c = BassSpinConfig {
            left: bits & 1 != 0,
            right: bits & 2 != 0,
            ..Self::default()
        };
        if let Some(v) = p.i32() {
            c.left_color = rgb_from_legacy(v);
        }
        if let Some(v) = p.i32() {
            c.right_color = rgb_from_legacy(v);
        }
        if let Some(v) = p.i32() {
            c.mode = if v == 0 {
                SpinMode::Lines
            } else {
                SpinMode::Triangles
            };
        }
        (c, bits & 3 != 0)
    }
}

#[derive(Debug)]
pub struct BassSpin {
    last_a: i32,
    lx: [[i32; 2]; 2],
    ly: [[i32; 2]; 2],
    r_v: [f64; 2],
    v: [f64; 2],
    dir: [f64; 2],
}

#[derive(Debug, Clone, Default)]
pub struct SpinFrame {
    lines: Vec<([i32; 4], Px)>,
    triangles: Vec<([i32; 6], Px)>,
    width: i32,
    mode: BlendMode,
}

impl Effect for BassSpin {
    type Config = BassSpinConfig;
    type Frame = SpinFrame;

    const INFO: EffectInfo = EffectInfo {
        key: "render/bass-spin",
        group: Group::Render,
        name: "Bass Spin",
        help: "Arms spinning with the bass.",
        legacy: Some(LegacyId::Builtin(7)),
        reference: rvs_core::Reference::Original("r_bspin.cpp"),
        can_have_children: false,
    };

    fn new(_: &BassSpinConfig, _: &mut SetupCx<'_>) -> Self {
        BassSpin {
            last_a: 0,
            lx: [[0; 2]; 2],
            ly: [[0; 2]; 2],
            r_v: [3.14159, 0.0],
            v: [0.0; 2],
            dir: [-1.0, 1.0],
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::many_single_char_names,
        reason = "the original's int conversions and names"
    )]
    fn prepare(&mut self, c: &BassSpinConfig, cx: &mut FrameCx<'_>) -> Prepared<SpinFrame> {
        if cx.preinit {
            return Prepared::Passthrough;
        }
        let (w, h) = (
            i32::try_from(cx.size.w).unwrap_or(0),
            i32::try_from(cx.size.h).unwrap_or(0),
        );
        let mut f = SpinFrame {
            width: i32::from(cx.render.line_width),
            mode: cx.render.line_blend,
            ..SpinFrame::default()
        };
        for (y, (on, color)) in [(c.left, c.left_color), (c.right, c.right_color)]
            .into_iter()
            .enumerate()
        {
            if !on {
                continue;
            }
            let color = Px::from(color);
            let ss = (h / 2).min(w * 3 / 8);
            let c_x = if y == 0 {
                w / 2 - ss / 2
            } else {
                w / 2 + ss / 2
            };
            let d: i32 = cx.audio.legacy.spectrum[y][..44]
                .iter()
                .map(|&v| i32::from(v))
                .sum();
            let a = ((d * 512) / (self.last_a + 30 * 256)).min(255);
            self.last_a = d;
            self.v[y] = 0.7 * (f64::from((a - 104).max(12)) / 96.0) + 0.3 * self.v[y];
            self.r_v[y] += 3.14159 / 6.0 * self.v[y] * self.dir[y];
            let s = f64::from(ss) * (f64::from(a) * 1.0 / 256.0);
            let yp = (self.r_v[y].sin() * s) as i32;
            let xp = (self.r_v[y].cos() * s) as i32;
            let ends = [(c_x + xp, h / 2 + yp), (c_x - xp, h / 2 - yp)];
            for (k, (ex, ey)) in ends.into_iter().enumerate() {
                let (px, py) = (self.lx[k][y], self.ly[k][y]);
                let had_previous = px != 0 || py != 0;
                match c.mode {
                    SpinMode::Lines => {
                        if had_previous {
                            f.lines.push(([px, py, ex, ey], color));
                        }
                        f.lines.push(([c_x, h / 2, ex, ey], color));
                    }
                    SpinMode::Triangles => {
                        if had_previous {
                            f.triangles.push(([c_x, h / 2, px, py, ex, ey], color));
                        }
                    }
                }
                self.lx[k][y] = ex;
                self.ly[k][y] = ey;
            }
        }
        Prepared::Render(f)
    }
}

/// `my_triangle` (`r_bspin.cpp`): scanline fill in 16.16 fixed point, rows
/// from the top vertex to (exclusive) the bottom one, every pixel through
/// the line blend mode.
fn triangle(fb: &mut [Px], w: i32, h: i32, pts: [i32; 6], color: Px, mode: BlendMode) {
    let mut p = pts;
    for _ in 0..2 {
        if p[1] > p[3] {
            p.swap(0, 2);
            p.swap(1, 3);
        }
        if p[3] > p[5] {
            p.swap(2, 4);
            p.swap(3, 5);
        }
    }
    let f16 = |v: i32| v.wrapping_mul(65536);
    let (mut x1, mut x2) = (f16(p[0]), f16(p[0]));
    let mut dx1 = if p[1] < p[3] {
        f16(p[2] - p[0]) / (p[3] - p[1])
    } else {
        0
    };
    let dx2 = if p[1] < p[5] {
        f16(p[4] - p[0]) / (p[5] - p[1])
    } else {
        0
    };
    for y in p[1]..p[5].min(h) {
        if y == p[3] {
            if y == p[5] {
                return;
            }
            x1 = f16(p[2]);
            dx1 = f16(p[4] - p[2]) / (p[5] - p[3]);
        }
        if y >= 0 {
            let x = (x1.min(x2) - 32768) >> 16;
            let mut xl = (((x1.max(x2) + 32768) >> 16) - x).abs().max(1);
            let mut start = x;
            if start < 0 {
                xl += start; // the original does `xl -= x` here
                start = 0;
            }
            if start + xl >= w {
                xl = w - start;
            }
            for xx in start..start + xl.max(0) {
                if let Ok(i) = usize::try_from(y * w + xx) {
                    fb[i] = line_blend(mode, fb[i], color);
                }
            }
        }
        x1 += dx1;
        x2 += dx2;
    }
}

impl Pixels<Cpu> for BassSpin {
    type State = ();
    fn create_state(_: &BassSpinConfig, _: &mut rvs_core::backend::CpuDevice) {}
    fn render((): &mut (), f: &SpinFrame, target: &mut CpuTarget<'_>) {
        let (w, h) = (target.size.w.cast_signed(), target.size.h.cast_signed());
        let fb = target.front_mut();
        for &(pts, color) in &f.triangles {
            triangle(fb, w, h, pts, color, f.mode);
        }
        let mut cv = Canvas {
            fb,
            width: w,
            height: h,
            mode: f.mode,
        };
        for &([x1, y1, x2, y2], color) in &f.lines {
            cv.line(x1, y1, x2, y2, color, f.width);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triangle_fill() {
        let mut fb = vec![Px(0); 25];
        triangle(&mut fb, 5, 5, [0, 0, 4, 0, 0, 4], Px(1), BlendMode::Replace);
        let rows: Vec<String> = fb
            .chunks(5)
            .map(|r| r.iter().map(|p| if p.0 != 0 { '#' } else { '.' }).collect())
            .collect();
        // Horizontal top edge, rows 0..4 (bottom vertex exclusive), the
        // ±0.5 rounding widens each span by one to the left (clipped).
        assert_eq!(rows, ["####.", "###..", "##...", "#....", "....."]);
        // Clipped on the left: no wrap into other rows.
        let mut fb = vec![Px(0); 25];
        triangle(
            &mut fb,
            5,
            5,
            [-6, 0, 2, 2, -6, 4],
            Px(1),
            BlendMode::Replace,
        );
        assert!(fb.chunks(5).all(|r| r[4].0 == 0));
    }
}
