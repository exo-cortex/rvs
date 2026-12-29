//! Dynamic Shift (original `r_shift.cpp`): shifts the whole frame by `x`,
//! `y` pixels from EEL code (bilinear for fractions), optionally blended
//! with the unshifted frame by `alpha`. Uncovered parts turn black.
//!
//! As in the original, `w`, `h`, `b` are set even on preinit frames, init
//! reruns after a resize (with `x = y = 0`, `alpha = 0.5`), and the
//! bilinear version never fills the last row and column.

#![expect(
    clippy::many_single_char_names,
    clippy::similar_names,
    reason = "names as in the original (endx, endy, xa, ya, …)"
)]

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{CodeLang, ParamKind, ParamPath, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px, Size};
use rvs_eel::{Code, VarId, Vm};
use rvs_preset::text::encode_win1252;
use serde::{Deserialize, Serialize};

use crate::blend::{adj_mmx, blend4_mmx};
use crate::codec::Payload;
use crate::eel::{FrameHost, x86_int};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DynamicShiftConfig {
    pub init: String,
    pub frame: String,
    pub beat: String,
    /// Blend with the frame by `alpha`.
    pub blend: bool,
    pub subpixel: bool,
}

impl Default for DynamicShiftConfig {
    fn default() -> Self {
        DynamicShiftConfig {
            init: "d=0;".into(),
            frame: "x=sin(d)*1.4; y=1.4*cos(d); d=d+0.01;".into(),
            beat: "d=d+2.0".into(),
            blend: false,
            subpixel: true,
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
        key: "blend",
        label: "Blend",
        help: None,
        kind: ParamKind::Bool,
        group: None,
    },
    ParamSpec {
        key: "subpixel",
        label: "Bilinear Filtering",
        help: None,
        kind: ParamKind::Bool,
        group: None,
    },
];
rvs_core::impl_params_via_serde!(DynamicShiftConfig, SCHEMA);

impl DynamicShiftConfig {
    /// `load_config`: init, frame, beat code (3 blocks), blend, subpixel.
    pub fn from_legacy(data: &[u8]) -> Self {
        let mut p = Payload::new(data);
        let mut c = Self::default();
        [c.init, c.frame, c.beat] = p.code_blocks();
        if let Some(v) = p.i32() {
            c.blend = v != 0;
        }
        if let Some(v) = p.i32() {
            c.subpixel = v != 0;
        }
        c
    }
}

#[derive(Debug)]
struct Vars {
    x: VarId,
    y: VarId,
    w: VarId,
    h: VarId,
    b: VarId,
    alpha: VarId,
}

#[derive(Debug)]
pub struct DynamicShift {
    vm: Vm,
    vars: Vars,
    /// init, frame, beat.
    code: [Code; 3],
    inited_at: Option<Size>,
}

impl DynamicShift {
    fn compile(&mut self, c: &DynamicShiftConfig) {
        let src = [&c.init, &c.frame, &c.beat];
        self.code = src.map(|s| self.vm.compile(&encode_win1252(s)));
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ShiftFrame {
    x: f64,
    y: f64,
    /// `Some(alpha)` when blending (1..=254).
    blend: Option<u32>,
    subpixel: bool,
}

impl Effect for DynamicShift {
    type Config = DynamicShiftConfig;
    type Frame = ShiftFrame;

    const INFO: EffectInfo = EffectInfo {
        key: "trans/dynamic-shift",
        group: Group::Trans,
        name: "Dynamic Shift",
        help: "Shifts the image by code-controlled amounts.",
        legacy: Some(LegacyId::Builtin(42)),
        reference: rvs_core::Reference::Original("r_shift.cpp"),
        can_have_children: false,
    };

    fn new(c: &DynamicShiftConfig, _: &mut SetupCx<'_>) -> Self {
        let mut vm = Vm::new();
        let vars = Vars {
            x: vm.var("x"),
            y: vm.var("y"),
            w: vm.var("w"),
            h: vm.var("h"),
            b: vm.var("b"),
            alpha: vm.var("alpha"),
        };
        let code = std::array::from_fn(|_| vm.compile(b""));
        let mut s = DynamicShift {
            vm,
            vars,
            code,
            inited_at: None,
        };
        s.compile(c);
        s
    }

    /// The original recompiles but keeps variables and doesn't rerun init.
    fn reconfigure(&mut self, c: &DynamicShiftConfig, _: &ParamPath, _: &mut SetupCx<'_>) {
        self.compile(c);
    }

    fn prepare(&mut self, c: &DynamicShiftConfig, cx: &mut FrameCx<'_>) -> Prepared<ShiftFrame> {
        let (vm, v) = (&mut self.vm, &self.vars);
        vm.set(v.w, f64::from(cx.size.w));
        vm.set(v.h, f64::from(cx.size.h));
        vm.set(v.b, if cx.beat { 1.0 } else { 0.0 });
        if cx.preinit {
            return Prepared::Passthrough;
        }
        let mut host = FrameHost {
            audio: cx.audio,
            time: cx.time,
        };
        let globals = &mut *cx.globals;
        let [init, frame, beat] = &self.code;
        if !init.is_empty() && self.inited_at != Some(cx.size) {
            self.inited_at = Some(cx.size);
            vm.set(v.x, 0.0);
            vm.set(v.y, 0.0);
            vm.set(v.alpha, 0.5);
            vm.run(init, globals, &mut host);
        }
        vm.run(frame, globals, &mut host);
        if cx.beat {
            vm.run(beat, globals, &mut host);
        }
        let mut blend = None;
        if c.blend {
            let a = x86_int(vm.get(v.alpha) * 255.0);
            if a <= 0 {
                return Prepared::Passthrough;
            }
            if a < 255 {
                blend = u32::try_from(a).ok();
            }
        }
        Prepared::Render(ShiftFrame {
            x: vm.get(v.x),
            y: vm.get(v.y),
            blend,
            subpixel: c.subpixel,
        })
    }
}

impl Pixels<Cpu> for DynamicShift {
    type State = ();
    fn create_state(_: &DynamicShiftConfig, _: &mut rvs_core::backend::CpuDevice) {}

    #[expect(
        clippy::cast_sign_loss,
        clippy::cast_possible_wrap,
        reason = "frame sizes"
    )]
    fn render((): &mut (), f: &ShiftFrame, target: &mut CpuTarget<'_>) {
        let (w, h) = (target.size.w as i32, target.size.h as i32);
        let wu = w as usize;
        let (src, dst) = target.src_dst();
        let (mut xa, mut ya) = (x86_int(f.x), x86_int(f.y));
        // Region that receives shifted pixels; the rest is black.
        let (endx, endy, sample): (i32, i32, Box<dyn Fn(usize) -> Px>) = if f.subpixel {
            let part = |v: f64, a: &mut i32| {
                let p = x86_int((v - f64::from(x86_int(v))) * 255.0);
                let p = if p < 0 {
                    -p
                } else {
                    *a += 1;
                    255 - p
                };
                p.clamp(0, 255).cast_unsigned()
            };
            let (xpart, ypart) = (part(f.x, &mut xa), part(f.y, &mut ya));
            ya = ya.clamp(1 - h, h - 1);
            xa = xa.clamp(1 - w, w - 1);
            let endy = (h - 1 + ya).min(h - 1).max(0);
            let endx = (w - 1 + xa).min(w - 1).max(0);
            (
                endx,
                endy,
                Box::new(move |i| blend4_mmx(src, i, wu, xpart, ypart)),
            )
        } else {
            let endy = (h + ya).min(h);
            let endx = (w + xa).min(w);
            (endx, endy, Box::new(move |i| src[i]))
        };
        for y in 0..h {
            for x in 0..w {
                let o = (y * w + x) as usize;
                let inside = y >= ya && y < endy && x >= xa && x < endx;
                let moved = if inside {
                    sample(((y - ya) * w + (x - xa)) as usize)
                } else {
                    Px(0)
                };
                dst[o] = match f.blend {
                    Some(a) => adj_mmx(moved, src[o], a),
                    None => moved,
                };
            }
        }
        drop(sample);
        target.swap();
    }
}
