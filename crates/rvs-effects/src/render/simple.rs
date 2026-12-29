//! Simple (original `r_simple.cpp`): the classic oscilloscope / spectrum
//! analyzer, drawn as lines, solid bars or dots, cycling through up to 16
//! colours (64 frames per colour).
//!
//! Dot modes write pixels directly; line and solid modes use [`Canvas::line`]
//! with the line width and blend mode from Set Render Mode. Arithmetic is
//! `f32` like the original's `float`s (the original may keep x87 extended
//! precision in between; listed in `wiki/legacy/deviations.md`).

use rvs_core::audio::LEGACY_LEN;
use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamSpec};
use rvs_core::{
    BlendMode, Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px, Rgb,
};
use serde::{Deserialize, Serialize};

use crate::codec::Payload;
use crate::draw::Canvas;
use crate::render::clear_screen::rgb_from_legacy;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SimpleKind {
    #[default]
    #[serde(rename = "Solid Analyzer")]
    SolidAnalyzer,
    #[serde(rename = "Line Analyzer")]
    LineAnalyzer,
    #[serde(rename = "Line Scope")]
    LineScope,
    #[serde(rename = "Solid Scope")]
    SolidScope,
    #[serde(rename = "Dot Analyzer")]
    DotAnalyzer,
    #[serde(rename = "Dot Scope")]
    DotScope,
}

impl SimpleKind {
    /// Scopes read the waveform, analyzers the spectrum.
    fn waveform(self) -> bool {
        matches!(
            self,
            SimpleKind::LineScope | SimpleKind::SolidScope | SimpleKind::DotScope
        )
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AudioChannel {
    Left,
    Right,
    #[default]
    Center,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Position {
    Top,
    Bottom,
    #[default]
    Center,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SimpleConfig {
    pub kind: SimpleKind,
    pub channel: AudioChannel,
    pub position: Position,
    pub colors: Vec<Rgb>,
}

impl Default for SimpleConfig {
    fn default() -> Self {
        SimpleConfig {
            kind: SimpleKind::SolidAnalyzer,
            channel: AudioChannel::Center,
            position: Position::Center,
            colors: vec![Rgb {
                r: 255,
                g: 255,
                b: 255,
            }],
        }
    }
}

const SCHEMA: &[ParamSpec] = &[
    ParamSpec {
        key: "kind",
        label: "Render",
        help: None,
        kind: ParamKind::Select {
            options: &[
                "Solid Analyzer",
                "Line Analyzer",
                "Line Scope",
                "Solid Scope",
                "Dot Analyzer",
                "Dot Scope",
            ],
        },
        group: None,
    },
    ParamSpec {
        key: "channel",
        label: "Channel",
        help: None,
        kind: ParamKind::Select {
            options: &["Left", "Right", "Center"],
        },
        group: None,
    },
    ParamSpec {
        key: "position",
        label: "Position",
        help: None,
        kind: ParamKind::Select {
            options: &["Top", "Bottom", "Center"],
        },
        group: None,
    },
    ParamSpec {
        key: "colors",
        label: "Colors",
        help: None,
        kind: ParamKind::List {
            item: &[ParamSpec {
                key: "color",
                label: "Color",
                help: None,
                kind: ParamKind::Color,
                group: None,
            }],
            min_len: 0,
            max_len: 16,
        },
        group: None,
    },
];
rvs_core::impl_params_via_serde!(SimpleConfig, SCHEMA);

impl SimpleConfig {
    /// `load_config`: one packed `effect` int (bits 0–1 type, 2–3 channel,
    /// 4–5 position, 6 dots), the colour count, the colours. More than 16
    /// colours means none (the effect then draws nothing).
    pub fn from_legacy(data: &[u8]) -> Self {
        let mut p = Payload::new(data);
        let effect = p.i32().unwrap_or(2 << 2 | 2 << 4);
        let kind = match (effect & 1 << 6 != 0, effect & 3) {
            (true, 2 | 3) => SimpleKind::DotScope,
            (true, _) => SimpleKind::DotAnalyzer,
            (false, 0) => SimpleKind::SolidAnalyzer,
            (false, 1) => SimpleKind::LineAnalyzer,
            (false, 2) => SimpleKind::LineScope,
            (false, _) => SimpleKind::SolidScope,
        };
        let channel = match (effect >> 2) & 3 {
            0 => AudioChannel::Left,
            1 => AudioChannel::Right,
            _ => AudioChannel::Center,
        };
        let position = match (effect >> 4) & 3 {
            0 => Position::Top,
            1 => Position::Bottom,
            _ => Position::Center,
        };
        let n = p.i32().unwrap_or(1);
        let colors = if (0..=16).contains(&n) {
            (0..n).map_while(|_| p.i32().map(rgb_from_legacy)).collect()
        } else {
            Vec::new()
        };
        SimpleConfig {
            kind,
            channel,
            position,
            colors,
        }
    }
}

#[derive(Debug, Default)]
pub struct Simple {
    color_pos: usize,
}

#[derive(Debug, Clone)]
pub struct SimpleFrame {
    kind: SimpleKind,
    position: Position,
    /// `fa_data`: the 576 bytes the original reads.
    data: Box<[u8; LEGACY_LEN]>,
    color: Px,
    mode: BlendMode,
    line_width: i32,
}

impl Effect for Simple {
    type Config = SimpleConfig;
    type Frame = SimpleFrame;

    const INFO: EffectInfo = EffectInfo {
        key: "render/simple",
        group: Group::Render,
        name: "Simple",
        help: "Oscilloscope or spectrum analyzer.",
        legacy: Some(LegacyId::Builtin(0)),
        can_have_children: false,
    };

    fn new(_: &SimpleConfig, _: &mut SetupCx<'_>) -> Self {
        Simple::default()
    }

    fn prepare(&mut self, c: &SimpleConfig, cx: &mut FrameCx<'_>) -> Prepared<SimpleFrame> {
        if c.colors.is_empty() || cx.preinit {
            return Prepared::Passthrough;
        }
        // Colour cycle: 64 steps from each colour to the next.
        self.color_pos += 1;
        if self.color_pos >= c.colors.len() * 64 {
            self.color_pos = 0;
        }
        let (p, r) = (self.color_pos / 64, (self.color_pos % 64) as u32);
        let c1 = Px::from(c.colors[p]).0;
        let c2 = Px::from(c.colors[if p + 1 < c.colors.len() { p + 1 } else { 0 }]).0;
        let mix = |s: u32| ((((c1 >> s) & 255) * (63 - r) + ((c2 >> s) & 255) * r) / 64) << s;
        let color = Px(mix(0) | mix(8) | mix(16));

        let vis = &cx.audio.legacy;
        let wave = c.kind.waveform();
        let side = |ch: usize| -> [u8; LEGACY_LEN] {
            if wave {
                vis.waveform[ch].map(i8::cast_unsigned)
            } else {
                vis.spectrum[ch]
            }
        };
        let data = match c.channel {
            AudioChannel::Left => side(0),
            AudioChannel::Right => side(1),
            // `visdata[w][0][x]/2 + visdata[w][1][x]/2` on signed chars, also
            // for the spectrum (values above 127 turn negative first).
            AudioChannel::Center => {
                let (l, r) = (side(0), side(1));
                std::array::from_fn(|x| {
                    (i32::from(l[x].cast_signed()) / 2 + i32::from(r[x].cast_signed()) / 2) as u8
                })
            }
        };
        Prepared::Render(SimpleFrame {
            kind: c.kind,
            position: c.position,
            data: Box::new(data),
            color,
            mode: cx.render.line_blend,
            line_width: i32::from(cx.render.line_width),
        })
    }
}

impl Pixels<Cpu> for Simple {
    type State = ();
    fn create_state(_: &SimpleConfig, _: &mut rvs_core::backend::CpuDevice) {}

    #[expect(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::many_single_char_names,
        reason = "the original's float/int casts and names"
    )]
    fn render((): &mut (), f: &SimpleFrame, target: &mut CpuTarget<'_>) {
        let (w, h) = (target.size.w.cast_signed(), target.size.h.cast_signed());
        let mut cv = Canvas {
            fb: target.front_mut(),
            width: w,
            height: h,
            mode: f.mode,
        };
        let fa = |i: usize| f32::from(f.data[i.min(LEGACY_LEN - 1)]);
        let fa128 = |i: usize| f32::from(f.data[i.min(LEGACY_LEN - 1)] ^ 128);
        let yscale = h as f32 / 2.0 / 256.0;
        let xscale = 288.0 / w as f32;
        let y_pos = f.position as i32; // Top 0, Bottom 1, Center 2
        let scope_y = if y_pos == 2 { h / 4 } else { y_pos * h / 2 };
        // Analyzer baseline and direction.
        let (mut h2, mut ys, adj) = (h / 2, yscale, i32::from(y_pos == 1));
        if y_pos != 1 {
            ys = -ys;
        }
        if y_pos == 2 {
            h2 -= (ys * 256.0 / 2.0) as i32;
        }
        let sample = |get: &dyn Fn(usize) -> f32, x: i32, step: f32| {
            let r = x as f32 * step;
            let i = r as usize;
            let s1 = r - (r as i32) as f32;
            get(i) * (1.0 - s1) + get(i + 1) * s1
        };
        let dot = |cv: &mut Canvas<'_>, x: i32, y: i32| {
            if (0..h).contains(&y) {
                cv.fb[(x + y * w) as usize] = f.color;
            }
        };
        match f.kind {
            SimpleKind::DotScope => {
                for x in 0..w {
                    let yr = sample(&fa128, x, xscale);
                    dot(&mut cv, x, scope_y + (yr * yscale) as i32);
                }
            }
            SimpleKind::DotAnalyzer => {
                for x in 0..w {
                    let yr = sample(&fa, x, 200.0 / w as f32);
                    dot(&mut cv, x, h2 + adj + (yr * ys - 1.0) as i32);
                }
            }
            SimpleKind::SolidAnalyzer => {
                for x in 0..w {
                    let yr = sample(&fa, x, 200.0 / w as f32);
                    cv.line(
                        x,
                        h2 - adj,
                        x,
                        h2 + adj + (yr * ys - 1.0) as i32,
                        f.color,
                        f.line_width,
                    );
                }
            }
            SimpleKind::LineAnalyzer => {
                let xs = 1.0 / xscale * (288.0 / 200.0);
                let (mut lx, mut ly) = (0, h2 + (fa(0) * ys) as i32);
                for x in 1..200usize {
                    let oy = h2 + (fa(x) * ys) as i32;
                    let ox = (x as f32 * xs) as i32;
                    cv.line(lx, ly, ox, oy, f.color, f.line_width);
                    (lx, ly) = (ox, oy);
                }
            }
            SimpleKind::LineScope => {
                let xs = 1.0 / xscale;
                let (mut lx, mut ly) = (0, scope_y + (fa128(0) * yscale) as i32);
                for x in 1..288usize {
                    let ox = (x as f32 * xs) as i32;
                    let oy = scope_y + (fa128(x) * yscale) as i32;
                    cv.line(lx, ly, ox, oy, f.color, f.line_width);
                    (lx, ly) = (ox, oy);
                }
            }
            SimpleKind::SolidScope => {
                let base = scope_y + (yscale * 128.0) as i32;
                for x in 0..w {
                    let yr = sample(&fa128, x, xscale);
                    cv.line(
                        x,
                        base - 1,
                        x,
                        scope_y + (yr * yscale) as i32,
                        f.color,
                        f.line_width,
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_effect_bits() {
        // Dot (bit 6) + scope (bit 1), right channel, top; two colours.
        let mut data = (1i32 << 6 | 2 | 1 << 2).to_le_bytes().to_vec();
        data.extend(2i32.to_le_bytes());
        data.extend(0x0000_00ffi32.to_le_bytes());
        data.extend(0x00ff_0000i32.to_le_bytes());
        let c = SimpleConfig::from_legacy(&data);
        assert_eq!(
            (c.kind, c.channel, c.position),
            (SimpleKind::DotScope, AudioChannel::Right, Position::Top)
        );
        assert_eq!(
            c.colors,
            [Rgb { r: 0, g: 0, b: 255 }, Rgb { r: 255, g: 0, b: 0 }]
        );
        // More than 16 colours: none, and the effect draws nothing.
        let mut data = 0i32.to_le_bytes().to_vec();
        data.extend(17i32.to_le_bytes());
        assert_eq!(SimpleConfig::from_legacy(&data).colors, []);
    }

    #[test]
    fn center_channel_halves_signed_chars() {
        // Spectrum 200 and 100: as signed chars −56/2 + 100/2 = 22.
        let a = 200u8.cast_signed();
        let b = 100u8.cast_signed();
        assert_eq!((i32::from(a) / 2 + i32::from(b) / 2) as u8, 22);
    }
}
