//! Pieces shared by the original's simple render effects (Simple, Ring,
//! Oscilloscope Star, Rotating Stars, …): the colour cycle, colour lists,
//! audio channel selection and line-segment lists.

use rvs_core::audio::{LEGACY_LEN, LegacyVisData};
use rvs_core::{BlendMode, Px, Rgb};
use serde::{Deserialize, Serialize};

use crate::codec::Payload;
use crate::draw::Canvas;
use crate::render::clear_screen::rgb_from_legacy;

/// The colour cycle every one of these effects has: 64 frames from each
/// colour to the next, integer blend (`r_simple.cpp`, `r_oscring.cpp`, …).
#[derive(Debug, Default)]
pub struct ColorCycle {
    pos: usize,
}

impl ColorCycle {
    /// Advance one frame and return the current colour; `None` without colours.
    pub fn next(&mut self, colors: &[Rgb]) -> Option<Px> {
        if colors.is_empty() {
            return None;
        }
        self.pos += 1;
        if self.pos >= colors.len() * 64 {
            self.pos = 0;
        }
        let (p, r) = (self.pos / 64, (self.pos % 64) as u32);
        let c1 = Px::from(colors[p]).0;
        let c2 = Px::from(colors[if p + 1 < colors.len() { p + 1 } else { 0 }]).0;
        let mix = |s: u32| ((((c1 >> s) & 255) * (63 - r) + ((c2 >> s) & 255) * r) / 64) << s;
        Some(Px(mix(0) | mix(8) | mix(16)))
    }
}

/// What a legacy colour count above 16 means: no colours (Simple, Rotating
/// Stars) or one, the default white (Ring, Oscilloscope Star).
#[derive(Debug, Clone, Copy)]
pub enum TooManyColors {
    None,
    White,
}

/// `num_colors` then that many colour ints, as all these effects save them.
pub fn legacy_colors(p: &mut Payload<'_>, too_many: TooManyColors) -> Vec<Rgb> {
    let n = p.i32().unwrap_or(1);
    if (0..=16).contains(&n) {
        (0..n).map_while(|_| p.i32().map(rgb_from_legacy)).collect()
    } else {
        match too_many {
            TooManyColors::None => Vec::new(),
            TooManyColors::White => vec![Rgb {
                r: 255,
                g: 255,
                b: 255,
            }],
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AudioChannel {
    Left,
    Right,
    #[default]
    Center,
}

impl AudioChannel {
    /// Bits 2–3 of the packed `effect` int (2 and 3 both mean center).
    pub fn from_effect_bits(effect: i32) -> Self {
        match (effect >> 2) & 3 {
            0 => AudioChannel::Left,
            1 => AudioChannel::Right,
            _ => AudioChannel::Center,
        }
    }
}

/// `fa_data`: the 576 bytes an effect reads. "Center" is
/// `visdata[..][0][x]/2 + visdata[..][1][x]/2` on **signed** chars, also for
/// the spectrum (values above 127 turn negative before halving).
pub fn channel_data(
    vis: &LegacyVisData,
    waveform: bool,
    channel: AudioChannel,
) -> [u8; LEGACY_LEN] {
    let side = |ch: usize| -> [u8; LEGACY_LEN] {
        if waveform {
            vis.waveform[ch].map(i8::cast_unsigned)
        } else {
            vis.spectrum[ch]
        }
    };
    match channel {
        AudioChannel::Left => side(0),
        AudioChannel::Right => side(1),
        AudioChannel::Center => {
            let (l, r) = (side(0), side(1));
            std::array::from_fn(|x| {
                (i32::from(l[x].cast_signed()) / 2 + i32::from(r[x].cast_signed()) / 2) as u8
            })
        }
    }
}

/// Lines computed by the control step, drawn by the pixel step.
#[derive(Debug, Clone)]
pub struct Segments {
    pub lines: Vec<[i32; 4]>,
    pub color: Px,
    pub width: i32,
    pub mode: BlendMode,
}

impl Segments {
    pub fn draw(&self, fb: &mut [Px], width: i32, height: i32) {
        let mut cv = Canvas {
            fb,
            width,
            height,
            mode: self.mode,
        };
        for &[x1, y1, x2, y2] in &self.lines {
            cv.line(x1, y1, x2, y2, self.color, self.width);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_cycle_blends_over_64_frames() {
        let colors = [Rgb { r: 0, g: 0, b: 0 }, Rgb { r: 0, g: 0, b: 64 }];
        let mut c = ColorCycle::default();
        // First frame: pos 1 → 1/64 of the way to the second colour (64·1/64 = 1).
        assert_eq!(c.next(&colors), Some(Px(1)));
        assert_eq!(ColorCycle::default().next(&[]), None);
    }
}

/// Single pixels computed by the control step (index into the frame).
#[derive(Debug, Clone)]
pub struct Dots {
    pub dots: Vec<(usize, Px)>,
    pub mode: BlendMode,
}

impl Dots {
    pub fn draw(&self, fb: &mut [Px]) {
        for &(i, c) in &self.dots {
            if let Some(p) = fb.get_mut(i) {
                *p = crate::blend::line_blend(self.mode, *p, c);
            }
        }
    }
}

/// `initcolortab` of Dot Fountain / Dot Plane: 5 colours → 64 entries,
/// 16 steps between neighbours in 16.16 fixed point.
pub fn color_tab5(colors: &[Rgb]) -> [Px; 64] {
    let c = |i: usize| {
        colors
            .get(i)
            .map_or(0, |&rgb| Px::from(rgb).0.cast_signed())
    };
    let mut tab = [Px(0); 64];
    for t in 0..4 {
        let (c0, c1) = (c(t), c(t + 1));
        let ch = |v: i32, s: i32| (v >> s) & 255;
        let mut v = [ch(c0, 0) << 16, ch(c0, 8) << 16, ch(c0, 16) << 16];
        let d = [0, 8, 16].map(|s| ((ch(c1, s) - ch(c0, s)) << 16) / 16);
        for x in 0..16 {
            tab[t * 16 + x] =
                Px(((v[0] >> 16) | ((v[1] >> 16) << 8) | ((v[2] >> 16) << 16)).cast_unsigned());
            for k in 0..3 {
                v[k] += d[k];
            }
        }
    }
    tab
}

/// Legacy ints of the Dot Fountain / Dot Plane default colours ("reverse BGR").
pub const DOT_COLORS: [i32; 5] = [0x1c_6b18, 0xff_0a23, 0x2a_1d74, 0x90_36d9, 0x6b_88ff];

/// Replace / Additive / 50/50, from the legacy `blend` and `blendavg` flags
/// (additive wins when both are set): Brightness, Interleave, …
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SimpleBlend {
    #[default]
    Replace,
    Additive,
    #[serde(rename = "50/50")]
    FiftyFifty,
}

impl SimpleBlend {
    pub fn from_flags(additive: bool, average: bool) -> Self {
        if additive {
            SimpleBlend::Additive
        } else if average {
            SimpleBlend::FiftyFifty
        } else {
            SimpleBlend::Replace
        }
    }

    /// `BLEND(dst, c)` / `BLEND_AVG(dst, c)` / `c`.
    pub fn apply(self, dst: Px, c: Px) -> Px {
        match self {
            SimpleBlend::Replace => c,
            SimpleBlend::Additive => crate::blend::line_blend(BlendMode::Additive, dst, c),
            SimpleBlend::FiftyFifty => crate::blend::avg(dst, c),
        }
    }
}

pub const SIMPLE_BLEND: rvs_core::params::ParamSpec = rvs_core::params::ParamSpec {
    key: "blend_mode",
    label: "Blend Mode",
    help: None,
    kind: rvs_core::params::ParamKind::Select {
        options: &["Replace", "Additive", "50/50"],
    },
    group: None,
};
