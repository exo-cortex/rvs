//! Oscilloscope Star (original `r_oscstar.cpp`): five rotating arms, each a
//! slice of 64 waveform samples bent sideways, widening toward the tip.

#![expect(clippy::approx_constant, reason = "the original uses 3.14159, not π")]

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Rgb};
use serde::{Deserialize, Serialize};

use crate::codec::Payload;
use crate::render::common::{
    AudioChannel, ColorCycle, Segments, TooManyColors, channel_data, legacy_colors,
};
use crate::render::ring::{CHANNEL, COLORS, HPosition, POSITION};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OscilloscopeStarConfig {
    pub channel: AudioChannel,
    pub position: HPosition,
    pub size: i64,
    pub rotation: i64,
    pub colors: Vec<Rgb>,
}

impl Default for OscilloscopeStarConfig {
    fn default() -> Self {
        OscilloscopeStarConfig {
            channel: AudioChannel::Center,
            position: HPosition::Center,
            size: 8,
            rotation: 3,
            colors: vec![Rgb {
                r: 255,
                g: 255,
                b: 255,
            }],
        }
    }
}

const SCHEMA: &[ParamSpec] = &[
    CHANNEL,
    POSITION,
    ParamSpec {
        key: "size",
        label: "Size",
        help: None,
        kind: ParamKind::Int { min: 1, max: 64 },
        group: None,
    },
    ParamSpec {
        key: "rotation",
        label: "Rotation",
        help: None,
        kind: ParamKind::Int { min: -16, max: 16 },
        group: None,
    },
    COLORS,
];
rvs_core::impl_params_via_serde!(OscilloscopeStarConfig, SCHEMA);

impl OscilloscopeStarConfig {
    /// `load_config`: effect bits, colours (more than 16 → one white), size, rot.
    pub fn from_legacy(data: &[u8]) -> Self {
        let mut p = Payload::new(data);
        let effect = p.i32().unwrap_or(2 << 2 | 2 << 4);
        let colors = legacy_colors(&mut p, TooManyColors::White);
        let size = p.i32().map_or(8, i64::from);
        let rotation = p.i32().map_or(3, i64::from);
        OscilloscopeStarConfig {
            channel: AudioChannel::from_effect_bits(effect),
            position: HPosition::from_effect(effect),
            size,
            rotation,
            colors,
        }
    }
}

#[derive(Debug, Default)]
pub struct OscilloscopeStar {
    cycle: ColorCycle,
    angle: f64,
}

impl Effect for OscilloscopeStar {
    type Config = OscilloscopeStarConfig;
    type Frame = Segments;

    const INFO: EffectInfo = EffectInfo {
        key: "render/oscilloscope-star",
        group: Group::Render,
        name: "Oscilloscope Star",
        help: "Five rotating waveform arms.",
        legacy: Some(LegacyId::Builtin(2)),
        reference: rvs_core::Reference::Original("r_oscstar.cpp"),
        can_have_children: false,
    };

    fn new(_: &OscilloscopeStarConfig, _: &mut SetupCx<'_>) -> Self {
        OscilloscopeStar::default()
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::many_single_char_names,
        clippy::cast_precision_loss,
        reason = "the original's int conversions and names"
    )]
    fn prepare(&mut self, c: &OscilloscopeStarConfig, cx: &mut FrameCx<'_>) -> Prepared<Segments> {
        if cx.preinit {
            return Prepared::Passthrough;
        }
        let Some(color) = self.cycle.next(&c.colors) else {
            return Prepared::Passthrough;
        };
        let fa = channel_data(&cx.audio.legacy, true, c.channel);
        let (w, h) = (
            i32::try_from(cx.size.w).unwrap_or(0),
            i32::try_from(cx.size.h).unwrap_or(0),
        );
        let s = c.size as f64 / 32.0;
        let is = ((f64::from(h) * s) as i32).min((f64::from(w) * s) as i32);
        let cx_ = c.position.center_x(w);
        let on_screen = |x: i32, y: i32| (0..w).contains(&x) && (0..h).contains(&y);
        let mut lines = Vec::with_capacity(5 * 64);
        let mut ii = 0usize;
        for q in 0..5 {
            let arm = self.angle + f64::from(q) * (3.14159 * 2.0 / 5.0);
            let (sn, cs) = (arm.sin(), arm.cos());
            let (mut lx, mut ly) = (cx_, h / 2);
            let dp = f64::from(is) / 64.0;
            let mut p = 0.0;
            let mut dfactor = 1.0 / 1024.0;
            for _ in 0..64 {
                let ale = f64::from(i32::from(fa[ii] ^ 128) - 128) * dfactor * f64::from(is);
                ii += 1;
                let x = cx_ + (cs * p) as i32 - (sn * ale) as i32;
                let y = h / 2 + (sn * p) as i32 + (cs * ale) as i32;
                if on_screen(x, y) || on_screen(lx, ly) {
                    lines.push([x, y, lx, ly]);
                }
                (lx, ly) = (x, y);
                p += dp;
                dfactor -= ((1.0 / 1024.0) - (1.0 / 128.0)) / 64.0;
            }
        }
        self.angle += 0.01 * c.rotation as f64;
        if self.angle >= 3.14159 * 2.0 {
            self.angle -= 3.14159 * 2.0;
        }
        Prepared::Render(Segments {
            lines,
            color,
            width: i32::from(cx.render.line_width),
            mode: cx.render.line_blend,
        })
    }
}

impl Pixels<Cpu> for OscilloscopeStar {
    type State = ();
    fn create_state(_: &OscilloscopeStarConfig, _: &mut rvs_core::backend::CpuDevice) {}
    fn render((): &mut (), f: &Segments, t: &mut CpuTarget<'_>) {
        let (w, h) = (t.size.w.cast_signed(), t.size.h.cast_signed());
        f.draw(t.front_mut(), w, h);
    }
}
