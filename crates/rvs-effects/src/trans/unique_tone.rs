//! Unique Tone (original `r_onetone.cpp`): replaces every pixel by one colour
//! scaled by the pixel's brightest channel, optionally blended.

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamSpec};
use rvs_core::{
    BlendMode, Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px, Rgb,
};
use serde::{Deserialize, Serialize};

use crate::blend::line_blend;
use crate::codec::Payload;
use crate::render::clear_screen::rgb_from_legacy;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToneBlend {
    #[default]
    Replace,
    Additive,
    #[serde(rename = "50/50")]
    FiftyFifty,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UniqueToneConfig {
    pub color: Rgb,
    pub blend_mode: ToneBlend,
    pub invert: bool,
}

impl Default for UniqueToneConfig {
    fn default() -> Self {
        UniqueToneConfig {
            color: Rgb {
                r: 255,
                g: 255,
                b: 255,
            },
            blend_mode: ToneBlend::Replace,
            invert: false,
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
            options: &["Replace", "Additive", "50/50"],
        },
        group: None,
    },
    ParamSpec {
        key: "invert",
        label: "Invert",
        help: None,
        kind: ParamKind::Bool,
        group: None,
    },
];
rvs_core::impl_params_via_serde!(UniqueToneConfig, SCHEMA);

impl UniqueToneConfig {
    /// `load_config`: enabled, color, blend, blendavg, invert (blend wins over blendavg).
    pub fn from_legacy(data: &[u8]) -> (Self, bool) {
        let mut p = Payload::new(data);
        let enabled = p.i32().is_none_or(|v| v != 0);
        let mut c = Self::default();
        if let Some(v) = p.i32() {
            c.color = rgb_from_legacy(v);
        }
        let blend = p.i32().unwrap_or(0);
        let blend_avg = p.i32().unwrap_or(0);
        c.blend_mode = if blend != 0 {
            ToneBlend::Additive
        } else if blend_avg != 0 {
            ToneBlend::FiftyFifty
        } else {
            ToneBlend::Replace
        };
        c.invert = p.i32().is_some_and(|v| v != 0);
        (c, enabled)
    }

    /// `RebuildTable`: `(i / 255.0) · channel`, truncated; one table per channel.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "values 0..=255"
    )]
    fn tables(&self) -> [[u8; 256]; 3] {
        let mut t = [[0u8; 256]; 3];
        for (row, ch) in t.iter_mut().zip([self.color.b, self.color.g, self.color.r]) {
            for (i, v) in row.iter_mut().enumerate() {
                *v = ((f64::from(u8::try_from(i).unwrap_or(0)) / 255.0) * f64::from(ch)) as u8;
            }
        }
        t
    }
}

#[derive(Debug)]
pub struct UniqueTone;

impl Effect for UniqueTone {
    type Config = UniqueToneConfig;
    type Frame = (BlendMode, bool);

    const INFO: EffectInfo = EffectInfo {
        key: "trans/unique-tone",
        group: Group::Trans,
        name: "Unique Tone",
        help: "Recolours the frame in one tone, by brightness.",
        legacy: Some(LegacyId::Builtin(38)),
        reference: rvs_core::Reference::Original("r_onetone.cpp"),
        can_have_children: false,
    };

    fn new(_: &UniqueToneConfig, _: &mut SetupCx<'_>) -> Self {
        UniqueTone
    }

    fn prepare(
        &mut self,
        c: &UniqueToneConfig,
        cx: &mut FrameCx<'_>,
    ) -> Prepared<(BlendMode, bool)> {
        if cx.preinit {
            return Prepared::Passthrough;
        }
        let mode = match c.blend_mode {
            ToneBlend::Replace => BlendMode::Replace,
            ToneBlend::Additive => BlendMode::Additive,
            ToneBlend::FiftyFifty => BlendMode::FiftyFifty,
        };
        Prepared::Render((mode, c.invert))
    }
}

impl Pixels<Cpu> for UniqueTone {
    type State = [[u8; 256]; 3];

    fn create_state(c: &UniqueToneConfig, _: &mut rvs_core::backend::CpuDevice) -> Self::State {
        c.tables()
    }

    fn reconfigure_state(
        state: &mut Self::State,
        c: &UniqueToneConfig,
        _: &mut rvs_core::backend::CpuDevice,
    ) {
        *state = c.tables();
    }

    fn render(
        t: &mut Self::State,
        &(mode, invert): &(BlendMode, bool),
        target: &mut CpuTarget<'_>,
    ) {
        for p in target.front_mut() {
            let v = p.0;
            let depth = (v & 0xff).max((v >> 8) & 0xff).max((v >> 16) & 0xff) as usize;
            let d = if invert { 255 - depth } else { depth };
            let tone =
                Px(u32::from(t[0][d]) | (u32::from(t[1][d]) << 8) | (u32::from(t[2][d]) << 16));
            *p = line_blend(mode, *p, tone);
        }
    }
}
