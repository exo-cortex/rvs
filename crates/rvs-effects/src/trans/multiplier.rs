//! Multiplier (APE "Multiplier", no 2.81 source): multiplies every channel
//! by 8, 4, 2, ½, ¼ or ⅛ (saturating), or "infinite root" (everything but
//! white turns black) / "infinite square" (everything but black turns white).
//!
//! Reference: vis_avs `e_multiplier.cpp` (`dev`).

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Factor {
    #[serde(rename = "Infinite Root")]
    InfiniteRoot,
    #[serde(rename = "8")]
    X8,
    #[serde(rename = "4")]
    X4,
    #[default]
    #[serde(rename = "2")]
    X2,
    #[serde(rename = "0.5")]
    Half,
    #[serde(rename = "0.25")]
    Quarter,
    #[serde(rename = "0.125")]
    Eighth,
    #[serde(rename = "Infinite Square")]
    InfiniteSquare,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MultiplierConfig {
    pub multiply: Factor,
}

const SCHEMA: &[ParamSpec] = &[ParamSpec {
    key: "multiply",
    label: "Multiply",
    help: None,
    kind: ParamKind::Select {
        options: &[
            "Infinite Root",
            "8",
            "4",
            "2",
            "0.5",
            "0.25",
            "0.125",
            "Infinite Square",
        ],
    },
    group: None,
}];
rvs_core::impl_params_via_serde!(MultiplierConfig, SCHEMA);

impl MultiplierConfig {
    /// `load_legacy`: the mode, only if the payload is exactly 4 bytes (else ×2).
    pub fn from_legacy(data: &[u8]) -> Self {
        let mode = <[u8; 4]>::try_from(data).map_or(3, i32::from_le_bytes);
        let multiply = match mode {
            0 => Factor::InfiniteRoot,
            1 => Factor::X8,
            2 => Factor::X4,
            4 => Factor::Half,
            5 => Factor::Quarter,
            6 => Factor::Eighth,
            7 => Factor::InfiniteSquare,
            _ => Factor::X2,
        };
        MultiplierConfig { multiply }
    }
}

#[derive(Debug, Default)]
pub struct Multiplier;

impl Effect for Multiplier {
    type Config = MultiplierConfig;
    type Frame = Factor;

    const INFO: EffectInfo = EffectInfo {
        key: "trans/multiplier",
        group: Group::Trans,
        name: "Multiplier",
        help: "Multiplies the brightness.",
        legacy: Some(LegacyId::Ape("Multiplier")),
        reference: rvs_core::Reference::VisAvs("e_multiplier.cpp"),
        can_have_children: false,
    };

    fn new(_: &MultiplierConfig, _: &mut SetupCx<'_>) -> Self {
        Multiplier
    }

    fn prepare(&mut self, c: &MultiplierConfig, cx: &mut FrameCx<'_>) -> Prepared<Factor> {
        if cx.preinit {
            Prepared::Passthrough
        } else {
            Prepared::Render(c.multiply)
        }
    }
}

impl Pixels<Cpu> for Multiplier {
    type State = ();
    fn create_state(_: &MultiplierConfig, _: &mut rvs_core::backend::CpuDevice) {}
    fn render((): &mut (), f: &Factor, t: &mut CpuTarget<'_>) {
        let each = |op: &dyn Fn(u32) -> u32, fb: &mut [Px]| {
            for p in fb {
                let ch = |s: u32| op((p.0 >> s) & 0xff).min(255) << s;
                p.0 = ch(0) | ch(8) | ch(16);
            }
        };
        let fb = t.front_mut();
        match f {
            Factor::InfiniteRoot => fb
                .iter_mut()
                .filter(|p| p.0 & 0xff_ffff != 0xff_ffff)
                .for_each(|p| p.0 = 0),
            Factor::InfiniteSquare => fb
                .iter_mut()
                .filter(|p| p.0 & 0xff_ffff != 0)
                .for_each(|p| p.0 = 0xff_ffff),
            Factor::X8 => each(&|v| v * 8, fb),
            Factor::X4 => each(&|v| v * 4, fb),
            Factor::X2 => each(&|v| v * 2, fb),
            Factor::Half => each(&|v| v >> 1, fb),
            Factor::Quarter => each(&|v| v >> 2, fb),
            Factor::Eighth => each(&|v| v >> 3, fb),
        }
    }
}
