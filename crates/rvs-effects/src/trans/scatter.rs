//! Scatter (original `r_scat.cpp`): every pixel except the top and bottom
//! 4 rows takes a random neighbour within ±3 (offsets near a row's ends
//! reach into the neighbouring row, as in the original).
//!
//! Like Grain, the pixel stage has its own generator instead of the frame's
//! `rand()` stream (`wiki/legacy/deviations.md`).

#![expect(clippy::many_single_char_names, reason = "names as in the original")]

use rvs_core::frame::{FrameCx, LegacyRng, SetupCx};
use rvs_core::params::ParamSpec;
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared};
use serde::{Deserialize, Serialize};

use crate::codec::Payload;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ScatterConfig {}

const SCHEMA: &[ParamSpec] = &[];
rvs_core::impl_params_via_serde!(ScatterConfig, SCHEMA);

impl ScatterConfig {
    /// `load_config`: enabled.
    pub fn from_legacy(data: &[u8]) -> (Self, bool) {
        (
            ScatterConfig {},
            Payload::new(data).i32().is_none_or(|v| v != 0),
        )
    }
}

#[derive(Debug, Default)]
pub struct Scatter;

impl Effect for Scatter {
    type Config = ScatterConfig;
    type Frame = ();

    const INFO: EffectInfo = EffectInfo {
        key: "trans/scatter",
        group: Group::Trans,
        name: "Scatter",
        help: "Scatters pixels randomly.",
        legacy: Some(LegacyId::Builtin(16)),
        reference: rvs_core::Reference::Original("r_scat.cpp"),
        can_have_children: false,
    };

    fn new(_: &ScatterConfig, _: &mut SetupCx<'_>) -> Self {
        Scatter
    }

    fn prepare(&mut self, _: &ScatterConfig, cx: &mut FrameCx<'_>) -> Prepared<()> {
        if cx.preinit {
            Prepared::Passthrough
        } else {
            Prepared::Render(())
        }
    }
}

impl Pixels<Cpu> for Scatter {
    type State = LegacyRng;

    fn create_state(_: &ScatterConfig, _: &mut rvs_core::backend::CpuDevice) -> LegacyRng {
        LegacyRng::new(1)
    }

    #[expect(
        clippy::cast_sign_loss,
        clippy::cast_possible_wrap,
        reason = "frame offsets"
    )]
    fn render(rng: &mut LegacyRng, (): &(), t: &mut CpuTarget<'_>) {
        let (w, h) = (t.size.w as i32, t.size.h as i32);
        // Below 8 rows the original writes past the buffer; leave it.
        if h < 8 {
            return;
        }
        // `fudgetable`: x = i%8 − 4, y = (i/8)%8 − 4, negatives moved up by one.
        let fudge: [i32; 512] = std::array::from_fn(|i| {
            let i = i as i32;
            let (mut xp, mut yp) = (i % 8 - 4, (i / 8) % 8 - 4);
            if xp < 0 {
                xp += 1;
            }
            if yp < 0 {
                yp += 1;
            }
            w * yp + xp
        });
        let (src, dst) = t.src_dst();
        let edge = (w * 4) as usize;
        let n = src.len();
        dst[..edge].copy_from_slice(&src[..edge]);
        dst[n - edge..].copy_from_slice(&src[n - edge..]);
        for i in edge..n - edge {
            let f = fudge[(rng.next_u15() & 511) as usize];
            dst[i] = src[(i as i32 + f) as usize];
        }
        t.swap();
    }
}
