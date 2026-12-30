//! Color Reduction (APE "Color Reduction", no 2.81 source): keeps only the
//! top bits of each channel (2 to 256 levels).
//!
//! Reference: vis_avs `e_colorreduction.cpp` (`dev`).

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColorReductionConfig {
    /// 0..=7: 2, 4, 8, …, 256 levels per channel.
    pub levels: i64,
}

impl Default for ColorReductionConfig {
    fn default() -> Self {
        ColorReductionConfig { levels: 6 }
    }
}

const SCHEMA: &[ParamSpec] = &[ParamSpec {
    key: "levels",
    label: "Levels (2^(n+1))",
    help: None,
    kind: ParamKind::Int { min: 0, max: 7 },
    group: None,
}];
rvs_core::impl_params_via_serde!(ColorReductionConfig, SCHEMA);

impl ColorReductionConfig {
    /// `load_legacy`: a 260-byte (unused) path, then levels + 1 (missing → 256 levels).
    pub fn from_legacy(data: &[u8]) -> Self {
        let levels = data
            .get(260..264)
            .and_then(|b| <[u8; 4]>::try_from(b).ok())
            .map_or(7, |b| i64::from(i32::from_le_bytes(b)) - 1);
        ColorReductionConfig { levels }
    }
}

#[derive(Debug, Default)]
pub struct ColorReduction;

impl Effect for ColorReduction {
    type Config = ColorReductionConfig;
    /// The AND mask (top byte kept).
    type Frame = u32;

    const INFO: EffectInfo = EffectInfo {
        key: "trans/color-reduction",
        group: Group::Trans,
        name: "Color Reduction",
        help: "Reduces the number of colour levels.",
        legacy: Some(LegacyId::Ape("Color Reduction")),
        reference: rvs_core::Reference::VisAvs("e_colorreduction.cpp"),
        can_have_children: false,
    };

    fn new(_: &ColorReductionConfig, _: &mut SetupCx<'_>) -> Self {
        ColorReduction
    }

    fn prepare(&mut self, c: &ColorReductionConfig, cx: &mut FrameCx<'_>) -> Prepared<u32> {
        if cx.preinit {
            return Prepared::Passthrough;
        }
        // `bake_mask`: (0xff << (7 − levels)) & 0xff in every channel.
        let shift = u32::try_from(7 - c.levels).unwrap_or(0).min(31);
        let m = (0xffu32 << shift) & 0xff;
        Prepared::Render(m | m << 8 | m << 16 | 0xff00_0000)
    }
}

impl Pixels<Cpu> for ColorReduction {
    type State = ();
    fn create_state(_: &ColorReductionConfig, _: &mut rvs_core::backend::CpuDevice) {}
    fn render((): &mut (), mask: &u32, t: &mut CpuTarget<'_>) {
        for p in t.front_mut() {
            p.0 &= mask;
        }
    }
}
