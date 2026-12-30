//! Texer II (APE "Acko.net: Texer II", no 2.81 source): EEL code places `n`
//! copies of an image (particles), each with position, size, colour tint
//! and mirroring (negative sizes), drawn with the line blend mode.
//!
//! Reference: vis_avs `e_texer2.cpp` (`dev`), MMX inline assembly. Per
//! pixel, `t = (texel · colour) >> 8` per byte, then the blend:
//!
//! ```text
//! non-scaling (resize off): the image at its own size, (w−1)×(h−1) texels drawn
//! scaling (resize on):      bilinear texel, rows first, weights 255 − f / f
//! ```
//!
//! As in vis_avs, every frame starts with `x = y = v = i = 0`, `sizex = sizey
//! = red = green = blue = 1`, `skip = 0` (only `n` and user variables carry),
//! init also runs on preinit frames, and particles are drawn then too.
//! Differs (`wiki/legacy/deviations.md`): the non-scaling Adjustable blend
//! uses the alpha the vis_avs comment names (its code reads an unset MMX
//! register).

#![expect(clippy::many_single_char_names, reason = "names as in the reference")]

use std::sync::Arc;

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{CodeLang, ParamKind, ParamPath, ParamSpec};
use rvs_core::{
    BlendMode, Cpu, CpuTarget, Effect, EffectInfo, Group, Image, LegacyId, Pixels, Prepared, Px,
    Size,
};
use rvs_eel::{Code, VarId, Vm};
use rvs_preset::text::{decode_win1252, encode_win1252};
use serde::{Deserialize, Serialize};

use crate::codec::Payload;
use crate::eel::{FrameHost, x86_int};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TexerVersion {
    /// Texer II as in AVS 2.81d: wrapping only once.
    #[serde(rename = "2.81d")]
    V281d,
    #[default]
    Current,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Texer2Config {
    pub version: TexerVersion,
    /// Image next to the preset; empty = the built-in sprite.
    pub image: String,
    /// Scale particles by `sizex`/`sizey` (bilinear).
    pub resize: bool,
    /// Particles leaving one edge reappear at the other.
    pub wrap: bool,
    /// Tint by `red`/`green`/`blue`.
    pub colorize: bool,
    pub init: String,
    pub frame: String,
    pub beat: String,
    pub point: String,
}

impl Default for Texer2Config {
    fn default() -> Self {
        Texer2Config {
            version: TexerVersion::Current,
            image: String::new(),
            resize: false,
            wrap: false,
            colorize: true,
            init: "n=50;".into(),
            frame: String::new(),
            beat: String::new(),
            point: "x=sin(i*$pi*2)*0.8; y=cos(i*$pi*2)*0.8;".into(),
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
        key: "version",
        label: "Version",
        help: None,
        kind: ParamKind::Select {
            options: &["2.81d", "Current"],
        },
        group: None,
    },
    ParamSpec {
        key: "image",
        label: "Image",
        help: None,
        kind: ParamKind::Resource {
            kind: rvs_core::params::ResourceKind::Image,
        },
        group: None,
    },
    flag("resize", "Resize"),
    flag("wrap", "Wrap"),
    flag("colorize", "Colorize"),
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
];
rvs_core::impl_params_via_serde!(Texer2Config, SCHEMA);

impl Texer2Config {
    /// `load_legacy`: version (outside 0..=1 → 2.81d), image (260 bytes,
    /// NUL-terminated), resize, wrap, colorize, 4 unused bytes, init,
    /// frame, beat, point (vis_avs string layout).
    pub fn from_legacy(data: &[u8]) -> Self {
        let mut p = Payload::new(data);
        let version = if p.i32() == Some(1) {
            TexerVersion::Current
        } else {
            TexerVersion::V281d
        };
        let mut c = Texer2Config {
            version,
            ..Self::default()
        };
        if let Some(name) = p.bytes(260) {
            c.image = decode_win1252(
                name.iter()
                    .position(|&b| b == 0)
                    .map_or(name, |k| &name[..k]),
            );
        }
        c.resize = p.i32().is_some_and(|v| v != 0);
        c.wrap = p.i32().is_some_and(|v| v != 0);
        c.colorize = p.i32().is_none_or(|v| v != 0);
        p.bytes(4);
        c.init = p.sized_string();
        c.frame = p.sized_string();
        c.beat = p.sized_string();
        c.point = p.sized_string();
        c
    }
}

/// The image in its four orientations: normal, mirrored (x), flipped (y),
/// rotated by 180°.
#[derive(Debug)]
pub struct Textures {
    size: Size,
    views: [Vec<Px>; 4],
}

impl Textures {
    fn new(img: &Image) -> Self {
        let (w, h) = (img.size.w as usize, img.size.h as usize);
        let at = |x: usize, y: usize| img.data[y * w + x];
        let make = |f: &dyn Fn(usize, usize) -> Px| (0..w * h).map(|i| f(i % w, i / w)).collect();
        Textures {
            size: img.size,
            views: [
                img.data.clone(),
                make(&|x, y| at(w - 1 - x, y)),
                make(&|x, y| at(x, h - 1 - y)),
                make(&|x, y| at(w - 1 - x, h - 1 - y)),
            ],
        }
    }
}

#[derive(Debug)]
struct Vars {
    n: VarId,
    i: VarId,
    x: VarId,
    y: VarId,
    v: VarId,
    b: VarId,
    w: VarId,
    h: VarId,
    iw: VarId,
    ih: VarId,
    sizex: VarId,
    sizey: VarId,
    red: VarId,
    green: VarId,
    blue: VarId,
    skip: VarId,
}

#[derive(Debug)]
pub struct Texer2 {
    vm: Vm,
    vars: Vars,
    /// init, frame, beat, point.
    code: [Code; 4],
    need_init: bool,
    textures: Arc<Textures>,
}

impl Texer2 {
    fn compile(&mut self, c: &Texer2Config) {
        let src = [&c.init, &c.frame, &c.beat, &c.point];
        self.code = src.map(|s| self.vm.compile(&encode_win1252(s)));
    }
}

fn load_textures(c: &Texer2Config, cx: &SetupCx<'_>) -> Arc<Textures> {
    let name = if c.image == "(default image)" {
        ""
    } else {
        c.image.as_str()
    };
    let img = cx.resources.image(name).unwrap_or_else(|_| Image {
        size: Size { w: 1, h: 1 },
        data: vec![Px(0xff_ffff)],
    });
    Arc::new(Textures::new(&img))
}

#[derive(Debug, Clone, Copy)]
struct Particle {
    x: f64,
    y: f64,
    sx: f64,
    sy: f64,
    color: u32,
    view: usize,
}

#[derive(Debug, Clone)]
pub struct TexerFrame {
    particles: Vec<Particle>,
    textures: Arc<Textures>,
    resize: bool,
    colorize: bool,
    mode: BlendMode,
}

/// `RoundToInt`: `fistp` / `cvtsd2si`, round half to even.
fn round_int(v: f64) -> i32 {
    x86_int(v.round_ties_even())
}

/// `overlaps_edge`.
#[expect(clippy::cast_precision_loss, reason = "frame sizes")]
fn overlaps_edge(c: f64, size: f64, img_px: u32, screen_px: usize) -> bool {
    let half = size * f64::from(img_px.saturating_sub(1)) / screen_px as f64;
    c.abs() + half > 1.0 && c.abs() - half < 1.0
}

impl Effect for Texer2 {
    type Config = Texer2Config;
    type Frame = TexerFrame;

    const INFO: EffectInfo = EffectInfo {
        key: "render/texer-ii",
        group: Group::Render,
        name: "Texer II",
        help: "Draws copies of an image placed by code.",
        legacy: Some(LegacyId::Ape("Acko.net: Texer II")),
        reference: rvs_core::Reference::VisAvs("e_texer2.cpp"),
        can_have_children: false,
    };

    fn new(c: &Texer2Config, cx: &mut SetupCx<'_>) -> Self {
        let mut vm = Vm::new();
        let mut var = |name| vm.var(name);
        let vars = Vars {
            n: var("n"),
            i: var("i"),
            x: var("x"),
            y: var("y"),
            v: var("v"),
            b: var("b"),
            w: var("w"),
            h: var("h"),
            iw: var("iw"),
            ih: var("ih"),
            sizex: var("sizex"),
            sizey: var("sizey"),
            red: var("red"),
            green: var("green"),
            blue: var("blue"),
            skip: var("skip"),
        };
        let code = std::array::from_fn(|_| vm.compile(b""));
        let mut s = Texer2 {
            vm,
            vars,
            code,
            need_init: true,
            textures: load_textures(c, cx),
        };
        s.compile(c);
        s
    }

    fn reconfigure(&mut self, c: &Texer2Config, _: &ParamPath, cx: &mut SetupCx<'_>) {
        self.compile(c);
        self.textures = load_textures(c, cx);
    }

    #[expect(
        clippy::cast_precision_loss,
        clippy::too_many_lines,
        reason = "frame sizes; one loop as in the reference"
    )]
    fn prepare(&mut self, c: &Texer2Config, cx: &mut FrameCx<'_>) -> Prepared<TexerFrame> {
        let (w, h) = (cx.size.w as usize, cx.size.h as usize);
        let t = Arc::clone(&self.textures);
        let (vm, v) = (&mut self.vm, &self.vars);
        for (id, val) in [
            (v.i, 0.0),
            (v.x, 0.0),
            (v.y, 0.0),
            (v.v, 0.0),
            (v.w, w as f64),
            (v.h, h as f64),
            (v.b, if cx.beat { 1.0 } else { 0.0 }),
            (v.iw, f64::from(t.size.w)),
            (v.ih, f64::from(t.size.h)),
            (v.sizex, 1.0),
            (v.sizey, 1.0),
            (v.red, 1.0),
            (v.green, 1.0),
            (v.blue, 1.0),
            (v.skip, 0.0),
        ] {
            vm.set(id, val);
        }
        let mut host = FrameHost {
            audio: cx.audio,
            time: cx.time,
        };
        let globals = &mut *cx.globals;
        let [init, frame, beat, point] = &self.code;
        if self.need_init || cx.preinit {
            vm.set(v.n, 0.0);
            vm.run(init, globals, &mut host);
            self.need_init = false;
        }
        vm.run(frame, globals, &mut host);
        if cx.beat {
            vm.run(beat, globals, &mut host);
        }
        let n = round_int(vm.get(v.n)).clamp(0, 65536);
        let mut particles = Vec::new();
        let step = 1.0 / f64::from(n - 1);
        let mut i = 0.0;
        let wave = &cx.audio.legacy.waveform;
        for j in 0..n {
            vm.set(v.i, i);
            vm.set(v.skip, 0.0);
            let k = usize::try_from(j * 575 / n).unwrap_or(0);
            vm.set(
                v.v,
                f64::from(i32::from(wave[0][k]) + i32::from(wave[1][k])) / 256.0,
            );
            i += step;
            vm.run(point, globals, &mut host);
            if vm.get(v.skip) != 0.0 {
                continue;
            }
            let (rx, ry) = (vm.get(v.sizex), vm.get(v.sizey));
            let (sx, sy) = (rx.abs(), ry.abs());
            if sx <= 0.01 || sy <= 0.01 {
                continue;
            }
            let ch = |id| round_int(255.0 * vm.get(id)).clamp(0, 255).cast_unsigned();
            let color = if c.colorize {
                ch(v.blue) | ch(v.green) << 8 | ch(v.red) << 16
            } else {
                0xff_ffff
            };
            let view = match (rx < 0.0, ry < 0.0) {
                (true, false) => 1,
                (false, true) => 2,
                (true, true) => 3,
                _ => 0,
            };
            let (vx, vy) = (vm.get(v.x), vm.get(v.y));
            let mut push = |x, y| {
                particles.push(Particle {
                    x,
                    y,
                    sx,
                    sy,
                    color,
                    view,
                });
            };
            if c.wrap {
                let (x, y, ox, oy) = if c.version == TexerVersion::V281d {
                    let once = |a: f64| {
                        if a > 1.0 {
                            2.0
                        } else if a < -1.0 {
                            -2.0
                        } else {
                            0.0
                        }
                    };
                    (
                        vx - once(vx),
                        vy - once(vy),
                        overlaps_edge(vx, sx, t.size.w, w),
                        overlaps_edge(vy, sy, t.size.h, h),
                    )
                } else {
                    let (x, y) = (vx - (vx / 2.0).round() * 2.0, vy - (vy / 2.0).round() * 2.0);
                    (
                        x,
                        y,
                        overlaps_edge(x, sx, t.size.w, w),
                        overlaps_edge(y, sy, t.size.h, h),
                    )
                };
                let (dx, dy) = (
                    if x > 0.0 { 2.0 } else { -2.0 },
                    if y > 0.0 { 2.0 } else { -2.0 },
                );
                if ox {
                    push(x - dx, y);
                }
                if oy {
                    push(x, y - dy);
                }
                if ox && oy {
                    push(x - dx, y - dy);
                }
                push(x, y);
            } else {
                push(vx, vy);
            }
        }
        Prepared::Render(TexerFrame {
            particles,
            textures: t,
            resize: c.resize,
            colorize: c.colorize,
            mode: cx.render.line_blend,
        })
    }
}

/// Per byte over four bytes.
fn bytes4(a: u32, b: u32, f: impl Fn(u32, u32) -> u32) -> u32 {
    [0, 8, 16, 24]
        .iter()
        .map(|&s| (f((a >> s) & 0xff, (b >> s) & 0xff).min(255)) << s)
        .fold(0, |x, y| x | y)
}

/// The MMX max/min trick (`pcmpgtb` after flipping the sign bit of the
/// colour bytes): colour bytes compare unsigned, the top byte becomes
/// `d|t` where `t > d` as signed bytes, else 0.
fn max_min(d: u32, t: u32, max: bool) -> u32 {
    let mut out = 0;
    for s in [0, 8, 16] {
        let (a, b) = ((d >> s) & 0xff, (t >> s) & 0xff);
        out |= if max { a.max(b) } else { a.min(b) } << s;
    }
    let (d3, t3) = (d >> 24, t >> 24);
    if (t3 as u8).cast_signed() > (d3 as u8).cast_signed() {
        out |= (d3 | t3) << 24;
    }
    out
}

/// The blends of the scaling renderer, `t` already tinted.
fn blend_scaled(mode: BlendMode, d: u32, t: u32) -> u32 {
    match mode {
        BlendMode::Replace => t,
        BlendMode::Additive => bytes4(d, t, |a, b| a + b),
        BlendMode::Maximum => max_min(d, t, true),
        BlendMode::Minimum => max_min(d, t, false),
        BlendMode::FiftyFifty => bytes4(d, t, u32::midpoint),
        BlendMode::Subtractive1 => bytes4(d, t, u32::saturating_sub),
        BlendMode::Subtractive2 => bytes4(t, d, u32::saturating_sub),
        BlendMode::Multiply => bytes4(d, t, |a, b| (a * b) >> 8),
        BlendMode::Adjustable(a) => {
            let a = u32::from(a);
            bytes4(d, t, |x, y| ((x * (255 - a)) >> 8) + ((y * a) >> 8))
        }
        BlendMode::Xor => d ^ t,
        // List-only modes: the reference's switch has no case, nothing is drawn.
        _ => d,
    }
}

/// The blends of the non-scaling renderer. `tex` is the raw texel, `t`
/// the tinted one (or the raw one without colorize).
fn blend_unscaled(mode: BlendMode, d: u32, tex: u32, t: u32, color: Option<u32>) -> u32 {
    match mode {
        BlendMode::Multiply => match color {
            Some(c) => {
                let m = bytes4(d, tex, |a, b| (a * b) >> 8);
                bytes4(m, c, |a, b| (a * b) >> 8)
            }
            None => bytes4(d, tex, |a, b| (a * b) >> 8),
        },
        BlendMode::Adjustable(a) => {
            let a = u32::from(a);
            // paddusw: the sum saturates at 65535 before >> 8.
            bytes4(d, t, |x, y| ((x * a + y * (256 - a)).min(0xffff)) >> 8)
        }
        _ => blend_scaled(mode, d, t),
    }
}

/// `DrawParticle`.
#[expect(
    clippy::too_many_lines,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::explicit_counter_loop,
    reason = "literal port of the reference's renderer"
)]
fn draw_particle(
    fb: &mut [Px],
    fw: usize,
    fh: usize,
    tex: &Textures,
    p: &Particle,
    f: &TexerFrame,
) {
    let texture = &tex.views[p.view];
    let (w, h) = (fw as i32 - 1, fh as i32 - 1);
    let stride = tex.size.w as i32;
    let (iw, ih) = (tex.size.w as i32 - 1, tex.size.h as i32 - 1);
    let texel = |i: i32| {
        usize::try_from(i)
            .ok()
            .and_then(|i| texture.get(i))
            .map_or(0, |p| p.0)
    };
    let tint = |s: u32| bytes4(s, p.color, |a, b| (a * b) >> 8);
    let (x, y) = (p.x, p.y);
    if f.resize {
        let (fiw, fih) = (f64::from(iw), f64::from(ih));
        let rl = -fiw * 0.5 * p.sx + 0.5 + (x * 0.5 + 0.5) * f64::from(w);
        let rt = -fih * 0.5 * p.sy + 0.5 + (y * 0.5 + 0.5) * f64::from(h);
        let rr = (fiw - 1.0) * 0.5 * p.sx + 0.5 + (x * 0.5 + 0.5) * f64::from(w);
        let rb = (fih - 1.0) * 0.5 * p.sy + 0.5 + (y * 0.5 + 0.5) * f64::from(h);
        let (mut l, mut t, mut r, mut b) =
            (round_int(rl), round_int(rt), round_int(rr), round_int(rb));
        if r < 0 || l > w || b < 0 || t > h {
            return;
        }
        let frac = |v: f64| v - f64::from(v as i32);
        let mut x0 = (0.5 - frac(rl + 0.5)) / (rr - rl);
        let mut y0 = (0.5 - frac(rt + 0.5)) / (rb - rt);
        if rl < 0.0 {
            x0 = -rl / (rr - rl);
            l = 0;
        }
        if rt < 0.0 {
            y0 = -rt / (rb - rt);
            t = 0;
        }
        if rr > f64::from(w) {
            r = w;
        }
        if rb > f64::from(h) {
            b = h;
        }
        let (fx0, fy0) = (x0 * fiw, y0 * fih);
        let (cx, cy) = (round_int(fx0), round_int(fy0));
        let dx = 65535 - ((0.5 - (fx0 - f64::from(cx))) * 65536.0) as i32;
        let dy = 65535 - ((0.5 - (fy0 - f64::from(cy))) * 65536.0) as i32;
        let sdx = ((fiw - 1.0) / (rr - rl + 1.0) * 65536.0) as i32;
        let sdy = ((fih - 1.0) / (rb - rt + 1.0) * 65536.0) as i32;
        let mut cx0 = cx.wrapping_shl(16).wrapping_add(dx);
        let mut cy0 = cy.wrapping_shl(16).wrapping_add(dy);
        if cx0 < 0 {
            cx0 = cx0.wrapping_add(sdx);
            l += 1;
        }
        if cy0 < 0 {
            cy0 = cy0.wrapping_add(sdy);
            t += 1;
        }
        if r <= l || b <= t {
            return;
        }
        for yy in t..=b {
            let fy = ((cy0 & 0xffff) >> 8) as u32;
            let row = (cy0 >> 16) * stride;
            let mut cxx = cx0;
            for xx in l..=r {
                let fx = ((cxx & 0xffff) >> 8) as u32;
                let base = row + (cxx >> 16);
                let lerp = |a: u32, b: u32, f: u32| {
                    bytes4(a, b, |p, q| ((q * f) >> 8) + ((p * (255 - f)) >> 8))
                };
                let top = lerp(texel(base), texel(base + 1), fx);
                let bottom = lerp(texel(base + stride), texel(base + stride + 1), fx);
                let s = bytes4(top, bottom, |p, q| {
                    ((q * fy) >> 8) + ((p * (255 - fy)) >> 8)
                });
                let o = (yy * (w + 1) + xx) as usize;
                if let Some(px) = fb.get_mut(o) {
                    px.0 = blend_scaled(f.mode, px.0, tint(s));
                }
                cxx = cxx.wrapping_add(sdx);
            }
            cy0 = cy0.wrapping_add(sdy);
        }
    } else {
        let mut l = round_int((x * 0.5 + 0.5) * f64::from(w)) - iw / 2;
        let mut t = round_int((y * 0.5 + 0.5) * f64::from(h)) - ih / 2;
        let (rl, rt) = (l, t);
        let (rr, rb) = (l + iw - 1, t + ih - 1);
        let (mut r, mut b) = (rr, rb);
        if r < 0 || l > w || b < 0 || t > h {
            return;
        }
        let (mut x0, mut y0) = (0.0, 0.0);
        if rl < 0 {
            x0 = -f64::from(rl) / f64::from(rr - rl);
            l = 0;
        }
        if rt < 0 {
            y0 = -f64::from(rt) / f64::from(rb - rt);
            t = 0;
        }
        if rr > w {
            r = w;
        }
        if rb > h {
            b = h;
        }
        if r <= l || b <= t {
            return;
        }
        let cx0 = round_int(x0 * f64::from(iw));
        let mut ty = round_int(y0 * f64::from(ih));
        let color = f.colorize.then_some(p.color);
        for yy in t..=b {
            for (k, xx) in (l..=r).enumerate() {
                let tex = texel(ty * stride + cx0 + k as i32);
                let tinted = if f.colorize { tint(tex) } else { tex };
                let o = (yy * (w + 1) + xx) as usize;
                if let Some(px) = fb.get_mut(o) {
                    px.0 = blend_unscaled(f.mode, px.0, tex, tinted, color);
                }
            }
            ty += 1;
        }
    }
}

impl Pixels<Cpu> for Texer2 {
    type State = ();
    fn create_state(_: &Texer2Config, _: &mut rvs_core::backend::CpuDevice) {}
    fn render((): &mut (), f: &TexerFrame, target: &mut CpuTarget<'_>) {
        let (w, h) = (target.size.w as usize, target.size.h as usize);
        if w < 2 || h < 2 {
            return;
        }
        let fb = target.front_mut();
        for p in &f.particles {
            draw_particle(fb, w, h, &f.textures, p, f);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(resize: bool) -> TexerFrame {
        let img = Image {
            size: Size { w: 3, h: 3 },
            data: vec![Px(0x00ff_ffff); 9],
        };
        TexerFrame {
            particles: Vec::new(),
            textures: Arc::new(Textures::new(&img)),
            resize,
            colorize: true,
            mode: BlendMode::Replace,
        }
    }

    #[test]
    fn unscaled_particle_draws_w_minus_one_texels() {
        let f = frame(false);
        let mut fb = vec![Px(0); 9 * 9];
        let p = Particle {
            x: 0.0,
            y: 0.0,
            sx: 1.0,
            sy: 1.0,
            color: 0x00ff_ffff,
            view: 0,
        };
        draw_particle(&mut fb, 9, 9, &f.textures, &p, &f);
        // A 3×3 image covers 2×2 pixels; white · white >> 8 = 254.
        let lit: Vec<usize> = (0..81).filter(|&i| fb[i].0 != 0).collect();
        assert_eq!(lit, [3 * 9 + 3, 3 * 9 + 4, 4 * 9 + 3, 4 * 9 + 4]);
        assert_eq!(fb[3 * 9 + 3].0, 0x00fe_fefe);
    }

    #[test]
    fn mirrored_views() {
        let img = Image {
            size: Size { w: 2, h: 1 },
            data: vec![Px(1), Px(2)],
        };
        let t = Textures::new(&img);
        assert_eq!(
            (t.views[1][0].0, t.views[2][0].0, t.views[3][0].0),
            (2, 1, 2)
        );
    }
}
