//! Timescope (original `r_timescope.cpp`): each frame draws one column, one
//! pixel per row coloured by the spectrum, one column further right each time.
//!
//! As in the original, the channel setting is decoded but **not used**: the
//! colours always come from the left spectrum (`visdata[0][0]`).

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamSpec};
use rvs_core::{
    BlendMode, Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px, Rgb,
};
use serde::{Deserialize, Serialize};

use crate::blend::line_blend;
use crate::codec::Payload;
use crate::render::clear_screen::rgb_from_legacy;
use crate::render::common::AudioChannel;
use crate::render::moving_particle::ParticleBlend;
use crate::render::ring::CHANNEL;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TimescopeConfig {
    pub color: Rgb,
    pub blend_mode: ParticleBlend,
    pub channel: AudioChannel,
    pub bands: i64,
}

impl Default for TimescopeConfig {
    fn default() -> Self {
        TimescopeConfig {
            color: Rgb {
                r: 255,
                g: 255,
                b: 255,
            },
            blend_mode: ParticleBlend::Default,
            channel: AudioChannel::Center,
            bands: 576,
        }
    }
}

const SCHEMA: &[ParamSpec] = &[
    ParamSpec {
        key: "color",
        label: "Color",
        help: None,
        kind: ParamKind::Color,
        group: None,
    },
    ParamSpec {
        key: "blend_mode",
        label: "Blend Mode",
        help: None,
        kind: ParamKind::Select {
            options: &["Replace", "Additive", "50/50", "Default"],
        },
        group: None,
    },
    CHANNEL,
    ParamSpec {
        key: "bands",
        label: "Bands",
        help: None,
        kind: ParamKind::Int { min: 16, max: 576 },
        group: None,
    },
];
rvs_core::impl_params_via_serde!(TimescopeConfig, SCHEMA);

impl TimescopeConfig {
    /// `load_config`: enabled, colour, blend (2 default, 1 additive), blendavg,
    /// which_ch, nbands.
    pub fn from_legacy(data: &[u8]) -> (Self, bool) {
        let mut p = Payload::new(data);
        let enabled = p.i32().is_none_or(|v| v != 0);
        let mut c = Self::default();
        if let Some(v) = p.i32() {
            c.color = rgb_from_legacy(v);
        }
        let blend = p.i32().unwrap_or(2);
        let blend_avg = p.i32().unwrap_or(0);
        c.blend_mode = match (blend, blend_avg) {
            (2, _) => ParticleBlend::Default,
            (1, _) => ParticleBlend::Additive,
            (_, a) if a != 0 => ParticleBlend::FiftyFifty,
            _ => ParticleBlend::Replace,
        };
        if let Some(v) = p.i32() {
            c.channel = match v {
                0 => AudioChannel::Left,
                1 => AudioChannel::Right,
                _ => AudioChannel::Center,
            };
        }
        if let Some(v) = p.i32() {
            c.bands = i64::from(v);
        }
        (c, enabled)
    }
}

#[derive(Debug, Default)]
pub struct Timescope {
    x: u32,
}

#[derive(Debug, Clone)]
pub struct TimescopeFrame {
    x: u32,
    column: Vec<Px>,
    mode: BlendMode,
}

impl Effect for Timescope {
    type Config = TimescopeConfig;
    type Frame = TimescopeFrame;

    const INFO: EffectInfo = EffectInfo {
        key: "render/timescope",
        group: Group::Render,
        name: "Timescope",
        help: "A spectrogram drawn one column per frame.",
        legacy: Some(LegacyId::Builtin(39)),
        reference: rvs_core::Reference::Original("r_timescope.cpp"),
        can_have_children: false,
    };

    fn new(_: &TimescopeConfig, _: &mut SetupCx<'_>) -> Self {
        Timescope::default()
    }

    fn prepare(&mut self, c: &TimescopeConfig, cx: &mut FrameCx<'_>) -> Prepared<TimescopeFrame> {
        if cx.preinit || cx.size.w == 0 {
            return Prepared::Passthrough;
        }
        self.x = (self.x + 1) % cx.size.w;
        let h = i64::from(cx.size.h);
        let tint = Px::from(c.color).0;
        let spectrum = &cx.audio.legacy.spectrum[0];
        let column = (0..h)
            .map(|i| {
                // (i·nbands)/h may exceed 575 for nbands > 576 (out of bounds in
                // the original); clamped here.
                let band = usize::try_from(i * c.bands / h).unwrap_or(0).min(575);
                let v = u32::from(spectrum[band]);
                let ch = |s: u32| ((((tint >> s) & 0xff) * v) / 256) << s;
                Px(ch(0) | ch(8) | ch(16))
            })
            .collect();
        let mode = match c.blend_mode {
            ParticleBlend::Replace => BlendMode::Replace,
            ParticleBlend::Additive => BlendMode::Additive,
            ParticleBlend::FiftyFifty => BlendMode::FiftyFifty,
            ParticleBlend::Default => cx.render.line_blend,
        };
        Prepared::Render(TimescopeFrame {
            x: self.x,
            column,
            mode,
        })
    }
}

impl Pixels<Cpu> for Timescope {
    type State = ();
    fn create_state(_: &TimescopeConfig, _: &mut rvs_core::backend::CpuDevice) {}
    fn render((): &mut (), f: &TimescopeFrame, target: &mut CpuTarget<'_>) {
        let w = target.size.w as usize;
        for (row, &c) in target.front_mut().chunks_mut(w).zip(&f.column) {
            let p = &mut row[f.x as usize];
            *p = line_blend(f.mode, *p, c);
        }
    }
}
