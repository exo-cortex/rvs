//! Text (original `r_text.cpp`): shows the words of a `;`-separated list
//! one at a time (in order or random, optionally with blanks between),
//! switching every n frames or on beats; alignment, shift, random
//! position, outline or shadow.
//!
//! The original draws with Windows GDI (`DrawText` into a bitmap filled
//! with a key colour, then copies every non-key pixel). rvs rasterises the
//! built-in font with `ab_glyph`, antialiased against the key colour like
//! GDI font smoothing (`wiki/legacy/deviations.md`). The font's size comes
//! from the saved `LOGFONT`; face, weight and italic map to the one font.
//! Placeholders: `$(regNN[:w.p])` shows a global register, `$(title)` an
//! empty title, `$(playpos)` / `$(playlen)` `0:00` (no Winamp).

#![expect(clippy::many_single_char_names, reason = "names as in the original")]

use std::fmt::Write as _;
use std::sync::Arc;

use ab_glyph::{Font, FontArc, PxScale, ScaleFont, point};
use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamPath, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px, Rgb};
use rvs_preset::text::decode_win1252;
use serde::{Deserialize, Serialize};

use crate::codec::Payload;
use crate::render::clear_screen::rgb_from_legacy;
use crate::render::common::{SIMPLE_BLEND, SimpleBlend};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum HAlign {
    Left,
    #[default]
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum VAlign {
    Top,
    #[default]
    Center,
    Bottom,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outline {
    #[default]
    None,
    Outline,
    Shadow,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FontSpec {
    pub face: String,
    /// `LOGFONT.lfHeight`: negative = character height, positive = cell
    /// height, in pixels; 0 = default.
    pub height: i64,
    pub weight: i64,
    pub italic: bool,
}

impl Default for FontSpec {
    fn default() -> Self {
        FontSpec {
            face: "Arial".into(),
            height: -24,
            weight: 400,
            italic: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[expect(clippy::struct_excessive_bools, reason = "the original's flags")]
pub struct TextConfig {
    /// Words separated by `;`.
    pub text: String,
    pub font: FontSpec,
    pub color: Rgb,
    pub blend_mode: SimpleBlend,
    /// Switch words on beats (else every `speed` frames).
    pub on_beat: bool,
    /// Frames a word stays when switched on beats.
    pub on_beat_speed: i64,
    pub speed: i64,
    pub insert_blank: bool,
    pub random_word: bool,
    pub random_position: bool,
    pub halign: HAlign,
    pub valign: VAlign,
    /// Percent of the frame.
    pub x_shift: i64,
    pub y_shift: i64,
    pub outline: Outline,
    pub outline_color: Rgb,
    pub outline_size: i64,
}

impl Default for TextConfig {
    fn default() -> Self {
        TextConfig {
            text: String::new(),
            font: FontSpec::default(),
            color: Rgb {
                r: 255,
                g: 255,
                b: 255,
            },
            blend_mode: SimpleBlend::Replace,
            on_beat: false,
            on_beat_speed: 15,
            speed: 15,
            insert_blank: false,
            random_word: false,
            random_position: false,
            halign: HAlign::Center,
            valign: VAlign::Center,
            x_shift: 0,
            y_shift: 0,
            outline: Outline::None,
            outline_color: Rgb { r: 0, g: 0, b: 0 },
            outline_size: 1,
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
const fn int(key: &'static str, label: &'static str, min: i64, max: i64) -> ParamSpec {
    ParamSpec {
        key,
        label,
        help: None,
        kind: ParamKind::Int { min, max },
        group: None,
    }
}
const SCHEMA: &[ParamSpec] = &[
    ParamSpec {
        key: "text",
        label: "Text",
        help: None,
        kind: ParamKind::Text { code: None },
        group: None,
    },
    ParamSpec {
        key: "font",
        label: "Font",
        help: None,
        kind: ParamKind::Resource {
            kind: rvs_core::params::ResourceKind::Other,
        },
        group: None,
    },
    ParamSpec {
        key: "color",
        label: "Color",
        help: None,
        kind: ParamKind::Color,
        group: None,
    },
    SIMPLE_BLEND,
    flag("on_beat", "On Beat"),
    int("on_beat_speed", "On Beat Speed", 1, 400),
    int("speed", "Speed", 1, 400),
    flag("insert_blank", "Insert Blanks"),
    flag("random_word", "Random Word"),
    flag("random_position", "Random Position"),
    ParamSpec {
        key: "halign",
        label: "Horizontal",
        help: None,
        kind: ParamKind::Select {
            options: &["Left", "Center", "Right"],
        },
        group: None,
    },
    ParamSpec {
        key: "valign",
        label: "Vertical",
        help: None,
        kind: ParamKind::Select {
            options: &["Top", "Center", "Bottom"],
        },
        group: None,
    },
    int("x_shift", "X Shift", -100, 100),
    int("y_shift", "Y Shift", -100, 100),
    ParamSpec {
        key: "outline",
        label: "Outline",
        help: None,
        kind: ParamKind::Select {
            options: &["None", "Outline", "Shadow"],
        },
        group: None,
    },
    ParamSpec {
        key: "outline_color",
        label: "Outline Color",
        help: None,
        kind: ParamKind::Color,
        group: None,
    },
    int("outline_size", "Outline Size", 1, 16),
];
rvs_core::impl_params_via_serde!(TextConfig, SCHEMA);

impl TextConfig {
    /// `load_config`: enabled, color, blend, blendavg, onbeat, insertBlank,
    /// randomPos, valign, halign, onbeatSpeed, normSpeed, `CHOOSEFONT` (60
    /// bytes, 32-bit), `LOGFONT` (60), text (size, bytes), outline,
    /// outline colour, x/y shift, outline size, random word, shadow.
    pub fn from_legacy(data: &[u8]) -> (Self, bool) {
        let mut p = Payload::new(data);
        let mut c = Self::default();
        let enabled = p.i32().is_none_or(|v| v != 0);
        let int = |p: &mut Payload<'_>, d: i64| p.i32().map_or(d, i64::from);
        c.color = p.i32().map_or(c.color, rgb_from_legacy);
        let (additive, average) = (int(&mut p, 0) != 0, int(&mut p, 0) != 0);
        c.blend_mode = SimpleBlend::from_flags(additive, average);
        c.on_beat = int(&mut p, 0) != 0;
        c.insert_blank = int(&mut p, 0) != 0;
        c.random_position = int(&mut p, 0) != 0;
        c.valign = match int(&mut p, 4) {
            0 => VAlign::Top,
            8 => VAlign::Bottom,
            _ => VAlign::Center,
        };
        c.halign = match int(&mut p, 1) {
            0 => HAlign::Left,
            2 => HAlign::Right,
            _ => HAlign::Center,
        };
        c.on_beat_speed = int(&mut p, 15);
        c.speed = int(&mut p, 15);
        if p.bytes(60).is_some()
            && let Some(lf) = p.bytes(60)
        {
            let i =
                |o: usize| i64::from(i32::from_le_bytes([lf[o], lf[o + 1], lf[o + 2], lf[o + 3]]));
            let face = &lf[28..60];
            c.font = FontSpec {
                face: decode_win1252(
                    face.iter()
                        .position(|&b| b == 0)
                        .map_or(face, |k| &face[..k]),
                ),
                height: i(0),
                weight: i(16),
                italic: lf[20] != 0,
            };
        }
        if let Some(size) = p.i32()
            && let Ok(n) = usize::try_from(size)
            && n > 0
            && let Some(t) = p.bytes(n)
        {
            c.text = decode_win1252(t.iter().position(|&b| b == 0).map_or(t, |k| &t[..k]));
        }
        let outline = int(&mut p, 0) != 0;
        c.outline_color = p.i32().map_or(c.outline_color, rgb_from_legacy);
        c.x_shift = int(&mut p, 0);
        c.y_shift = int(&mut p, 0);
        c.outline_size = int(&mut p, 1);
        c.random_word = int(&mut p, 0) != 0;
        let shadow = int(&mut p, 0) != 0;
        c.outline = if outline {
            Outline::Outline
        } else if shadow {
            Outline::Shadow
        } else {
            Outline::None
        };
        (c, enabled)
    }
}

/// The words (`getNWords` + 1 of them: one more than there are `;`).
fn word(text: &str, n: usize, regs: &[f64]) -> String {
    let raw = text.split(';').nth(n).unwrap_or("");
    let mut out = String::new();
    let mut rest = raw;
    while !rest.is_empty() {
        let lower = rest.to_ascii_lowercase();
        // `strstr(p + n, ")")`: the closing parenthesis from offset n on.
        let close = |n: usize| rest.get(n..).and_then(|r| r.find(')')).map(|k| k + n);
        let bytes = rest.as_bytes();
        if let Some(end) =
            close(9).filter(|_| lower.starts_with("$(playpos") || lower.starts_with("$(playlen"))
        {
            out.push_str("0:00");
            rest = &rest[end + 1..];
        } else if let Some(end) = close(7).filter(|_| lower.starts_with("$(title")) {
            rest = &rest[end + 1..];
        } else if let Some(end) = close(7).filter(|_| {
            lower.starts_with("$(reg") && bytes[5].is_ascii_digit() && bytes[6].is_ascii_digit()
        }) {
            let r = usize::from(bytes[5] - b'0') * 10 + usize::from(bytes[6] - b'0');
            let v = regs.get(r).copied().unwrap_or(0.0);
            // `%[w][.p]f`, default precision 6.
            let spec: String = rest[7..]
                .strip_prefix(':')
                .unwrap_or("")
                .chars()
                .take_while(|ch| ch.is_ascii_digit() || *ch == '.')
                .take(15)
                .collect();
            let (wd, pr) = spec.split_once('.').map_or((spec.as_str(), "6"), |(a, b)| {
                (a, if b.is_empty() { "0" } else { b })
            });
            let (wd, pr) = (
                wd.parse::<usize>().unwrap_or(0),
                pr.parse::<usize>().unwrap_or(6),
            );
            let _ = write!(out, "{v:wd$.pr$}");
            rest = &rest[end + 1..];
        } else {
            let ch = rest.chars().next().unwrap_or(' ');
            out.push(ch);
            rest = &rest[ch.len_utf8()..];
        }
    }
    out.chars().take(255).collect()
}

/// The font at the saved size.
#[derive(Debug, Clone)]
pub struct SizedFont {
    font: FontArc,
    scale: PxScale,
}

impl SizedFont {
    fn new(bytes: &[u8], spec: &FontSpec) -> Option<Self> {
        let font = FontArc::try_from_vec(bytes.to_vec()).ok()?;
        let h = spec.height;
        #[expect(clippy::cast_precision_loss, reason = "font sizes")]
        let px = match h.cmp(&0) {
            // Character (em) height → ab_glyph's ascent−descent height.
            std::cmp::Ordering::Less => {
                (-h) as f32 * font.height_unscaled() / font.units_per_em().unwrap_or(2048.0)
            }
            std::cmp::Ordering::Greater => h as f32,
            std::cmp::Ordering::Equal => 16.0,
        };
        Some(SizedFont {
            font,
            scale: PxScale::from(px),
        })
    }

    /// `GetTextExtentPoint32`: width and height in pixels.
    #[expect(clippy::cast_possible_truncation, reason = "pixel sizes")]
    fn extent(&self, s: &str) -> (i32, i32) {
        let f = self.font.as_scaled(self.scale);
        let mut w = 0.0;
        let mut prev = None;
        for ch in s.chars() {
            let id = f.glyph_id(ch);
            if let Some(p) = prev {
                w += f.kern(p, id);
            }
            w += f.h_advance(id);
            prev = Some(id);
        }
        (w.ceil() as i32, (f.ascent() - f.descent()).ceil() as i32)
    }

    /// `DrawText(…, DT_SINGLELINE | DT_NOCLIP)` into `buf` with colour `c`.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        clippy::too_many_arguments,
        reason = "pixel positions; DrawText's arguments"
    )]
    fn draw(
        &self,
        buf: &mut [u32],
        w: i32,
        h: i32,
        s: &str,
        rect: (i32, i32, i32, i32),
        align: (HAlign, VAlign),
        c: u32,
    ) {
        let (tw, th) = self.extent(s);
        let (l, t, r, b) = rect;
        let x0 = match align.0 {
            HAlign::Left => l,
            HAlign::Center => (l + r - tw) / 2,
            HAlign::Right => r - tw,
        };
        let y0 = match align.1 {
            VAlign::Top => t,
            VAlign::Center => (t + b - th) / 2,
            VAlign::Bottom => b - th,
        };
        let f = self.font.as_scaled(self.scale);
        let mut x = x0 as f32;
        let baseline = y0 as f32 + f.ascent();
        let mut prev = None;
        for ch in s.chars() {
            let id = f.glyph_id(ch);
            if let Some(p) = prev {
                x += f.kern(p, id);
            }
            let glyph = id.with_scale_and_position(self.scale, point(x, baseline));
            x += f.h_advance(id);
            prev = Some(id);
            let Some(outline) = self.font.outline_glyph(glyph) else {
                continue;
            };
            let bounds = outline.px_bounds();
            outline.draw(|gx, gy, cov| {
                let (px, py) = (
                    bounds.min.x as i32 + gx as i32,
                    bounds.min.y as i32 + gy as i32,
                );
                if cov <= 0.0 || px < 0 || py < 0 || px >= w || py >= h {
                    return;
                }
                let o = &mut buf[(py * w + px) as usize];
                // Coverage blends the text colour over what is there.
                let a = (cov.min(1.0) * 255.0).round() as u32;
                let mix = |s: u32| (((c >> s) & 0xff) * a + ((*o >> s) & 0xff) * (255 - a)) / 255;
                *o = mix(0) | mix(8) << 8 | mix(16) << 16;
            });
        }
    }
}

/// Drawing inputs: size, shift, alignment.
type DrawKey = (i32, i32, i64, i64, HAlign, VAlign);

/// The last word drawn, its inputs and the result (non-key pixels).
type Drawn = (String, DrawKey, Arc<Vec<(usize, Px)>>);

#[derive(Debug)]
pub struct Text {
    font: Option<SizedFont>,
    cur_word: usize,
    odd_even: u32,
    nf: i64,
    nb: i64,
    shift: (i64, i64),
    align: (HAlign, VAlign),
    /// Last drawing inputs and its result (non-key pixels).
    cache: Option<Drawn>,
}

fn load_font(c: &TextConfig, cx: &SetupCx<'_>) -> Option<SizedFont> {
    cx.resources
        .font(&c.font.face)
        .ok()
        .and_then(|b| SizedFont::new(&b, &c.font))
}

#[derive(Debug, Clone)]
pub struct TextFrame {
    pixels: Arc<Vec<(usize, Px)>>,
    blend: SimpleBlend,
}

impl Effect for Text {
    type Config = TextConfig;
    type Frame = TextFrame;

    const INFO: EffectInfo = EffectInfo {
        key: "render/text",
        group: Group::Render,
        name: "Text",
        help: "Shows words from a list.",
        legacy: Some(LegacyId::Builtin(28)),
        reference: rvs_core::Reference::Original("r_text.cpp"),
        can_have_children: false,
    };

    fn new(c: &TextConfig, cx: &mut SetupCx<'_>) -> Self {
        Text {
            font: load_font(c, cx),
            cur_word: 0,
            odd_even: 0,
            nf: 0,
            nb: 0,
            shift: (c.x_shift, c.y_shift),
            align: (c.halign, c.valign),
            cache: None,
        }
    }

    fn reconfigure(&mut self, c: &TextConfig, _: &ParamPath, cx: &mut SetupCx<'_>) {
        self.font = load_font(c, cx);
        self.shift = (c.x_shift, c.y_shift);
        self.align = (c.halign, c.valign);
        self.cache = None;
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::too_many_lines,
        reason = "the original's render"
    )]
    fn prepare(&mut self, c: &TextConfig, cx: &mut FrameCx<'_>) -> Prepared<TextFrame> {
        if cx.preinit {
            return Prepared::Passthrough;
        }
        let (w, h) = (cx.size.w.cast_signed(), cx.size.h.cast_signed());
        let words = c.text.matches(';').count() + 1;
        let beat = cx.beat;
        if (!c.on_beat && self.nf >= c.speed) || (c.on_beat && beat && self.nb == 0) {
            if !(c.insert_blank && self.odd_even.is_multiple_of(2)) {
                self.cur_word = if c.random_word {
                    cx.rng.next_u15() as usize % words
                } else {
                    (self.cur_word + 1) % words
                };
            }
            self.odd_even = (self.odd_even + 1) % 2;
        }
        if c.on_beat && beat && self.nb == 0 {
            self.nb = c.on_beat_speed;
        }
        let mut s = word(&c.text, self.cur_word, &cx.globals.reg);
        if c.insert_blank && self.odd_even == 0 {
            s.clear();
        }
        if (!c.on_beat && self.nf >= c.speed) || (c.on_beat && beat && self.nb == c.on_beat_speed) {
            self.nf = 0;
            if c.random_position && w > 0 && h > 0 {
                let (tw, th) = self.font.as_ref().map_or((0, 0), |f| f.extent(&s));
                self.align.0 = HAlign::Left;
                if tw < w {
                    let m = ((w - tw) as f32 / w as f32 * 100.0) as i32;
                    if m > 0 {
                        self.shift.0 = i64::from(cx.rng.next_u15().cast_signed() % m);
                    }
                }
                self.align.1 = VAlign::Top;
                if th < h {
                    let m = ((h - th) as f32 / h as f32 * 100.0) as i32;
                    if m > 0 {
                        self.shift.1 = i64::from(cx.rng.next_u15().cast_signed() % m);
                    }
                }
            } else {
                self.align = (c.halign, c.valign);
                self.shift = (c.x_shift, c.y_shift);
            }
        }
        // Without on-beat mode the text shows every frame; with it only
        // while the beat counter runs.
        let visible = !(c.on_beat && self.nb == 0);
        if !c.on_beat {
            self.nf += 1;
        }
        if c.on_beat && self.nb > 0 {
            self.nb -= 1;
        }
        if !visible {
            return Prepared::Passthrough;
        }
        let key_inputs = (w, h, self.shift.0, self.shift.1, self.align.0, self.align.1);
        if let Some((text, inputs, pixels)) = &self.cache
            && *text == s
            && *inputs == key_inputs
        {
            return Prepared::Render(TextFrame {
                pixels: Arc::clone(pixels),
                blend: c.blend_mode,
            });
        }
        let color = Px::from(c.color).0;
        let outline = Px::from(c.outline_color).0;
        let key = if color != 0 && outline != 0 {
            0
        } else if color != 8 && outline != 8 {
            8
        } else {
            10 // the original compares with 0x10 but uses 10
        };
        let mut buf = vec![key; (w * h).max(0) as usize];
        if let Some(font) = &self.font
            && !s.is_empty()
        {
            let dx = (self.shift.0 as f32 * w as f32 / 100.0) as i32;
            let dy = (self.shift.1 as f32 * h as f32 / 100.0) as i32;
            let rect = |ox: i32, oy: i32| (dx + ox, dy + oy, w + dx + ox, h + dy + oy);
            let o = i32::try_from(c.outline_size).unwrap_or(1);
            match c.outline {
                Outline::Outline => {
                    for (ox, oy) in [
                        (-o, -o),
                        (0, -o),
                        (o, -o),
                        (o, 0),
                        (o, o),
                        (0, o),
                        (-o, o),
                        (-o, 0),
                    ] {
                        font.draw(&mut buf, w, h, &s, rect(ox, oy), self.align, outline);
                    }
                }
                Outline::Shadow => font.draw(&mut buf, w, h, &s, rect(o, o), self.align, outline),
                Outline::None => {}
            }
            font.draw(&mut buf, w, h, &s, rect(0, 0), self.align, color);
        }
        let pixels: Arc<Vec<(usize, Px)>> = Arc::new(
            buf.iter()
                .enumerate()
                .filter(|&(_, &v)| v != key)
                .map(|(i, &v)| (i, Px(v)))
                .collect(),
        );
        self.cache = Some((s, key_inputs, Arc::clone(&pixels)));
        Prepared::Render(TextFrame {
            pixels,
            blend: c.blend_mode,
        })
    }
}

impl Pixels<Cpu> for Text {
    type State = ();
    fn create_state(_: &TextConfig, _: &mut rvs_core::backend::CpuDevice) {}
    fn render((): &mut (), f: &TextFrame, t: &mut CpuTarget<'_>) {
        let fb = t.front_mut();
        for &(i, c) in f.pixels.iter() {
            if let Some(p) = fb.get_mut(i) {
                *p = f.blend.apply(*p, c);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_and_placeholders() {
        let mut regs = vec![0.0; 100];
        regs[7] = 1.5;
        assert_eq!(word("a;b;c", 1, &regs), "b");
        assert_eq!(word("a;b", 5, &regs), "");
        assert_eq!(word("t=$(reg07:4.1)!", 0, &regs), "t= 1.5!");
        assert_eq!(word("$(title) at $(playpos)", 0, &regs), " at 0:00");
    }
}
