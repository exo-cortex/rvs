//! Framerate Limiter (APE "VFX FRAMERATE LIMITER", no 2.81 source): in AVS
//! it slept to cap the frame rate. In rvs the player sets the frame rate,
//! so this is a deliberate no-op; the limit is kept so presets round-trip
//! (Lukas, 2026-12-30; `wiki/legacy/deviations.md`).
//!
//! Reference: vis_avs `e_frameratelimiter.cpp` (`dev`) for the settings.

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared};
use serde::{Deserialize, Serialize};

use crate::codec::Payload;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FramerateLimiterConfig {
    /// Frames per second (not applied in rvs).
    pub limit: i64,
}

impl Default for FramerateLimiterConfig {
    fn default() -> Self {
        FramerateLimiterConfig { limit: 30 }
    }
}

const SCHEMA: &[ParamSpec] = &[ParamSpec {
    key: "limit",
    label: "FPS Limit (not applied)",
    help: None,
    kind: ParamKind::Int { min: 1, max: 120 },
    group: None,
}];
rvs_core::impl_params_via_serde!(FramerateLimiterConfig, SCHEMA);

impl FramerateLimiterConfig {
    /// `load_legacy`: enabled (missing → on), limit (missing → 30).
    pub fn from_legacy(data: &[u8]) -> (Self, bool) {
        let mut p = Payload::new(data);
        let enabled = p.i32().is_none_or(|v| v != 0);
        (
            FramerateLimiterConfig {
                limit: p.i32().map_or(30, i64::from),
            },
            enabled,
        )
    }
}

#[derive(Debug, Default)]
pub struct FramerateLimiter;

impl Effect for FramerateLimiter {
    type Config = FramerateLimiterConfig;
    type Frame = ();

    const INFO: EffectInfo = EffectInfo {
        key: "misc/framerate-limiter",
        group: Group::Misc,
        name: "Framerate Limiter",
        help: "Capped the frame rate in AVS; does nothing in rvs (the player sets the rate).",
        legacy: Some(LegacyId::Ape("VFX FRAMERATE LIMITER")),
        reference: rvs_core::Reference::VisAvs("e_frameratelimiter.cpp"),
        can_have_children: false,
    };

    fn new(_: &FramerateLimiterConfig, _: &mut SetupCx<'_>) -> Self {
        FramerateLimiter
    }

    fn prepare(&mut self, _: &FramerateLimiterConfig, _: &mut FrameCx<'_>) -> Prepared<()> {
        Prepared::Passthrough
    }
}

impl Pixels<Cpu> for FramerateLimiter {
    type State = ();
    fn create_state(_: &FramerateLimiterConfig, _: &mut rvs_core::backend::CpuDevice) {}
    fn render((): &mut (), (): &(), _: &mut CpuTarget<'_>) {}
}
