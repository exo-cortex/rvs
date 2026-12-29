//! Fast Brightness (original `r_fastbright.cpp`, MMX path): doubles every byte
//! with saturation, or halves it. Two pixels at a time, so with an odd pixel
//! count the last one is left alone.

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px};
use serde::{Deserialize, Serialize};

use crate::codec::Payload;

/// vis_avs' option names.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Multiply {
    #[default]
    #[serde(rename = "2")]
    Double,
    #[serde(rename = "0.5")]
    Halve,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FastBrightnessConfig {
    pub multiply: Multiply,
}

const SCHEMA: &[ParamSpec] = &[ParamSpec {
    key: "multiply",
    label: "Multiply",
    help: None,
    kind: ParamKind::Select {
        options: &["2", "0.5"],
    },
    group: None,
}];
rvs_core::impl_params_via_serde!(FastBrightnessConfig, SCHEMA);

impl FastBrightnessConfig {
    /// `dir`: 0 doubles, 1 halves, anything else does nothing (→ disabled).
    pub fn from_legacy(data: &[u8]) -> (Self, bool) {
        match Payload::new(data).i32().unwrap_or(0) {
            0 => (
                FastBrightnessConfig {
                    multiply: Multiply::Double,
                },
                true,
            ),
            1 => (
                FastBrightnessConfig {
                    multiply: Multiply::Halve,
                },
                true,
            ),
            _ => (FastBrightnessConfig::default(), false),
        }
    }
}

#[derive(Debug)]
pub struct FastBrightness;

impl Effect for FastBrightness {
    type Config = FastBrightnessConfig;
    type Frame = Multiply;

    const INFO: EffectInfo = EffectInfo {
        key: "trans/fast-brightness",
        group: Group::Trans,
        name: "Fast Brightness",
        help: "Doubles or halves the brightness.",
        legacy: Some(LegacyId::Builtin(44)),
        reference: rvs_core::Reference::Original("r_fastbright.cpp"),
        can_have_children: false,
    };

    fn new(_: &FastBrightnessConfig, _: &mut SetupCx<'_>) -> Self {
        FastBrightness
    }

    fn prepare(&mut self, c: &FastBrightnessConfig, cx: &mut FrameCx<'_>) -> Prepared<Multiply> {
        if cx.preinit {
            Prepared::Passthrough
        } else {
            Prepared::Render(c.multiply)
        }
    }
}

impl Pixels<Cpu> for FastBrightness {
    type State = ();
    fn create_state(_: &FastBrightnessConfig, _: &mut rvs_core::backend::CpuDevice) {}

    fn render((): &mut (), m: &Multiply, target: &mut CpuTarget<'_>) {
        let fb = target.front_mut();
        let n = fb.len() / 2 * 2;
        for p in &mut fb[..n] {
            *p = match m {
                // paddusb mm, mm: every byte doubled, saturating.
                Multiply::Double => Px((0..4).fold(0, |o, i| {
                    o | ((((p.0 >> (8 * i)) & 0xff) * 2).min(0xff) << (8 * i))
                })),
                // psrlq 1 + pand 0x7f7f7f7f: every byte halved.
                Multiply::Halve => Px((p.0 >> 1) & 0x7f7f_7f7f),
            };
        }
    }
}
