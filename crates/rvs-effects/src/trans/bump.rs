//! Bump (original `r_bump.cpp`): treats brightness (of the frame or a
//! global buffer) as height and lights it from a point placed by EEL code.
//!
//! ```text
//! init (once) ─► frame ─► beat (on beats)        vars: x, y, isbeat, islbeat, bi
//! per inner pixel: slope from the 4 neighbours vs. the light position
//!                  ─► brighten by slope·depth (capped at 254), blend
//! ```
//!
//! As in the original, `isbeat`/`islbeat` are set *after* the code ran (the
//! code sees last frame's values), `bi` scales the depth and the scaled
//! depth persists while a beat depth glides back. The border stays black.

#![expect(clippy::many_single_char_names, reason = "names as in the original")]

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{CodeLang, ParamKind, ParamPath, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px};
use rvs_eel::{Code, VarId, Vm};
use rvs_preset::text::encode_win1252;
use serde::{Deserialize, Serialize};

use crate::codec::Payload;
use crate::eel::{FrameHost, x86_int};
use crate::render::common::{SIMPLE_BLEND, SimpleBlend};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[expect(clippy::struct_excessive_bools, reason = "the original's flags")]
pub struct BumpConfig {
    pub init: String,
    pub frame: String,
    pub beat: String,
    pub depth: i64,
    pub on_beat: bool,
    pub beat_depth: i64,
    pub beat_duration: i64,
    pub blend_mode: SimpleBlend,
    pub show_light: bool,
    pub invert: bool,
    /// `x`, `y` in 0..100 instead of 0..1 (presets saved before the option).
    pub old_style: bool,
    /// Height from global buffer 1..=8 instead of the frame (0 = frame).
    pub depth_buffer: i64,
}

impl Default for BumpConfig {
    fn default() -> Self {
        BumpConfig {
            init: "t=0;".into(),
            frame: "x=0.5+cos(t)*0.3;\r\ny=0.5+sin(t)*0.3;\r\nt=t+0.1;".into(),
            beat: String::new(),
            depth: 30,
            on_beat: false,
            beat_depth: 100,
            beat_duration: 15,
            blend_mode: SimpleBlend::Replace,
            show_light: false,
            invert: false,
            old_style: false,
            depth_buffer: 0,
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
        key: "depth",
        label: "Depth",
        help: None,
        kind: ParamKind::Int { min: 1, max: 100 },
        group: None,
    },
    flag("on_beat", "On Beat"),
    ParamSpec {
        key: "beat_depth",
        label: "Beat Depth",
        help: None,
        kind: ParamKind::Int { min: 1, max: 100 },
        group: None,
    },
    ParamSpec {
        key: "beat_duration",
        label: "Beat Duration",
        help: None,
        kind: ParamKind::Int { min: 1, max: 100 },
        group: None,
    },
    SIMPLE_BLEND,
    flag("show_light", "Show Light Position"),
    flag("invert", "Invert Depth"),
    flag("old_style", "Old Style Coordinates"),
    ParamSpec {
        key: "depth_buffer",
        label: "Depth Buffer",
        help: None,
        kind: ParamKind::Int { min: 0, max: 8 },
        group: None,
    },
];
rvs_core::impl_params_via_serde!(BumpConfig, SCHEMA);

impl BumpConfig {
    /// `load_config`: enabled, onbeat, durFrames, depth, depth2, blend,
    /// blendavg, frame/beat/init code, showlight, invert, oldstyle (missing
    /// → on), buffern.
    pub fn from_legacy(data: &[u8]) -> (Self, bool) {
        let mut p = Payload::new(data);
        let d = Self::default();
        let enabled = p.i32().is_none_or(|v| v != 0);
        let on_beat = p.i32().is_some_and(|v| v != 0);
        let beat_duration = p.i32().map_or(d.beat_duration, i64::from);
        let depth = p.i32().map_or(d.depth, i64::from);
        let beat_depth = p.i32().map_or(d.beat_depth, i64::from);
        let additive = p.i32().is_some_and(|v| v != 0);
        let average = p.i32().is_some_and(|v| v != 0);
        let frame = p.load_string();
        let beat = p.load_string();
        let init = p.load_string();
        let show_light = p.i32().is_some_and(|v| v != 0);
        let invert = p.i32().is_some_and(|v| v != 0);
        let old_style = p.i32().is_none_or(|v| v != 0);
        let depth_buffer = p.i32().map_or(0, i64::from);
        let c = BumpConfig {
            init,
            frame,
            beat,
            depth,
            on_beat,
            beat_depth,
            beat_duration,
            blend_mode: SimpleBlend::from_flags(additive, average),
            show_light,
            invert,
            old_style,
            depth_buffer,
        };
        (c, enabled)
    }
}

#[derive(Debug)]
struct Vars {
    x: VarId,
    y: VarId,
    isbeat: VarId,
    islbeat: VarId,
    bi: VarId,
}

#[derive(Debug)]
pub struct Bump {
    vm: Vm,
    vars: Vars,
    /// frame, beat, init.
    code: [Code; 3],
    inited: bool,
    this_depth: i64,
    frames_left: i64,
}

impl Bump {
    fn compile(&mut self, c: &BumpConfig) {
        let src = [&c.frame, &c.beat, &c.init];
        self.code = src.map(|s| self.vm.compile(&encode_win1252(s)));
    }
}

#[derive(Debug, Clone, Copy)]
pub struct BumpFrame {
    light: (i32, i32),
    depth_scaled: i32,
    show_light: bool,
    invert: bool,
    blend: SimpleBlend,
    buffer: Option<usize>,
}

impl Effect for Bump {
    type Config = BumpConfig;
    type Frame = BumpFrame;

    const INFO: EffectInfo = EffectInfo {
        key: "trans/bump",
        group: Group::Trans,
        name: "Bump",
        help: "Lights the image as a height map.",
        legacy: Some(LegacyId::Builtin(29)),
        reference: rvs_core::Reference::Original("r_bump.cpp"),
        can_have_children: false,
    };

    fn new(c: &BumpConfig, _: &mut SetupCx<'_>) -> Self {
        let mut vm = Vm::new();
        let vars = Vars {
            x: vm.var("x"),
            y: vm.var("y"),
            isbeat: vm.var("isbeat"),
            islbeat: vm.var("islbeat"),
            bi: vm.var("bi"),
        };
        vm.set(vars.bi, 1.0);
        let code = std::array::from_fn(|_| vm.compile(b""));
        let mut b = Bump {
            vm,
            vars,
            code,
            inited: false,
            this_depth: c.depth,
            frames_left: 0,
        };
        b.compile(c);
        b
    }

    /// The original recompiles but keeps variables and doesn't rerun init.
    fn reconfigure(&mut self, c: &BumpConfig, _: &ParamPath, _: &mut SetupCx<'_>) {
        self.compile(c);
    }

    #[expect(clippy::cast_precision_loss, reason = "the original's int conversions")]
    fn prepare(&mut self, c: &BumpConfig, cx: &mut FrameCx<'_>) -> Prepared<BumpFrame> {
        if cx.preinit {
            return Prepared::Passthrough;
        }
        let (w, h) = (
            i32::try_from(cx.size.w).unwrap_or(0),
            i32::try_from(cx.size.h).unwrap_or(0),
        );
        let (vm, v) = (&mut self.vm, &self.vars);
        let mut host = FrameHost {
            audio: cx.audio,
            time: cx.time,
        };
        let globals = &mut *cx.globals;
        let [frame, beat, init] = &self.code;
        if !self.inited {
            vm.run(init, globals, &mut host);
            self.inited = true;
        }
        vm.run(frame, globals, &mut host);
        if cx.beat {
            vm.run(beat, globals, &mut host);
        }
        vm.set(v.isbeat, if cx.beat { -1.0 } else { 1.0 });
        vm.set(v.islbeat, if self.frames_left != 0 { -1.0 } else { 1.0 });
        if c.on_beat && cx.beat {
            self.this_depth = c.beat_depth;
            self.frames_left = c.beat_duration;
        } else if self.frames_left == 0 {
            self.this_depth = c.depth;
        }
        let scale = if c.old_style { 100.0 } else { 1.0 };
        let lx = x86_int(vm.get(v.x) / scale * f64::from(w)).clamp(0, w);
        let ly = x86_int(vm.get(v.y) / scale * f64::from(h)).clamp(0, h);
        let bi = vm.get(v.bi).clamp(0.0, 1.0);
        vm.set(v.bi, bi);
        self.this_depth = i64::from(x86_int(self.this_depth as f64 * bi));
        let depth_scaled = i32::try_from((self.this_depth << 8) / 100).unwrap_or(0);
        if self.frames_left != 0 {
            self.frames_left -= 1;
            if self.frames_left != 0 {
                let a = (c.depth - c.beat_depth).abs() / c.beat_duration.max(1);
                self.this_depth += a * if c.beat_depth > c.depth { -1 } else { 1 };
            }
        }
        Prepared::Render(BumpFrame {
            light: (lx, ly),
            depth_scaled,
            show_light: c.show_light,
            invert: c.invert,
            blend: c.blend_mode,
            buffer: usize::try_from(c.depth_buffer - 1).ok(),
        })
    }
}

/// `depthof`: the brightest channel (inverted on request).
fn depth_of(c: Px, invert: bool) -> i32 {
    let r = ((c.0 & 0xff).max((c.0 >> 8) & 0xff).max((c.0 >> 16) & 0xff)).cast_signed();
    if invert { 255 - r } else { r }
}

/// `setdepth(l, c)`: add `l` to each channel, capped at 254 (top byte 0).
fn set_depth(l: i32, c: Px) -> Px {
    let c = c.0.cast_signed();
    let r = ((c & 0xff) + l).min(254)
        | ((c & 0xff00) + (l << 8)).min(254 << 8)
        | ((c & 0xff_0000) + (l << 16)).min(254 << 16);
    Px(r.cast_unsigned())
}

impl Pixels<Cpu> for Bump {
    type State = ();
    fn create_state(_: &BumpConfig, _: &mut rvs_core::backend::CpuDevice) {}

    #[expect(
        clippy::cast_sign_loss,
        clippy::cast_possible_wrap,
        reason = "frame sizes"
    )]
    fn render((): &mut (), f: &BumpFrame, target: &mut CpuTarget<'_>) {
        let size = target.size;
        let (w, h) = (size.w as i32, size.h as i32);
        let wu = w as usize;
        let (front, back, buffers) = target.front_back_buffers();
        let depth: &[Px] = match f.buffer {
            None => front,
            Some(n) => match buffers.get(n).and_then(Option::as_ref) {
                Some(img) if img.size == size => &img.data,
                _ => return, // no buffer: the original returns before drawing
            },
        };
        let own = f.buffer.is_none();
        back.fill(Px(0));
        let (cx, cy) = f.light;
        if f.show_light
            && let Some(p) = back.get_mut((cx + cy * w) as usize)
        {
            *p = Px(0xff_ffff);
        }
        for y in 1..h - 1 {
            let ly = y - cy;
            for x in 1..w - 1 {
                let i = (y * w + x) as usize;
                let (m1, p1, mw, pw) = (depth[i - 1], depth[i + 1], depth[i - wu], depth[i + wu]);
                if own && m1.0 == 0 && p1.0 == 0 && mw.0 == 0 && pw.0 == 0 {
                    continue;
                }
                let lx = x - cx;
                let c1 = 127 - (depth_of(p1, f.invert) - depth_of(m1, f.invert) - lx).abs();
                let c2 = 127 - (depth_of(pw, f.invert) - depth_of(mw, f.invert) - ly).abs();
                let lit = if c1 <= 0 || c2 <= 0 {
                    set_depth(0, front[i])
                } else {
                    set_depth(
                        c1.wrapping_mul(c2).wrapping_mul(f.depth_scaled) >> (8 + 6),
                        front[i],
                    )
                };
                back[i] = f.blend.apply(front[i], lit);
            }
        }
        target.swap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_depth_caps_at_254() {
        assert_eq!(set_depth(0, Px(0x00ff_80ff)).0, 0x00fe_80fe);
        assert_eq!(set_depth(10, Px(0x0010_20f8)).0, 0x001a_2afe);
    }
}
