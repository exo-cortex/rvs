//! SuperScope (original `r_sscope.cpp`): EEL code places `n` points per
//! frame (`x`, `y` in −1..1, colour, skip), drawn as dots or connected lines.
//!
//! ```text
//! init (once) ─► frame ─► beat (on beats) ─► point × n   (i = 0..1, v = audio)
//! ```
//!
//! Differs on purpose (`wiki/legacy/deviations.md`): the last point's audio
//! sample doesn't read one past the end; lines with an endpoint beyond
//! ±2²⁴ px (or NaN) are skipped instead of drawn with overflowed arithmetic.

#![expect(
    clippy::many_single_char_names,
    reason = "EEL variable names (x, y, i, v, n, b, …)"
)]

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{CodeLang, ParamKind, ParamPath, ParamSpec};
use rvs_core::{
    BlendMode, Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px, Rgb,
};
use rvs_eel::{Code, VarId, Vm};
use rvs_preset::text::encode_win1252;
use serde::{Deserialize, Serialize};

use crate::blend::line_blend;
use crate::codec::Payload;
use crate::draw::Canvas;
use crate::eel::{FrameHost, x86_int};
use crate::render::common::{AudioChannel, ColorCycle, TooManyColors, channel_data, legacy_colors};
use crate::render::ring::{CHANNEL, COLORS};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScopeSource {
    #[default]
    Waveform,
    Spectrum,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DrawMode {
    #[default]
    Dots,
    Lines,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SuperscopeConfig {
    pub init: String,
    pub frame: String,
    pub beat: String,
    pub point: String,
    pub source: ScopeSource,
    pub channel: AudioChannel,
    pub draw_mode: DrawMode,
    pub colors: Vec<Rgb>,
}

impl Default for SuperscopeConfig {
    fn default() -> Self {
        SuperscopeConfig {
            init: "n=800".into(),
            frame: "t=t-0.05".into(),
            beat: String::new(),
            point: "d=i+v*0.2; r=t+i*$PI*4; x=cos(r)*d; y=sin(r)*d".into(),
            source: ScopeSource::Waveform,
            channel: AudioChannel::Center,
            draw_mode: DrawMode::Dots,
            colors: vec![Rgb {
                r: 255,
                g: 255,
                b: 255,
            }],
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
        label: "Point",
        help: None,
        kind: CODE,
        group: None,
    },
    ParamSpec {
        key: "source",
        label: "Source",
        help: None,
        kind: ParamKind::Select {
            options: &["Waveform", "Spectrum"],
        },
        group: None,
    },
    CHANNEL,
    ParamSpec {
        key: "draw_mode",
        label: "Draw As",
        help: None,
        kind: ParamKind::Select {
            options: &["Dots", "Lines"],
        },
        group: None,
    },
    COLORS,
];
rvs_core::impl_params_via_serde!(SuperscopeConfig, SCHEMA);

impl SuperscopeConfig {
    /// `load_config`: code (byte 1 → four sized strings, else four 256-byte
    /// fields), which_ch (bits 0–1 channel, bit 2 spectrum), colours (more
    /// than 16 → none), mode.
    pub fn from_legacy(data: &[u8]) -> Self {
        let mut c = SuperscopeConfig::default();
        let mut p = Payload::new(data);
        let mut code = [&mut c.point, &mut c.frame, &mut c.beat, &mut c.init];
        if data.first() == Some(&1) {
            p.bytes(1);
            for s in code {
                *s = p.load_string();
            }
        } else if let Some(fields) = p.bytes(1024) {
            for (s, f) in code.iter_mut().zip(fields.chunks(256)) {
                **s = rvs_preset::text::decode_win1252(
                    f.iter().position(|&b| b == 0).map_or(f, |k| &f[..k]),
                );
            }
        }
        if let Some(ch) = p.i32() {
            c.channel = match ch & 3 {
                0 => AudioChannel::Left,
                1 => AudioChannel::Right,
                _ => AudioChannel::Center,
            };
            c.source = if ch & 4 != 0 {
                ScopeSource::Spectrum
            } else {
                ScopeSource::Waveform
            };
        }
        c.colors = legacy_colors(&mut p, TooManyColors::None);
        if let Some(m) = p.i32() {
            c.draw_mode = if m != 0 {
                DrawMode::Lines
            } else {
                DrawMode::Dots
            };
        }
        c
    }
}

/// The variables the effect sets and reads (`registerVar` in the original).
#[derive(Debug)]
struct Vars {
    n: VarId,
    b: VarId,
    x: VarId,
    y: VarId,
    i: VarId,
    v: VarId,
    w: VarId,
    h: VarId,
    red: VarId,
    green: VarId,
    blue: VarId,
    linesize: VarId,
    skip: VarId,
    drawmode: VarId,
}

#[derive(Debug)]
pub struct Superscope {
    vm: Vm,
    vars: Vars,
    /// point, frame, beat, init (the original's `codehandle` order).
    code: [Code; 4],
    inited: bool,
    cycle: ColorCycle,
}

impl Superscope {
    fn compile(&mut self, c: &SuperscopeConfig) {
        let src = [&c.point, &c.frame, &c.beat, &c.init];
        self.code = src.map(|s| self.vm.compile(&encode_win1252(s)));
    }
}

#[derive(Debug, Clone, Copy)]
enum Op {
    Dot(usize, Px),
    Line([i32; 4], Px, i32),
}

#[derive(Debug, Clone)]
pub struct ScopeFrame {
    ops: Vec<Op>,
    mode: BlendMode,
}

impl Effect for Superscope {
    type Config = SuperscopeConfig;
    type Frame = ScopeFrame;

    const INFO: EffectInfo = EffectInfo {
        key: "render/superscope",
        group: Group::Render,
        name: "SuperScope",
        help: "Points and lines placed by EEL code.",
        legacy: Some(LegacyId::Builtin(36)),
        can_have_children: false,
    };

    fn new(c: &SuperscopeConfig, _: &mut SetupCx<'_>) -> Self {
        let mut vm = Vm::new();
        let mut var = |name| vm.var(name);
        let vars = Vars {
            n: var("n"),
            b: var("b"),
            x: var("x"),
            y: var("y"),
            i: var("i"),
            v: var("v"),
            w: var("w"),
            h: var("h"),
            red: var("red"),
            green: var("green"),
            blue: var("blue"),
            linesize: var("linesize"),
            skip: var("skip"),
            drawmode: var("drawmode"),
        };
        vm.set(vars.n, 100.0);
        let code = std::array::from_fn(|_| vm.compile(b""));
        let mut s = Superscope {
            vm,
            vars,
            code,
            inited: false,
            cycle: ColorCycle::default(),
        };
        s.compile(c);
        s
    }

    /// The original recompiles but keeps variables and doesn't rerun init.
    fn reconfigure(&mut self, c: &SuperscopeConfig, _: &ParamPath, _: &mut SetupCx<'_>) {
        self.compile(c);
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one loop, as in the original render()"
    )]
    fn prepare(&mut self, c: &SuperscopeConfig, cx: &mut FrameCx<'_>) -> Prepared<ScopeFrame> {
        if cx.preinit {
            return Prepared::Passthrough;
        }
        let Some(color) = self.cycle.next(&c.colors) else {
            return Prepared::Passthrough;
        };
        let spectrum = c.source == ScopeSource::Spectrum;
        let fa = channel_data(&cx.audio.legacy, !spectrum, c.channel);
        let xorv = if spectrum { 0 } else { 128 };
        let (w, h) = (
            i32::try_from(cx.size.w).unwrap_or(0),
            i32::try_from(cx.size.h).unwrap_or(0),
        );
        let (vm, v) = (&mut self.vm, &self.vars);
        let channel = |s: u32| f64::from((color.0 >> s) & 0xff) / 255.0;
        vm.set(v.h, f64::from(h));
        vm.set(v.w, f64::from(w));
        vm.set(v.b, if cx.beat { 1.0 } else { 0.0 });
        vm.set(v.blue, channel(0));
        vm.set(v.green, channel(8));
        vm.set(v.red, channel(16));
        vm.set(v.skip, 0.0);
        vm.set(v.linesize, f64::from(cx.render.line_width));
        vm.set(
            v.drawmode,
            if c.draw_mode == DrawMode::Lines {
                1.0
            } else {
                0.0
            },
        );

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
        let mut ops = Vec::new();
        if !point.is_empty() {
            let additive = cx.render.line_blend == BlendMode::Additive;
            let l = x86_int(vm.get(v.n)).min(128 * 1024);
            let (mut candraw, mut lx, mut ly) = (false, 0, 0);
            for a in 0..l.max(0) {
                let r = f64::from(a) * 576.0 / f64::from(l);
                let ri = x86_int(r);
                let s1 = r - f64::from(ri);
                let ri = usize::try_from(ri).unwrap_or(0);
                // fa[ri + 1] for the last sample is one past the end in the
                // original; the last sample is reused here.
                let (s0, s1v) = (
                    fa[ri] ^ xorv,
                    fa.get(ri + 1).copied().unwrap_or(fa[575]) ^ xorv,
                );
                let yr = f64::from(s0) * (1.0 - s1) + f64::from(s1v) * s1;
                vm.set(v.v, yr / 128.0 - 1.0);
                vm.set(v.i, f64::from(a) / f64::from(l - 1));
                vm.set(v.skip, 0.0);
                vm.run(point, globals, &mut host);
                let x = x86_int((vm.get(v.x) + 1.0) * f64::from(w) * 0.5);
                let y = x86_int((vm.get(v.y) + 1.0) * f64::from(h) * 0.5);
                if vm.get(v.skip) < 0.00001 {
                    let makeint = |t: f64| {
                        if t <= 0.0 {
                            0
                        } else if t >= 1.0 {
                            255
                        } else {
                            x86_int(t * 255.0)
                        }
                    };
                    let this = makeint(vm.get(v.blue))
                        | makeint(vm.get(v.green)).wrapping_shl(8)
                        | makeint(vm.get(v.red)).wrapping_shl(16);
                    let this = Px(this.cast_unsigned());
                    if vm.get(v.drawmode) < 0.00001 {
                        if (0..h).contains(&y) && (0..w).contains(&x) {
                            ops.push(Op::Dot(usize::try_from(y * w + x).unwrap_or(0), this));
                        }
                    } else if candraw && (this.0 & 0xff_ffff != 0 || !additive) {
                        const LIMIT: i32 = 1 << 24;
                        if [lx, ly, x, y].iter().all(|c| (-LIMIT..=LIMIT).contains(c)) {
                            ops.push(Op::Line(
                                [lx, ly, x, y],
                                this,
                                x86_int(vm.get(v.linesize) + 0.5),
                            ));
                        }
                    }
                }
                candraw = true;
                (lx, ly) = (x, y);
            }
        }
        Prepared::Render(ScopeFrame {
            ops,
            mode: cx.render.line_blend,
        })
    }
}

impl Pixels<Cpu> for Superscope {
    type State = ();
    fn create_state(_: &SuperscopeConfig, _: &mut rvs_core::backend::CpuDevice) {}
    fn render((): &mut (), f: &ScopeFrame, t: &mut CpuTarget<'_>) {
        let (w, h) = (t.size.w.cast_signed(), t.size.h.cast_signed());
        let mut cv = Canvas {
            fb: t.front_mut(),
            width: w,
            height: h,
            mode: f.mode,
        };
        for op in &f.ops {
            match *op {
                Op::Dot(i, c) => {
                    if let Some(p) = cv.fb.get_mut(i) {
                        *p = line_blend(f.mode, *p, c);
                    }
                }
                Op::Line([x1, y1, x2, y2], c, lw) => cv.line(x1, y1, x2, y2, c, lw),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_new_format() {
        let mut d = vec![1u8];
        for s in [&b"x=i"[..], b"t=t+1", b"", b"n=4"] {
            d.extend((i32::try_from(s.len()).unwrap() + 1).to_le_bytes());
            d.extend(s);
            d.push(0);
        }
        d.extend((2i32 | 4).to_le_bytes()); // center, spectrum
        d.extend(1i32.to_le_bytes());
        d.extend(0x0000_00ffi32.to_le_bytes()); // legacy int: blue low byte
        d.extend(1i32.to_le_bytes());
        let c = SuperscopeConfig::from_legacy(&d);
        assert_eq!(
            (c.point.as_str(), c.frame.as_str(), c.init.as_str()),
            ("x=i", "t=t+1", "n=4")
        );
        assert_eq!(
            (c.source, c.channel, c.draw_mode),
            (ScopeSource::Spectrum, AudioChannel::Center, DrawMode::Lines)
        );
        assert_eq!(c.colors, [Rgb { r: 0, g: 0, b: 255 }]);
    }
}
