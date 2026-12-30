//! Normalise (APE "Trans: Normalise", no 2.81 source): stretches the
//! frame's brightness range (lowest channel minimum to highest channel
//! maximum) to 0..255; nothing happens if it already spans it.
//!
//! Reference: vis_avs `e_normalise.cpp` (`dev`).

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::ParamSpec;
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px};
use serde::{Deserialize, Serialize};

use crate::codec::Payload;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NormaliseConfig {}

const SCHEMA: &[ParamSpec] = &[];
rvs_core::impl_params_via_serde!(NormaliseConfig, SCHEMA);

impl NormaliseConfig {
    /// `load_legacy`: enabled (missing → off).
    pub fn from_legacy(data: &[u8]) -> (Self, bool) {
        (
            NormaliseConfig {},
            Payload::new(data).i32().is_some_and(|v| v != 0),
        )
    }
}

#[derive(Debug, Default)]
pub struct Normalise;

impl Effect for Normalise {
    type Config = NormaliseConfig;
    type Frame = ();

    const INFO: EffectInfo = EffectInfo {
        key: "trans/normalise",
        group: Group::Trans,
        name: "Normalise",
        help: "Stretches the brightness range to full.",
        legacy: Some(LegacyId::Ape("Trans: Normalise")),
        reference: rvs_core::Reference::VisAvs("e_normalise.cpp"),
        can_have_children: false,
    };

    fn new(_: &NormaliseConfig, _: &mut SetupCx<'_>) -> Self {
        Normalise
    }

    fn prepare(&mut self, _: &NormaliseConfig, cx: &mut FrameCx<'_>) -> Prepared<()> {
        if cx.preinit {
            Prepared::Passthrough
        } else {
            Prepared::Render(())
        }
    }
}

impl Pixels<Cpu> for Normalise {
    type State = ();
    fn create_state(_: &NormaliseConfig, _: &mut rvs_core::backend::CpuDevice) {}

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "the reference's float table"
    )]
    fn render((): &mut (), (): &(), t: &mut CpuTarget<'_>) {
        let fb = t.front_mut();
        let (mut lo, mut hi) = (255u32, 0u32);
        for p in fb.iter() {
            let (r, g, b) = ((p.0 >> 16) & 0xff, (p.0 >> 8) & 0xff, p.0 & 0xff);
            hi = hi.max(r.max(g).max(b));
            lo = lo.min(r.min(g).min(b));
            if hi == 255 && lo == 0 {
                return;
            }
        }
        // `make_scale_table`: (i − lo) · 255 / (hi − lo) through a float.
        let mut table = [0u32; 256];
        if hi > lo {
            let diff = 255.0f32 / (hi - lo) as f32;
            for (j, i) in (lo..=hi).enumerate() {
                table[i as usize] = (j as f32 * diff) as u32;
            }
        }
        for p in fb {
            let ch = |s: u32| table[((p.0 >> s) & 0xff) as usize] << s;
            *p = Px(ch(0) | ch(8) | ch(16));
        }
    }
}
