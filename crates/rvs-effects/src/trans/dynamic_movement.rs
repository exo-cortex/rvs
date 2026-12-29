//! Dynamic Movement (original `r_dmove.cpp`): EEL code runs per vertex of a
//! coarse grid (`point`) and says where each vertex reads from (polar `d`,
//! `r` or rectangular `x`, `y`) and how strongly (`alpha`); the pixel stage
//! interpolates that grid across the frame in 16.16 fixed point.
//!
//! ```text
//! init/frame/beat ─► point × (xres+1)·(yres+1) ─► table (src x, src y, alpha)
//!                                                     │ bilinear across cells
//! pixel (x, y) ◄── sample(fbin, src) [bilinear if subpixel] [blend with frame by alpha]
//! ```
//!
//! The pixel loop is a literal port (single-threaded `smp_render`): cell
//! edges come from the same integer steps, so rows and columns land exactly
//! where the original puts them. Differs on purpose
//! (`wiki/legacy/deviations.md`): with a missing source buffer the code
//! still runs (the frame is left unchanged as in the original).

#![expect(
    clippy::many_single_char_names,
    clippy::similar_names,
    reason = "names as in the original (EEL d, r, x, y, w, h; xc_pos, yc_pos)"
)]

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{CodeLang, ParamKind, ParamPath, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px};
use rvs_eel::{Code, VarId, Vm};
use rvs_preset::text::{decode_win1252, encode_win1252};
use serde::{Deserialize, Serialize};

use crate::blend::{adj_mmx, blend4_16_mmx};
use crate::codec::Payload;
use crate::eel::{FrameHost, x86_int};

#[expect(clippy::struct_excessive_bools, reason = "the original's flags")]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DynamicMovementConfig {
    pub init: String,
    pub frame: String,
    pub beat: String,
    pub point: String,
    /// Bilinear sampling ("bilinear filtering").
    pub subpixel: bool,
    /// `x`, `y` instead of `d`, `r`.
    pub rectangular: bool,
    /// Grid cells (the grid has one more vertex per axis), 1..=255.
    pub grid_width: i64,
    pub grid_height: i64,
    /// Blend the moved image with the frame by `alpha`.
    pub blend: bool,
    pub wrap: bool,
    /// Read from global buffer 1..=8 instead of the frame (0 = frame).
    pub source_buffer: i64,
    /// Don't move: only blend the source (buffer, or black) by `alpha`.
    pub no_movement: bool,
}

impl Default for DynamicMovementConfig {
    fn default() -> Self {
        DynamicMovementConfig {
            init: String::new(),
            frame: String::new(),
            beat: String::new(),
            point: String::new(),
            subpixel: true,
            rectangular: false,
            grid_width: 16,
            grid_height: 16,
            blend: false,
            wrap: false,
            source_buffer: 0,
            no_movement: false,
        }
    }
}

const CODE: ParamKind = ParamKind::Text {
    code: Some(CodeLang::Eel2),
};
const fn flag(key: &'static str, label: &'static str) -> ParamSpec {
    ParamSpec {
        key,
        label,
        help: None,
        kind: ParamKind::Bool,
        group: None,
    }
}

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
        label: "Point",
        help: None,
        kind: CODE,
        group: None,
    },
    flag("subpixel", "Bilinear Filtering"),
    flag("rectangular", "Rectangular Coordinates"),
    ParamSpec {
        key: "grid_width",
        label: "Grid Width",
        help: None,
        kind: ParamKind::Int { min: 1, max: 255 },
        group: None,
    },
    ParamSpec {
        key: "grid_height",
        label: "Grid Height",
        help: None,
        kind: ParamKind::Int { min: 1, max: 255 },
        group: None,
    },
    flag("blend", "Blend"),
    flag("wrap", "Wrap"),
    ParamSpec {
        key: "source_buffer",
        label: "Source Buffer",
        help: None,
        kind: ParamKind::Int { min: 0, max: 8 },
        group: None,
    },
    flag("no_movement", "No Movement (Just Blend)"),
];
rvs_core::impl_params_via_serde!(DynamicMovementConfig, SCHEMA);

impl DynamicMovementConfig {
    /// `load_config`: code as in SuperScope, then subpixel, rectcoords,
    /// xres, yres, blend, wrap, buffern, nomove.
    pub fn from_legacy(data: &[u8]) -> Self {
        let mut c = Self::default();
        let mut p = Payload::new(data);
        let code = [&mut c.point, &mut c.frame, &mut c.beat, &mut c.init];
        if data.first() == Some(&1) {
            p.bytes(1);
            for s in code {
                *s = p.load_string();
            }
        } else if let Some(fields) = p.bytes(1024) {
            for (s, f) in code.into_iter().zip(fields.chunks(256)) {
                *s = decode_win1252(f.iter().position(|&b| b == 0).map_or(f, |k| &f[..k]));
            }
        }
        let mut int = |d: i64| p.i32().map_or(d, i64::from);
        c.subpixel = int(1) != 0;
        c.rectangular = int(0) != 0;
        c.grid_width = int(16);
        c.grid_height = int(16);
        c.blend = int(0) != 0;
        c.wrap = int(0) != 0;
        c.source_buffer = int(0);
        c.no_movement = int(0) != 0;
        c
    }
}

#[derive(Debug)]
struct Vars {
    d: VarId,
    b: VarId,
    r: VarId,
    x: VarId,
    y: VarId,
    w: VarId,
    h: VarId,
    alpha: VarId,
}

#[derive(Debug)]
pub struct DynamicMovement {
    vm: Vm,
    vars: Vars,
    /// point, frame, beat, init.
    code: [Code; 4],
    inited: bool,
}

impl DynamicMovement {
    fn compile(&mut self, c: &DynamicMovementConfig) {
        let src = [&c.point, &c.frame, &c.beat, &c.init];
        self.code = src.map(|s| self.vm.compile(&encode_win1252(s)));
    }
}

/// The vertex table and the flags the pixel loop needs.
#[expect(clippy::struct_excessive_bools, reason = "the original's flags")]
#[derive(Debug, Clone)]
pub struct MoveFrame {
    /// (x, y, alpha) per vertex in 16.16, row-major, `xres · yres` vertices.
    tab: Vec<i32>,
    xres: usize,
    yres: usize,
    subpixel: bool,
    blend: bool,
    wrap: bool,
    no_movement: bool,
    buffer: Option<usize>,
}

impl Effect for DynamicMovement {
    type Config = DynamicMovementConfig;
    type Frame = MoveFrame;

    const INFO: EffectInfo = EffectInfo {
        key: "trans/dynamic-movement",
        group: Group::Trans,
        name: "Dynamic Movement",
        help: "Moves the image along a grid computed by EEL code.",
        legacy: Some(LegacyId::Builtin(43)),
        can_have_children: false,
    };

    fn new(c: &DynamicMovementConfig, _: &mut SetupCx<'_>) -> Self {
        let mut vm = Vm::new();
        let mut var = |name| vm.var(name);
        let vars = Vars {
            d: var("d"),
            b: var("b"),
            r: var("r"),
            x: var("x"),
            y: var("y"),
            w: var("w"),
            h: var("h"),
            alpha: var("alpha"),
        };
        let code = std::array::from_fn(|_| vm.compile(b""));
        let mut s = DynamicMovement {
            vm,
            vars,
            code,
            inited: false,
        };
        s.compile(c);
        s
    }

    /// The original recompiles but keeps variables and doesn't rerun init.
    fn reconfigure(&mut self, c: &DynamicMovementConfig, _: &ParamPath, _: &mut SetupCx<'_>) {
        self.compile(c);
    }

    fn prepare(&mut self, c: &DynamicMovementConfig, cx: &mut FrameCx<'_>) -> Prepared<MoveFrame> {
        use std::f64::consts::PI;
        if cx.preinit {
            return Prepared::Passthrough;
        }
        let (w, h) = (
            i32::try_from(cx.size.w).unwrap_or(0),
            i32::try_from(cx.size.h).unwrap_or(0),
        );
        let xres = usize::try_from(c.grid_width + 1).unwrap_or(2).clamp(2, 256);
        let yres = usize::try_from(c.grid_height + 1)
            .unwrap_or(2)
            .clamp(2, 256);
        let (w_adj, h_adj) = if c.subpixel {
            ((w - 2) << 16, (h - 2) << 16)
        } else {
            ((w - 1) << 16, (h - 1) << 16)
        };

        let (vm, v) = (&mut self.vm, &self.vars);
        vm.set(v.w, f64::from(w));
        vm.set(v.h, f64::from(h));
        vm.set(v.b, if cx.beat { 1.0 } else { 0.0 });
        vm.set(v.alpha, 0.5);
        let mut host = FrameHost {
            audio: cx.audio,
            time: cx.time,
        };
        let globals = &mut *cx.globals;
        let [point, frame, beat, init] = &self.code;
        if !init.is_empty() && !self.inited {
            vm.run(init, globals, &mut host);
            self.inited = true;
        }
        vm.run(frame, globals, &mut host);
        if cx.beat {
            vm.run(beat, globals, &mut host);
        }

        let mut tab = Vec::with_capacity(xres * yres * 3);
        let (xsc, ysc) = (2.0 / f64::from(w), 2.0 / f64::from(h));
        let (dw2, dh2) = (f64::from(w) * 32768.0, f64::from(h) * 32768.0);
        let mut max_screen_d = f64::from(w * w + h * h).sqrt() * 0.5;
        let divmax_d = 1.0 / max_screen_d;
        max_screen_d *= 65536.0;
        let cells = |n: usize| i32::try_from(n - 1).unwrap_or(1);
        let (xc_dpos, yc_dpos) = ((w << 16) / cells(xres), (h << 16) / cells(yres));
        let mut yc_pos = 0i32;
        for _ in 0..yres {
            let mut xc_pos = 0i32;
            for _ in 0..xres {
                let xd = (f64::from(xc_pos) - dw2) * (1.0 / 65536.0);
                let yd = (f64::from(yc_pos) - dh2) * (1.0 / 65536.0);
                xc_pos = xc_pos.wrapping_add(xc_dpos);
                vm.set(v.x, xd * xsc);
                vm.set(v.y, yd * ysc);
                vm.set(v.d, (xd * xd + yd * yd).sqrt() * divmax_d);
                vm.set(v.r, yd.atan2(xd) + PI * 0.5);
                vm.run(point, globals, &mut host);
                let (mut t1, mut t2) = if c.rectangular {
                    (
                        x86_int((vm.get(v.x) + 1.0) * dw2),
                        x86_int((vm.get(v.y) + 1.0) * dh2),
                    )
                } else {
                    // The original writes these back into the variables.
                    vm.set(v.d, vm.get(v.d) * max_screen_d);
                    vm.set(v.r, vm.get(v.r) - PI * 0.5);
                    let (d, r) = (vm.get(v.d), vm.get(v.r));
                    (x86_int(dw2 + r.cos() * d), x86_int(dh2 + r.sin() * d))
                };
                if !c.wrap {
                    t1 = t1.clamp(0, w_adj.max(0));
                    t2 = t2.clamp(0, h_adj.max(0));
                }
                // NaN stays NaN (→ 0x80000000), as with the original's if-chain.
                let va = vm.get(v.alpha).clamp(0.0, 1.0);
                tab.extend([t1, t2, x86_int(va * 255.0 * 65536.0)]);
            }
            yc_pos = yc_pos.wrapping_add(yc_dpos);
        }
        Prepared::Render(MoveFrame {
            tab,
            xres,
            yres,
            subpixel: c.subpixel,
            blend: c.blend,
            wrap: c.wrap,
            no_movement: c.no_movement,
            buffer: usize::try_from(c.source_buffer - 1).ok(),
        })
    }
}

impl Pixels<Cpu> for DynamicMovement {
    /// The per-row interpolation table (`interptab`, `xres·6 + 6`); its last
    /// six entries are never written by the original (zero here).
    type State = Vec<i32>;

    fn create_state(_: &DynamicMovementConfig, _: &mut rvs_core::backend::CpuDevice) -> Vec<i32> {
        Vec::new()
    }

    fn render(interp: &mut Vec<i32>, f: &MoveFrame, target: &mut CpuTarget<'_>) {
        let size = target.size;
        let (w, h) = (size.w as usize, size.h as usize);
        // The original divides by w_adj / h_adj (crash) or reads outside
        // the frame below 3×3; leave such frames unchanged.
        if w < 3 || h < 3 {
            return;
        }
        let (front, back, buffers) = target.front_back_buffers();
        let source = match f.buffer {
            None => None,
            Some(n) => match buffers.get(n).and_then(Option::as_ref) {
                Some(img) if img.size == size => Some(img.data.as_slice()),
                _ => return, // no buffer: the original returns before drawing
            },
        };
        interp.resize(f.xres * 6 + 6, 0);
        move_pixels(f, source, front, back, interp, w, h);
        if !f.no_movement {
            target.swap();
        }
    }
}

/// `smp_render` with one thread. `source` is the global buffer read instead
/// of `front`; output goes to `back`, or with `no_movement` into `front`.
#[expect(
    clippy::too_many_lines,
    clippy::similar_names,
    reason = "literal port, names as in the original"
)]
#[expect(
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "16.16 fixed point as in the original"
)]
fn move_pixels(
    f: &MoveFrame,
    source: Option<&[Px]>,
    front: &mut [Px],
    back: &mut [Px],
    st: &mut [i32],
    w: usize,
    h: usize,
) {
    let (wi, hi) = (w as i32, h as i32);
    let (w_adj, h_adj) = if f.subpixel {
        ((wi - 2) << 16, (hi - 2) << 16)
    } else {
        ((wi - 1) << 16, (hi - 1) << 16)
    };
    let xres = f.xres;
    let xr3 = xres * 3;
    let xc_dpos = (wi << 16) / (xres as i32 - 1);
    let yc_dpos = (hi << 16) / (f.yres as i32 - 1);
    let tab = |k: usize| f.tab.get(k).copied().unwrap_or(0);
    let (mut yc_pos, mut lypos, mut yl) = (0i32, 0i32, hi);
    let (mut rd, mut bi, mut oi, mut ii) = (0usize, 0usize, 0usize, 0usize);
    while yl > 0 {
        yc_pos += yc_dpos;
        let mut yseek = (yc_pos >> 16) - lypos;
        if yseek == 0 {
            return;
        }
        lypos = yc_pos >> 16;
        for l in 0..xres {
            let s = &mut st[l * 6..l * 6 + 6];
            let (t1, t2, t3) = (tab(rd), tab(rd + 1), tab(rd + 2));
            // Past the last grid row these read the original's interptab
            // memory; the values only matter after the frame's last row.
            s[0] = t1;
            s[1] = t2;
            s[2] = tab(rd + xr3).wrapping_sub(t1) / yseek;
            s[3] = tab(rd + xr3 + 1).wrapping_sub(t2) / yseek;
            s[4] = t3;
            s[5] = tab(rd + xr3 + 2).wrapping_sub(t3) / yseek;
            rd += 3;
        }
        yseek = yseek.min(yl);
        yl -= yseek;
        for _ in 0..yseek.max(0) {
            let (mut l, mut lpos, mut xc_pos, mut sk) = (wi, 0i32, 0i32, 0usize);
            while l > 0 {
                xc_pos += xc_dpos;
                let mut seek = (xc_pos >> 16) - lpos;
                if seek == 0 {
                    return;
                }
                lpos = xc_pos >> 16;
                let (mut xp, mut yp, mut ap) = (st[sk], st[sk + 1], st[sk + 4]);
                let d_a = st[sk + 10].wrapping_sub(ap) / seek;
                let mut d_x = st[sk + 6].wrapping_sub(xp) / seek;
                let mut d_y = st[sk + 7].wrapping_sub(yp) / seek;
                st[sk] = st[sk].wrapping_add(st[sk + 2]);
                st[sk + 1] = st[sk + 1].wrapping_add(st[sk + 3]);
                st[sk + 4] = st[sk + 4].wrapping_add(st[sk + 5]);
                sk += 6;
                seek = seek.min(l);
                l -= seek;
                if seek <= 0 {
                    continue;
                }
                let n = seek as usize;
                if f.no_movement {
                    for _ in 0..n {
                        let src = source.map_or(Px(0), |s| {
                            ii += 1;
                            s[ii - 1]
                        });
                        front[bi] = adj_mmx(src, front[bi], (ap >> 16) as u32);
                        ap = ap.wrapping_add(d_a);
                        bi += 1;
                    }
                    continue;
                }
                let inp = source.unwrap_or(front);
                if f.wrap {
                    xp %= w_adj;
                    yp %= h_adj;
                    if xp < 0 {
                        xp += w_adj;
                    }
                    if yp < 0 {
                        yp += h_adj;
                    }
                    d_x = d_x.clamp(-w_adj + 1, w_adj - 1);
                    d_y = d_y.clamp(-h_adj + 1, h_adj - 1);
                }
                for _ in 0..n {
                    if f.wrap {
                        if xp < 0 {
                            xp += w_adj;
                        } else if xp >= w_adj {
                            xp -= w_adj;
                        }
                        if yp < 0 {
                            yp += h_adj;
                        } else if yp >= h_adj {
                            yp -= h_adj;
                        }
                    } else {
                        if xp < 0 {
                            xp = 0;
                        } else if xp >= w_adj {
                            xp = w_adj - 1;
                        }
                        if yp < 0 {
                            yp = 0;
                        } else if yp >= h_adj {
                            yp = h_adj - 1;
                        }
                    }
                    let i = (xp >> 16) as usize + (yp >> 16) as usize * w;
                    let moved = if f.subpixel {
                        blend4_16_mmx(inp, i, w, xp, yp)
                    } else {
                        inp[i]
                    };
                    back[oi] = if f.blend {
                        let c = adj_mmx(moved, front[bi], (ap >> 16) as u32);
                        ap = ap.wrapping_add(d_a);
                        c
                    } else {
                        moved
                    };
                    bi += 1;
                    oi += 1;
                    xp = xp.wrapping_add(d_x);
                    yp = yp.wrapping_add(d_y);
                }
            }
            st[sk] = st[sk].wrapping_add(st[sk + 2]);
            st[sk + 1] = st[sk + 1].wrapping_add(st[sk + 3]);
            st[sk + 4] = st[sk + 4].wrapping_add(st[sk + 5]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(tab_fn: impl Fn(i32, i32) -> (i32, i32)) -> MoveFrame {
        let mut tab = Vec::new();
        for y in 0..3 {
            for x in 0..3 {
                let (tx, ty) = tab_fn(x, y);
                tab.extend([tx, ty, 255 << 16]);
            }
        }
        MoveFrame {
            tab,
            xres: 3,
            yres: 3,
            subpixel: false,
            blend: false,
            wrap: false,
            no_movement: false,
            buffer: None,
        }
    }

    #[test]
    fn identity_grid_copies_the_frame() {
        // 4×4 frame, 2×2 cells; vertex (x, y) maps to pixel (2x, 2y): identity.
        let f = frame(|x, y| ((x * 2) << 16, (y * 2) << 16));
        let front: Vec<Px> = (0..16).map(Px).collect();
        let (mut work, mut back) = (front.clone(), vec![Px(99); 16]);
        let mut st = vec![0; 3 * 6 + 6];
        move_pixels(&f, None, &mut work, &mut back, &mut st, 4, 4);
        // Non-subpixel clamps to w_adj − 1 = (w−1)·65536 − 1: last column and
        // row read from column/row w−2 as in the original.
        let expect: Vec<u32> = [0, 1, 2, 2, 4, 5, 6, 6, 8, 9, 10, 10, 8, 9, 10, 10].to_vec();
        assert_eq!(back.iter().map(|p| p.0).collect::<Vec<_>>(), expect);
    }

    #[test]
    fn bilinear_mmx() {
        let src = [Px(0), Px(255), Px(0), Px(255)];
        // Halfway in x (0x80): rows (0·127 + 255·128) >> 8 = 127; the y pass
        // weights by 255, not 256, so even fy = 0 gives 127·255 >> 8 = 126
        // (the original's mmx_blend4_revn = 0xff: slight darkening).
        assert_eq!(blend4_16_mmx(&src, 0, 2, 0x8000, 0).0 & 0xff, 126);
    }
}
