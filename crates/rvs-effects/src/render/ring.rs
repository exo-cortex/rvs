//! Ring (original `r_oscring.cpp`): an 80-segment circle whose radius follows
//! the waveform or the spectrum (mirrored at the half), with the colour cycle.

#![expect(clippy::approx_constant, reason = "the original uses 3.14159, not π")]

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Rgb};
use serde::{Deserialize, Serialize};

use crate::codec::Payload;
use crate::render::common::{
    AudioChannel, ColorCycle, Segments, TooManyColors, channel_data, legacy_colors,
};

/// Where the shape sits horizontally (`effect >> 4`: 0 left, 2 center, else right).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum HPosition {
    Left,
    Right,
    #[default]
    Center,
}

impl HPosition {
    pub(crate) fn from_effect(effect: i32) -> Self {
        match effect >> 4 {
            0 => HPosition::Left,
            2 => HPosition::Center,
            _ => HPosition::Right,
        }
    }

    pub(crate) fn center_x(self, w: i32) -> i32 {
        match self {
            HPosition::Left => w / 4,
            HPosition::Center => w / 2,
            HPosition::Right => w / 2 + w / 4,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RingSource {
    #[default]
    Oscilloscope,
    Spectrum,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RingConfig {
    pub source: RingSource,
    pub channel: AudioChannel,
    pub position: HPosition,
    /// 1..=64, of 32 for full size.
    pub size: i64,
    pub colors: Vec<Rgb>,
}

impl Default for RingConfig {
    fn default() -> Self {
        RingConfig {
            source: RingSource::Oscilloscope,
            channel: AudioChannel::Center,
            position: HPosition::Center,
            size: 8,
            colors: vec![Rgb {
                r: 255,
                g: 255,
                b: 255,
            }],
        }
    }
}

pub(crate) const POSITION: ParamSpec = ParamSpec {
    key: "position",
    label: "Position",
    help: None,
    kind: ParamKind::Select {
        options: &["Left", "Right", "Center"],
    },
    group: None,
};
pub(crate) const CHANNEL: ParamSpec = ParamSpec {
    key: "channel",
    label: "Channel",
    help: None,
    kind: ParamKind::Select {
        options: &["Left", "Right", "Center"],
    },
    group: None,
};
pub(crate) const COLORS: ParamSpec = ParamSpec {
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
};

const SCHEMA: &[ParamSpec] = &[
    ParamSpec {
        key: "source",
        label: "Source",
        help: None,
        kind: ParamKind::Select {
            options: &["Oscilloscope", "Spectrum"],
        },
        group: None,
    },
    CHANNEL,
    POSITION,
    ParamSpec {
        key: "size",
        label: "Size",
        help: None,
        kind: ParamKind::Int { min: 1, max: 64 },
        group: None,
    },
    COLORS,
];
rvs_core::impl_params_via_serde!(RingConfig, SCHEMA);

impl RingConfig {
    /// `load_config`: effect bits, colours (more than 16 → one white), size, source.
    pub fn from_legacy(data: &[u8]) -> Self {
        let mut p = Payload::new(data);
        let effect = p.i32().unwrap_or(2 << 2 | 2 << 4);
        let colors = legacy_colors(&mut p, TooManyColors::White);
        let size = p.i32().map_or(8, i64::from);
        let source = if p.i32().unwrap_or(0) != 0 {
            RingSource::Spectrum
        } else {
            RingSource::Oscilloscope
        };
        RingConfig {
            source,
            channel: AudioChannel::from_effect_bits(effect),
            position: HPosition::from_effect(effect),
            size,
            colors,
        }
    }
}

#[derive(Debug, Default)]
pub struct Ring {
    cycle: ColorCycle,
}

impl Effect for Ring {
    type Config = RingConfig;
    type Frame = Segments;

    const INFO: EffectInfo = EffectInfo {
        key: "render/ring",
        group: Group::Render,
        name: "Ring",
        help: "A circle that pulses with the audio.",
        legacy: Some(LegacyId::Builtin(14)),
        reference: rvs_core::Reference::Original("r_oscring.cpp"),
        can_have_children: false,
    };

    fn new(_: &RingConfig, _: &mut SetupCx<'_>) -> Self {
        Ring::default()
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::many_single_char_names,
        clippy::cast_precision_loss,
        reason = "the original's int conversions and names"
    )]
    fn prepare(&mut self, c: &RingConfig, cx: &mut FrameCx<'_>) -> Prepared<Segments> {
        if cx.preinit {
            return Prepared::Passthrough;
        }
        let Some(color) = self.cycle.next(&c.colors) else {
            return Prepared::Passthrough;
        };
        let spectrum = c.source == RingSource::Spectrum;
        let fa = channel_data(&cx.audio.legacy, !spectrum, c.channel);
        let (w, h) = (
            i32::try_from(cx.size.w).unwrap_or(0),
            i32::try_from(cx.size.h).unwrap_or(0),
        );
        let s = c.size as f64 / 32.0;
        let is = (f64::from(h) * s).min(f64::from(w) * s);
        let (cx_, cy) = (c.position.center_x(w), h / 2);
        // Radius scale for point q (0..=40, mirrored above 40).
        let sca = |q: usize| {
            if spectrum {
                let (a, b) = (i32::from(fa[q * 2]) / 2, i32::from(fa[q * 2 + 1]) / 2);
                0.1 + (f64::from(a + b) / 255.0) * 0.9
            } else {
                0.1 + (f64::from(fa[q] ^ 128) / 255.0) * 0.9
            }
        };
        let point = |a: f64, sc: f64| {
            (
                (f64::from(cx_) + a.cos() * is * sc) as i32,
                (f64::from(cy) + a.sin() * is * sc) as i32,
            )
        };
        let on_screen = |(x, y): (i32, i32)| (0..w).contains(&x) && (0..h).contains(&y);
        let mut a = 0.0f64;
        let mut last = point(a, sca(0));
        let mut lines = Vec::with_capacity(80);
        for q in 1..=80usize {
            a -= 3.14159 * 2.0 / 80.0;
            let next = point(a, sca(if q > 40 { 80 - q } else { q }));
            if on_screen(next) || on_screen(last) {
                lines.push([next.0, next.1, last.0, last.1]);
            }
            last = next;
        }
        Prepared::Render(Segments {
            lines,
            color,
            width: i32::from(cx.render.line_width),
            mode: cx.render.line_blend,
        })
    }
}

impl Pixels<Cpu> for Ring {
    type State = ();
    fn create_state(_: &RingConfig, _: &mut rvs_core::backend::CpuDevice) {}
    fn render((): &mut (), f: &Segments, t: &mut CpuTarget<'_>) {
        let (w, h) = (t.size.w.cast_signed(), t.size.h.cast_signed());
        f.draw(t.front_mut(), w, h);
    }
}
