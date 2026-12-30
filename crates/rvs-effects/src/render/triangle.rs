//! Triangle (APE "Render: Triangle", no 2.81 source): EEL places `n` flat
//! triangles (`x1..y3`, colour `red1/green1/blue1`, depth `z1`), drawn
//! with the line blend mode, or depth-tested (`zbuf`, replace) against a
//! depth buffer cleared on `zbclear`.
//!
//! Reference: vis_avs `e_triangle.cpp` (`dev`). Kept: per-vertex colours 2
//! and 3 exist but only colour 1 is used, skipped triangles don't advance
//! `i`, each scanline's right end is exclusive, the first row is skipped.
//! Differs (`wiki/legacy/deviations.md`): every Triangle has its own depth
//! buffer (vis_avs shares one between all instances).

#![expect(clippy::many_single_char_names, reason = "names as in the reference")]

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{CodeLang, ParamKind, ParamPath, ParamSpec};
use rvs_core::{
    BlendMode, Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px,
};
use rvs_eel::{Code, VarId, Vm};
use rvs_preset::text::{decode_win1252, encode_win1252};
use serde::{Deserialize, Serialize};

use crate::blend::line_blend;
use crate::eel::{FrameHost, x86_int};

const MAX_Z: f64 = 40000.0;
const Z_RESOLUTION: f64 = 100_000.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TriangleConfig {
    pub init: String,
    pub frame: String,
    pub beat: String,
    pub point: String,
}

impl Default for TriangleConfig {
    fn default() -> Self {
        TriangleConfig {
            init: "n=1;".into(),
            frame: String::new(),
            beat: String::new(),
            point: "x1=-0.5; y1=0.5; x2=0.5; y2=0.5; x3=0; y3=-0.5;".into(),
        }
    }
}

const CODE: ParamKind = ParamKind::Text {
    code: Some(CodeLang::Eel2),
};
const SCHEMA: &[ParamSpec] = &[
    ParamSpec {
        key: "init",
        label: "Init",
        help: None,
        kind: CODE,
        group: None,
    },
    ParamSpec {
        key: "frame",
        label: "Frame",
        help: None,
        kind: CODE,
        group: None,
    },
    ParamSpec {
        key: "beat",
        label: "Beat",
        help: None,
        kind: CODE,
        group: None,
    },
    ParamSpec {
        key: "point",
        label: "Triangle",
        help: None,
        kind: CODE,
        group: None,
    },
];
rvs_core::impl_params_via_serde!(TriangleConfig, SCHEMA);

impl TriangleConfig {
    /// `load_legacy`: init, frame, beat, point as consecutive NUL-terminated strings.
    pub fn from_legacy(data: &[u8]) -> Self {
        let mut parts = data.split(|&b| b == 0).map(decode_win1252);
        let mut next = || parts.next().unwrap_or_default();
        TriangleConfig {
            init: next(),
            frame: next(),
            beat: next(),
            point: next(),
        }
    }
}

#[derive(Debug)]
struct Vars {
    w: VarId,
    h: VarId,
    n: VarId,
    i: VarId,
    skip: VarId,
    pos: [VarId; 6],
    colors: [VarId; 9],
    z1: VarId,
    zbuf: VarId,
    zbclear: VarId,
}

#[derive(Debug)]
pub struct Triangle {
    vm: Vm,
    vars: Vars,
    /// init, frame, beat, point.
    code: [Code; 4],
    need_init: bool,
}

impl Triangle {
    fn compile(&mut self, c: &TriangleConfig) {
        let src = [&c.init, &c.frame, &c.beat, &c.point];
        self.code = src.map(|s| self.vm.compile(&encode_win1252(s)));
    }
}

#[derive(Debug, Clone, Copy)]
struct Tri {
    v: [(i32, i32); 3],
    z: u32,
    depth: bool,
    color: Px,
}

#[derive(Debug, Clone)]
pub struct TriFrame {
    tris: Vec<Tri>,
    clear_depth: bool,
    mode: BlendMode,
}

/// `z_to_depthbuffer`, stored as the reference's `unsigned int`.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "fixed point as in the reference"
)]
fn depth(z: f64) -> u32 {
    if z > MAX_Z {
        (MAX_Z * Z_RESOLUTION) as u64 as u32
    } else if z > 0.0 {
        (z * Z_RESOLUTION) as u64 as u32
    } else {
        0
    }
}

impl Effect for Triangle {
    type Config = TriangleConfig;
    type Frame = TriFrame;

    const INFO: EffectInfo = EffectInfo {
        key: "render/triangle",
        group: Group::Render,
        name: "Triangle",
        help: "Draws triangles placed by code.",
        legacy: Some(LegacyId::Ape("Render: Triangle")),
        reference: rvs_core::Reference::VisAvs("e_triangle.cpp"),
        can_have_children: false,
    };

    fn new(c: &TriangleConfig, _: &mut SetupCx<'_>) -> Self {
        let mut vm = Vm::new();
        let (w, h, n, i, skip) = (
            vm.var("w"),
            vm.var("h"),
            vm.var("n"),
            vm.var("i"),
            vm.var("skip"),
        );
        let pos = ["x1", "y1", "x2", "y2", "x3", "y3"].map(|s| vm.var(s));
        let colors = [
            "red1", "green1", "blue1", "red2", "green2", "blue2", "red3", "green3", "blue3",
        ]
        .map(|s| vm.var(s));
        let (z1, zbuf, zbclear) = (vm.var("z1"), vm.var("zbuf"), vm.var("zbclear"));
        let vars = Vars {
            w,
            h,
            n,
            i,
            skip,
            pos,
            colors,
            z1,
            zbuf,
            zbclear,
        };
        let code = std::array::from_fn(|_| vm.compile(b""));
        let mut t = Triangle {
            vm,
            vars,
            code,
            need_init: true,
        };
        t.compile(c);
        t
    }

    fn reconfigure(&mut self, c: &TriangleConfig, _: &ParamPath, _: &mut SetupCx<'_>) {
        self.compile(c);
    }

    fn prepare(&mut self, _: &TriangleConfig, cx: &mut FrameCx<'_>) -> Prepared<TriFrame> {
        if cx.preinit {
            return Prepared::Passthrough;
        }
        let (w, h) = (f64::from(cx.size.w), f64::from(cx.size.h));
        let (vm, v) = (&mut self.vm, &self.vars);
        let mut host = FrameHost {
            audio: cx.audio,
            time: cx.time,
        };
        let globals = &mut *cx.globals;
        let [init, frame, beat, point] = &self.code;
        if self.need_init {
            vm.set(v.n, 0.0);
            vm.run(init, globals, &mut host);
            self.need_init = false;
        }
        vm.set(v.w, w);
        vm.set(v.h, h);
        for &p in &v.pos {
            vm.set(p, 0.0);
        }
        for &c in &v.colors {
            vm.set(c, 1.0);
        }
        vm.run(frame, globals, &mut host);
        if cx.beat {
            vm.run(beat, globals, &mut host);
        }
        let clear_depth = vm.get(v.zbclear) != 0.0;
        let count = x86_int(vm.get(v.n).round());
        let mut tris = Vec::new();
        if count > 0 {
            let step = if count > 1 {
                1.0 / (f64::from(count) - 1.0)
            } else {
                1.0
            };
            let (wh, hh) = ((w - 1.0) / 2.0, (h - 1.0) / 2.0);
            let mut i = 0.0;
            vm.set(v.i, i);
            for _ in 0..count {
                vm.set(v.skip, 0.0);
                vm.run(point, globals, &mut host);
                if vm.get(v.skip) != 0.0 {
                    continue;
                }
                let screen = |x: VarId, half: f64| x86_int((vm.get(x) + 1.0) * half);
                let p = &v.pos;
                let col = |id: VarId| {
                    u32::try_from(x86_int((vm.get(id) * 255.0).clamp(0.0, 255.0))).unwrap_or(0)
                };
                tris.push(Tri {
                    v: [
                        (screen(p[0], wh), screen(p[1], hh)),
                        (screen(p[2], wh), screen(p[3], hh)),
                        (screen(p[4], wh), screen(p[5], hh)),
                    ],
                    z: depth(vm.get(v.z1)),
                    depth: vm.get(v.zbuf) != 0.0,
                    color: Px(col(v.colors[2]) | col(v.colors[1]) << 8 | col(v.colors[0]) << 16),
                });
                i += step;
                vm.set(v.i, i);
            }
        }
        Prepared::Render(TriFrame {
            tris,
            clear_depth,
            mode: cx.render.line_blend,
        })
    }
}

/// `draw_triangle` + `draw_line`.
#[expect(clippy::cast_sign_loss, reason = "clipped frame offsets")]
fn draw(fb: &mut [Px], zb: &mut [u32], w: i32, h: i32, t: &Tri, mode: BlendMode) {
    let mut v = t.v;
    v.sort_by_key(|p| p.1); // stable, same order as the reference's sort network
    let [(x1, y1), (x2, y2), (x3, y3)] = v;
    let lerp = |xa: i32, ya: i32, xb: i32, yb: i32, y: i32| {
        ((xb - xa).wrapping_mul(y - ya))
            .checked_div(yb - ya)
            .map(|d| d + xa)
    };
    let mut y = y1.clamp(0, h);
    if y == y1 {
        y += 1;
    }
    let midy = y2.clamp(-1, h - 1);
    let endy = y3.clamp(-1, h);
    let mut line = |y: i32, a: Option<i32>, b: Option<i32>| {
        let (Some(a), Some(b)) = (a, b) else { return };
        let (s, e) = if a > b { (b, a) } else { (a, b) };
        if e < 0 || s >= w || !(0..h).contains(&y) {
            return;
        }
        let (s, e) = (s.max(0), e.min(w - 1));
        for x in s..e {
            let o = (y * w + x) as usize;
            if t.depth {
                if t.z >= zb[o] {
                    zb[o] = t.z;
                    fb[o] = t.color;
                }
            } else {
                fb[o] = line_blend(mode, fb[o], t.color);
            }
        }
    };
    while y <= midy {
        line(y, lerp(x1, y1, x2, y2, y), lerp(x1, y1, x3, y3, y));
        y += 1;
    }
    while y < endy {
        line(y, lerp(x2, y2, x3, y3, y), lerp(x1, y1, x3, y3, y));
        y += 1;
    }
}

impl Pixels<Cpu> for Triangle {
    /// The depth buffer.
    type State = Vec<u32>;

    fn create_state(_: &TriangleConfig, _: &mut rvs_core::backend::CpuDevice) -> Vec<u32> {
        Vec::new()
    }

    #[expect(clippy::cast_possible_wrap, reason = "frame sizes")]
    fn render(zb: &mut Vec<u32>, f: &TriFrame, t: &mut CpuTarget<'_>) {
        let n = t.size.area();
        if f.clear_depth || zb.len() != n {
            *zb = vec![0; n];
        }
        let (w, h) = (t.size.w as i32, t.size.h as i32);
        let fb = t.front_mut();
        for tri in &f.tris {
            draw(fb, zb, w, h, tri, f.mode);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_a_triangle_with_exclusive_right_edge() {
        let mut fb = vec![Px(0); 8 * 8];
        let mut zb = vec![0; 64];
        let t = Tri {
            v: [(0, 0), (6, 6), (0, 6)],
            z: 0,
            depth: false,
            color: Px(1),
        };
        draw(&mut fb, &mut zb, 8, 8, &t, BlendMode::Replace);
        let rows: Vec<usize> = fb
            .chunks(8)
            .map(|r| r.iter().filter(|p| p.0 != 0).count())
            .collect();
        // Row 0 skipped; row y spans x = 0..y (exclusive).
        assert_eq!(rows, [0, 1, 2, 3, 4, 5, 6, 0]);
    }
}
