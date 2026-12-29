//! Movement (original `r_trans.cpp`): a per-pixel lookup table ("read pixel
//! from here") built from one of 24 presets or user EEL code, rebuilt only
//! when the size or the settings change; applied every frame.
//!
//! ```text
//! preset / code ─(on change)─► table: source offset per pixel [+ 5-bit x/y fraction]
//! frame: out[i] = in[table[i]]           (or bilinear, 50/50 with the frame)
//!        source-mapped: out[table[i]] = max(out[table[i]], in[i])   (pushes pixels)
//! ```
//!
//! The code sees `d`, `r` (polar, `d` 0..1 to the corner) or `x`, `y`
//! (−1..1) and `sw`, `sh`; it runs in a fresh EEL instance per rebuild.

#![expect(clippy::many_single_char_names, reason = "names as in the original")]

use std::f64::consts::PI;
use std::sync::Arc;

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{CodeLang, ParamKind, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px, Size};
use rvs_eel::Vm;
use rvs_preset::text::{decode_win1252, encode_win1252};
use serde::{Deserialize, Serialize};

use crate::blend::{avg, blend4_mmx, max};
use crate::codec::Payload;
use crate::eel::{FrameHost, x86_int};

/// The original's preset list: name, EEL code (empty: built in), uses EEL,
/// rectangular.
const PRESETS: [(&str, &str, bool, bool); 24] = [
    ("none", "", false, false),
    ("slight fuzzify", "", false, false),
    (
        "shift rotate left",
        "x=x+1/32; // use wrap for this one",
        false,
        true,
    ),
    (
        "big swirl out",
        "r = r + (0.1 - (0.2 * d));\r\nd = d * 0.96;",
        false,
        false,
    ),
    (
        "medium swirl",
        "d = d * (0.99 * (1.0 - sin(r-$PI*0.5) / 32.0));\r\nr = r + (0.03 * sin(d * $PI * 4));",
        false,
        false,
    ),
    (
        "sunburster",
        "d = d * (0.94 + (cos((r-$PI*0.5) * 32.0) * 0.06));",
        false,
        false,
    ),
    (
        "swirl to center",
        "d = d * (1.01 + (cos((r-$PI*0.5) * 4) * 0.04));\r\nr = r + (0.03 * sin(d * $PI * 4));",
        false,
        false,
    ),
    ("blocky partial out", "", false, false),
    (
        "swirling around both ways at once",
        "r = r + (0.1 * sin(d * $PI * 5));",
        false,
        false,
    ),
    (
        "bubbling outward",
        "t = sin(d * $PI);\r\nd = d - (8*t*t*t*t*t)/sqrt((sw*sw+sh*sh)/4);",
        false,
        false,
    ),
    (
        "bubbling outward with swirl",
        "t = sin(d * $PI);\r\nd = d - (8*t*t*t*t*t)/sqrt((sw*sw+sh*sh)/4);\r\nt=cos(d*$PI/2.0);\r\nr= r + 0.1*t*t*t;",
        false,
        false,
    ),
    (
        "5 pointed distro",
        "d = d * (0.95 + (cos(((r-$PI*0.5) * 5.0) - ($PI / 2.50)) * 0.03));",
        false,
        false,
    ),
    (
        "tunneling",
        "r = r + 0.04;\r\nd = d * (0.96 + cos(d * $PI) * 0.05);",
        false,
        false,
    ),
    (
        "bleedin'",
        "t = cos(d * $PI);\r\nr = r + (0.07 * t);\r\nd = d * (0.98 + t * 0.10);",
        false,
        false,
    ),
    (
        "shifted big swirl out",
        "// this is a very bad approximation in script. fixme.\r\nd=sqrt(x*x+y*y); r=atan2(y,x);\r\nr=r+0.1-0.2*d; d=d*0.96;\r\nx=cos(r)*d + 8/128; y=sin(r)*d;",
        false,
        true,
    ),
    ("psychotic beaming outward", "d = 0.15", false, false),
    ("cosine radial 3-way", "r = cos(r * 3)", false, false),
    (
        "spinny tube",
        "d = d * (1 - ((d - .35) * .5));\r\nr = r + .1;",
        false,
        false,
    ),
    (
        "radial swirlies",
        "d = d * (1 - (sin((r-$PI*0.5) * 7) * .03));\r\nr = r + (cos(d * 12) * .03);",
        true,
        false,
    ),
    (
        "swill",
        "d = d * (1 - (sin((r - $PI*0.5) * 12) * .05));\r\nr = r + (cos(d * 18) * .05);\r\nd = d * (1-((d - .4) * .03));\r\nr = r + ((d - .4) * .13)",
        true,
        false,
    ),
    (
        "gridley",
        "x = x + (cos(y * 18) * .02);\r\ny = y + (sin(x * 14) * .03);",
        true,
        true,
    ),
    (
        "grapevine",
        "x = x + (cos(abs(y-.5) * 8) * .02);\r\ny = y + (sin(abs(x-.5) * 8) * .05);\r\nx = x * .95;\r\ny = y * .95;",
        true,
        true,
    ),
    (
        "quadrant",
        "y = y * ( 1 + (sin(r + $PI/2) * .3) );\r\nx = x * ( 1 + (cos(r + $PI/2) * .3) );\r\nx = x * .995;\r\ny = y * .995;",
        true,
        true,
    ),
    (
        "6-way kaleida (use wrap!)",
        "y = (r*6)/($PI); x = d;",
        true,
        true,
    ),
];
const USER_DEFINED: i32 = 32767;

/// Built-in radial presets 3..=17 (C code, not EEL; `MAKE_REFFECT`).
fn radial(n: i32, r: &mut f64, d: &mut f64, max_d: f64, xo: &mut i32) -> bool {
    match n {
        3 => {
            *r += 0.1 - 0.2 * (*d / max_d);
            *d *= 0.96;
        }
        4 => {
            *d *= 0.99 * (1.0 - r.sin() / 32.0);
            *r += 0.03 * (*d / max_d * PI * 4.0).sin();
        }
        5 => *d *= 0.94 + (*r * 32.0).cos() * 0.06,
        6 => {
            *d *= 1.01 + (*r * 4.0).cos() * 0.04;
            *r += 0.03 * (*d / max_d * PI * 4.0).sin();
        }
        8 => *r += 0.1 * (*d / max_d * PI * 5.0).sin(),
        9 | 10 => {
            let t = (*d / max_d * PI).sin();
            *d -= 8.0 * t * t * t * t * t;
            if n == 10 {
                let t = (*d / max_d * PI / 2.0).cos();
                *r += 0.1 * t * t * t;
            }
        }
        11 => *d *= 0.95 + (*r * 5.0 - PI / 2.50).cos() * 0.03,
        12 => {
            *r += 0.04;
            *d *= 0.96 + (*d / max_d * PI).cos() * 0.05;
        }
        13 => {
            let t = (*d / max_d * PI).cos();
            *r += 0.07 * t;
            *d *= 0.98 + t * 0.10;
        }
        14 => {
            *r += 0.1 - 0.2 * (*d / max_d);
            *d *= 0.96;
            *xo = 8;
        }
        15 => *d = max_d * 0.15,
        16 => *r = (*r * 3.0).cos(),
        17 => {
            *d *= 1.0 - ((*d / max_d) - 0.35) * 0.5;
            *r += 0.1;
        }
        _ => return false,
    }
    true
}

/// Preset index 0..=23 or 32767 (user defined), saved by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preset(pub i32);

impl Serialize for Preset {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let name = usize::try_from(self.0)
            .ok()
            .and_then(|i| PRESETS.get(i))
            .map_or("(user defined)", |p| p.0);
        s.serialize_str(name)
    }
}

impl<'de> Deserialize<'de> for Preset {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let name = String::deserialize(d)?;
        if name == "(user defined)" {
            return Ok(Preset(USER_DEFINED));
        }
        PRESETS
            .iter()
            .position(|p| p.0 == name)
            .and_then(|i| i32::try_from(i).ok())
            .map(Preset)
            .ok_or_else(|| serde::de::Error::custom(format!("unknown movement preset `{name}`")))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[expect(clippy::struct_excessive_bools, reason = "the original's flags")]
pub struct MovementConfig {
    pub preset: Preset,
    /// Code for "(user defined)".
    pub code: String,
    /// User code uses `x`, `y` instead of `d`, `r`.
    pub rectangular: bool,
    /// 50/50 with the unmoved frame.
    pub blend: bool,
    /// Push pixels to the table position instead of pulling from it.
    pub source_mapped: bool,
    /// Toggle source mapping on every beat.
    pub source_mapped_on_beat: bool,
    pub subpixel: bool,
    pub wrap: bool,
}

impl Default for MovementConfig {
    fn default() -> Self {
        MovementConfig {
            preset: Preset(1),
            code: String::new(),
            rectangular: false,
            blend: false,
            source_mapped: false,
            source_mapped_on_beat: false,
            subpixel: true,
            wrap: false,
        }
    }
}

const fn flag(key: &'static str, label: &'static str) -> ParamSpec {
    ParamSpec {
        key,
        label,
        help: None,
        kind: ParamKind::Bool,
        group: None,
    }
}

const PRESET_NAMES: &[&str] = &[
    "none",
    "slight fuzzify",
    "shift rotate left",
    "big swirl out",
    "medium swirl",
    "sunburster",
    "swirl to center",
    "blocky partial out",
    "swirling around both ways at once",
    "bubbling outward",
    "bubbling outward with swirl",
    "5 pointed distro",
    "tunneling",
    "bleedin'",
    "shifted big swirl out",
    "psychotic beaming outward",
    "cosine radial 3-way",
    "spinny tube",
    "radial swirlies",
    "swill",
    "gridley",
    "grapevine",
    "quadrant",
    "6-way kaleida (use wrap!)",
    "(user defined)",
];

const SCHEMA: &[ParamSpec] = &[
    ParamSpec {
        key: "preset",
        label: "Preset",
        help: None,
        kind: ParamKind::Select {
            options: PRESET_NAMES,
        },
        group: None,
    },
    ParamSpec {
        key: "code",
        label: "Code",
        help: None,
        kind: ParamKind::Text {
            code: Some(CodeLang::Eel2),
        },
        group: None,
    },
    flag("rectangular", "Rectangular Coordinates"),
    flag("blend", "Blend"),
    flag("source_mapped", "Source Mapped"),
    flag("source_mapped_on_beat", "Toggle Source Mapping on Beat"),
    flag("subpixel", "Bilinear Filtering"),
    flag("wrap", "Wrap"),
];
rvs_core::impl_params_via_serde!(MovementConfig, SCHEMA);

impl MovementConfig {
    /// `load_config` (`r_trans.cpp`): effect, user code (optionally after
    /// `!rect `), blend, sourcemapped, rectangular, subpixel (missing → off),
    /// wrap (missing → off), the real effect for > 15 (saved as 0 first).
    pub fn from_legacy(data: &[u8]) -> Self {
        let mut c = Self::default();
        let mut p = Payload::new(data);
        let mut effect = p.i32().unwrap_or(1);
        if effect == USER_DEFINED {
            let rest = data.get(4..).unwrap_or_default();
            let mut rect_prefix = false;
            if rest.starts_with(b"!rect ") {
                p.bytes(6);
                rect_prefix = true;
                c.rectangular = true;
            }
            let at = 4 + if rect_prefix { 6 } else { 0 };
            if data.get(at) == Some(&1) {
                p.bytes(1);
                let n = p.i32().unwrap_or(0);
                let left = data.len().saturating_sub(at + 5);
                c.code = match usize::try_from(n) {
                    Ok(n) if n > 0 && left >= n => {
                        let s = p.bytes(n).unwrap_or_default();
                        decode_win1252(s.iter().position(|&b| b == 0).map_or(s, |k| &s[..k]))
                    }
                    _ => String::new(),
                };
            } else if data.len().saturating_sub(at) >= 256 {
                let s = p
                    .bytes(256 - if rect_prefix { 6 } else { 0 })
                    .unwrap_or_default();
                c.code = decode_win1252(s.iter().position(|&b| b == 0).map_or(s, |k| &s[..k]));
            }
        }
        if let Some(v) = p.i32() {
            c.blend = v != 0;
        }
        if let Some(v) = p.i32() {
            c.source_mapped = v & 1 != 0;
            c.source_mapped_on_beat = v & 2 != 0;
        }
        if let Some(v) = p.i32() {
            c.rectangular = v != 0;
        }
        c.subpixel = p.i32().is_some_and(|v| v != 0);
        c.wrap = p.i32().is_some_and(|v| v != 0);
        if effect == 0
            && let Some(v) = p.i32()
        {
            effect = v;
        }
        if (effect != USER_DEFINED && effect > 23) || effect < 0 {
            effect = 0;
        }
        c.preset = Preset(effect);
        c
    }
}

/// The lookup table: per pixel the source offset; with `subpixel`, bits
/// 22–26 hold the y fraction and 27–31 the x fraction (of 32).
#[derive(Debug)]
pub struct Table {
    data: Vec<u32>,
    subpixel: bool,
}

const OFFSET_MASK: u32 = (1 << 22) - 1;

/// Pack like the original: `ow + oh·w | ypartial << 22 | xpartial << 27`
/// in int arithmetic (negative fractions spill into the upper bits, too).
fn pack(ow: i32, oh: i32, w: i32, xpartial: i32, ypartial: i32) -> u32 {
    (ow.wrapping_add(oh.wrapping_mul(w)) | (ypartial << 22) | (xpartial << 27)).cast_unsigned()
}

/// Turn a source position into a table entry (`smp_begin`'s two branches).
fn entry(tmp1: f64, tmp2: f64, subpixel: bool, wrap: bool, w: i32, h: i32) -> u32 {
    let (mut oh, mut ow) = (x86_int(tmp1), x86_int(tmp2));
    if subpixel {
        let mut xpartial = x86_int(32.0 * (tmp2 - f64::from(ow)));
        let mut ypartial = x86_int(32.0 * (tmp1 - f64::from(oh)));
        if wrap {
            ow %= w - 1;
            oh %= h - 1;
            if ow < 0 {
                ow += w - 1;
            }
            if oh < 0 {
                oh += h - 1;
            }
        } else {
            if ow < 0 {
                xpartial = 0;
                ow = 0;
            }
            if ow >= w - 1 {
                xpartial = 31;
                ow = w - 2;
            }
            if oh < 0 {
                ypartial = 0;
                oh = 0;
            }
            if oh >= h - 1 {
                ypartial = 31;
                oh = h - 2;
            }
        }
        pack(ow, oh, w, xpartial, ypartial)
    } else {
        if wrap {
            ow %= w;
            oh %= h;
            if ow < 0 {
                ow += w;
            }
            if oh < 0 {
                oh += h;
            }
        } else {
            ow = ow.clamp(0, w - 1);
            oh = oh.clamp(0, h - 1);
        }
        pack(ow, oh, w, 0, 0)
    }
}

impl Table {
    #[expect(
        clippy::too_many_lines,
        reason = "one branch per kind of preset, as in the original"
    )]
    #[expect(clippy::cast_sign_loss, reason = "pixel offsets as in the original")]
    fn build(c: &MovementConfig, w: i32, h: i32, cx: &mut FrameCx<'_>) -> Self {
        let effect = c.preset.0;
        let n = (w * h) as usize;
        let mut subpixel = c.subpixel
            && w * h < (1 << 22)
            && (((3..=23).contains(&effect) && effect != 7) || effect == USER_DEFINED);
        let mut data = Vec::with_capacity(n);
        let preset = usize::try_from(effect).ok().and_then(|i| PRESETS.get(i));
        let uses_eval = effect == USER_DEFINED || preset.is_some_and(|p| p.2);
        if effect == 1 {
            // C evaluates the two rand() calls left to right (MSVC).
            for p in 0..w * h {
                let dx = cx.rng.next_u15().cast_signed() % 3 - 1;
                let dy = cx.rng.next_u15().cast_signed() % 3 - 1;
                data.push((p + dx + dy * w).clamp(0, w * h - 1) as u32);
            }
        } else if effect == 2 {
            for y in 0..h {
                let mut lp = w / 64;
                for _ in 0..w {
                    data.push((y * w + lp) as u32);
                    lp += 1;
                    if lp >= w {
                        lp -= w;
                    }
                }
            }
        } else if effect == 7 {
            for y in 0..h {
                for x in 0..w {
                    if x & 2 != 0 || y & 2 != 0 {
                        data.push((x + y * w) as u32);
                    } else {
                        let xp = w / 2 + (((x & !1) - w / 2) * 7) / 8;
                        let yp = h / 2 + (((y & !1) - h / 2) * 7) / 8;
                        data.push((xp + yp * w) as u32);
                    }
                }
            }
        } else if (3..=23).contains(&effect) && !uses_eval {
            let max_d = (f64::from(w * w + h * h) / 4.0).sqrt();
            for y in 0..h {
                for x in 0..w {
                    let (xd, yd) = (f64::from(x - w / 2), f64::from(y - h / 2));
                    let mut d = (xd * xd + yd * yd).sqrt();
                    let mut r = yd.atan2(xd);
                    let (mut xo, yo) = (0, 0);
                    if !radial(effect, &mut r, &mut d, max_d, &mut xo) {
                        break;
                    }
                    let tmp1 =
                        (f64::from(h / 2) + r.sin() * d + 0.5) + f64::from(yo * h) * (1.0 / 256.0);
                    let tmp2 =
                        (f64::from(w / 2) + r.cos() * d + 0.5) + f64::from(xo * w) * (1.0 / 256.0);
                    data.push(entry(tmp1, tmp2, subpixel, c.wrap, w, h));
                }
            }
        } else if uses_eval {
            let (src, is_rect) = match preset {
                Some(p) => (p.1, p.3),
                None => (c.code.as_str(), c.rectangular),
            };
            let mut vm = Vm::new();
            let (vd, vr, vx, vy, vw, vh) = (
                vm.var("d"),
                vm.var("r"),
                vm.var("x"),
                vm.var("y"),
                vm.var("sw"),
                vm.var("sh"),
            );
            vm.set(vw, f64::from(w));
            vm.set(vh, f64::from(h));
            let code = vm.compile(&encode_win1252(src));
            if code.is_empty() {
                subpixel = false;
                data.extend(0..n as u32);
            } else {
                let mut host = FrameHost {
                    audio: cx.audio,
                    time: cx.time,
                };
                let max_d = f64::from(w * w + h * h).sqrt() / 2.0;
                let divmax_d = 1.0 / max_d;
                let (w2, h2) = (f64::from(w / 2), f64::from(h / 2));
                let (xsc, ysc) = (1.0 / w2, 1.0 / h2);
                for y in 0..h {
                    for x in 0..w {
                        let (xd, yd) = (f64::from(x) - w2, f64::from(y) - h2);
                        vm.set(vx, xd * xsc);
                        vm.set(vy, yd * ysc);
                        vm.set(vd, (xd * xd + yd * yd).sqrt() * divmax_d);
                        vm.set(vr, yd.atan2(xd) + PI * 0.5);
                        vm.run(&code, cx.globals, &mut host);
                        let (mut tmp1, mut tmp2) = if is_rect {
                            ((vm.get(vy) + 1.0) * h2, (vm.get(vx) + 1.0) * w2)
                        } else {
                            vm.set(vd, vm.get(vd) * max_d);
                            vm.set(vr, vm.get(vr) - PI / 2.0);
                            let (d, r) = (vm.get(vd), vm.get(vr));
                            (
                                f64::from(h / 2) + r.sin() * d,
                                f64::from(w / 2) + r.cos() * d,
                            )
                        };
                        if !subpixel {
                            tmp1 += 0.5;
                            tmp2 += 0.5;
                        }
                        data.push(entry(tmp1, tmp2, subpixel, c.wrap, w, h));
                    }
                }
            }
        }
        // A preset without a radial function leaves the table unwritten in
        // the original (uninitialised memory); identity here.
        if data.len() != n {
            data = (0..n as u32).collect();
        }
        Table { data, subpixel }
    }
}

#[derive(Debug, Default)]
pub struct Movement {
    table: Option<(Size, MovementConfig, Arc<Table>)>,
    /// `sourcemapped ^= 1` on beats (the original flips its own setting).
    flipped: bool,
}

#[derive(Debug, Clone)]
pub struct MovementFrame {
    table: Arc<Table>,
    blend: bool,
    source_mapped: bool,
}

impl Effect for Movement {
    type Config = MovementConfig;
    type Frame = MovementFrame;

    const INFO: EffectInfo = EffectInfo {
        key: "trans/movement",
        group: Group::Trans,
        name: "Movement",
        help: "Moves pixels by a fixed map: presets or code.",
        legacy: Some(LegacyId::Builtin(15)),
        reference: rvs_core::Reference::Original("r_trans.cpp"),
        can_have_children: false,
    };

    fn new(_: &MovementConfig, _: &mut SetupCx<'_>) -> Self {
        Movement::default()
    }

    fn prepare(&mut self, c: &MovementConfig, cx: &mut FrameCx<'_>) -> Prepared<MovementFrame> {
        let (w, h) = (
            i32::try_from(cx.size.w).unwrap_or(0),
            i32::try_from(cx.size.h).unwrap_or(0),
        );
        // Below 2×2 the original divides by zero (wrap) or reads outside.
        if c.preset.0 == 0 || w < 2 || h < 2 {
            return Prepared::Passthrough;
        }
        let stale = !matches!(&self.table, Some((size, conf, _)) if *size == cx.size && conf == c);
        if stale {
            let t = Arc::new(Table::build(c, w, h, cx));
            self.table = Some((cx.size, c.clone(), t));
        }
        if cx.preinit {
            return Prepared::Passthrough;
        }
        if c.source_mapped_on_beat && cx.beat {
            self.flipped = !self.flipped;
        }
        let Some((_, _, table)) = &self.table else {
            return Prepared::Passthrough;
        };
        Prepared::Render(MovementFrame {
            table: Arc::clone(table),
            blend: c.blend,
            source_mapped: c.source_mapped != self.flipped,
        })
    }
}

impl Pixels<Cpu> for Movement {
    type State = ();
    fn create_state(_: &MovementConfig, _: &mut rvs_core::backend::CpuDevice) {}

    fn render((): &mut (), f: &MovementFrame, target: &mut CpuTarget<'_>) {
        let w = target.size.w as usize;
        let t = &f.table;
        let (src, dst) = target.src_dst();
        if t.data.len() != src.len() {
            return;
        }
        let mask = if t.subpixel { OFFSET_MASK } else { u32::MAX };
        if f.source_mapped {
            if f.blend {
                dst.copy_from_slice(src);
            } else {
                dst.fill(Px(0));
            }
            for (&e, &p) in t.data.iter().zip(src.iter()) {
                let o = (e & mask) as usize;
                dst[o] = max(p, dst[o]);
            }
            if f.blend {
                for (d, &s) in dst.iter_mut().zip(src.iter()) {
                    *d = avg(*d, s);
                }
            }
        } else {
            for (i, (d, &e)) in dst.iter_mut().zip(&t.data).enumerate() {
                let moved = if t.subpixel {
                    blend4_mmx(
                        src,
                        (e & OFFSET_MASK) as usize,
                        w,
                        (e >> 24) & (31 << 3),
                        (e >> 19) & (31 << 3),
                    )
                } else {
                    src[e as usize]
                };
                *d = if f.blend { avg(src[i], moved) } else { moved };
            }
        }
        target.swap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_names_match_the_table() {
        for (i, p) in PRESETS.iter().enumerate() {
            assert_eq!(PRESET_NAMES[i], p.0);
        }
        let json = serde_json::to_string(&Preset(USER_DEFINED)).unwrap();
        assert_eq!(
            serde_json::from_str::<Preset>(&json).unwrap(),
            Preset(USER_DEFINED)
        );
    }

    #[test]
    fn legacy_user_code_with_rect_prefix() {
        let mut d = 32767i32.to_le_bytes().to_vec();
        d.extend(b"!rect ");
        d.push(1);
        d.extend(4i32.to_le_bytes());
        d.extend(b"x=y\0");
        for v in [1, 0, 0, 1, 1] {
            d.extend(i32::to_le_bytes(v)); // blend, sourcemapped, rect, subpixel, wrap
        }
        let c = MovementConfig::from_legacy(&d);
        assert_eq!(
            (
                c.preset,
                c.code.as_str(),
                c.blend,
                c.rectangular,
                c.subpixel,
                c.wrap
            ),
            (Preset(USER_DEFINED), "x=y", true, false, true, true)
        );
    }

    #[test]
    fn negative_fraction_spills_like_the_original() {
        // tmp2 = −0.5: ow = 0 (truncation), xpartial = −16, not clamped
        // (ow isn't < 0): bits 27..31 = 0b10000.
        let e = entry(1.0, -0.5, true, false, 4, 4);
        assert_eq!((e & OFFSET_MASK, (e >> 24) & 0xf8), (4, 0x80));
    }
}
