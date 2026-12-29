//! Grain (original `r_grain.cpp`): scales non-black pixels by random
//! amounts (new noise every frame, or a fixed per-pixel pattern).
//!
//! The random bytes come from the original's 491-byte table walked with
//! random jumps. The pixel stage keeps its own table and generator (it
//! can't share the frame's `rand()` stream), so the noise sequence differs
//! from the original (`wiki/legacy/deviations.md`).

#![expect(clippy::many_single_char_names, reason = "names as in the original")]

use rvs_core::frame::{FrameCx, LegacyRng, SetupCx};
use rvs_core::params::{ParamKind, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px};
use serde::{Deserialize, Serialize};

use crate::codec::Payload;
use crate::render::common::{SIMPLE_BLEND, SimpleBlend};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GrainConfig {
    pub blend_mode: SimpleBlend,
    /// 0..=100: share of pixels affected.
    pub amount: i64,
    /// Same pattern every frame.
    pub static_grain: bool,
}

impl Default for GrainConfig {
    fn default() -> Self {
        GrainConfig {
            blend_mode: SimpleBlend::Replace,
            amount: 100,
            static_grain: false,
        }
    }
}

const SCHEMA: &[ParamSpec] = &[
    SIMPLE_BLEND,
    ParamSpec {
        key: "amount",
        label: "Amount",
        help: None,
        kind: ParamKind::Int { min: 0, max: 100 },
        group: None,
    },
    ParamSpec {
        key: "static_grain",
        label: "Static Grain",
        help: None,
        kind: ParamKind::Bool,
        group: None,
    },
];
rvs_core::impl_params_via_serde!(GrainConfig, SCHEMA);

impl GrainConfig {
    /// `load_config`: enabled, blend, blendavg, smax, staticgrain.
    pub fn from_legacy(data: &[u8]) -> (Self, bool) {
        let mut p = Payload::new(data);
        let enabled = p.i32().is_none_or(|v| v != 0);
        let additive = p.i32().is_some_and(|v| v != 0);
        let average = p.i32().is_some_and(|v| v != 0);
        let amount = p.i32().map_or(100, i64::from);
        let static_grain = p.i32().is_some_and(|v| v != 0);
        (
            GrainConfig {
                blend_mode: SimpleBlend::from_flags(additive, average),
                amount,
                static_grain,
            },
            enabled,
        )
    }
}

#[derive(Debug, Default)]
pub struct Grain;

impl Effect for Grain {
    type Config = GrainConfig;
    type Frame = (i32, bool, SimpleBlend);

    const INFO: EffectInfo = EffectInfo {
        key: "trans/grain",
        group: Group::Trans,
        name: "Grain",
        help: "Adds random grain.",
        legacy: Some(LegacyId::Builtin(24)),
        reference: rvs_core::Reference::Original("r_grain.cpp"),
        can_have_children: false,
    };

    fn new(_: &GrainConfig, _: &mut SetupCx<'_>) -> Self {
        Grain
    }

    fn prepare(&mut self, c: &GrainConfig, cx: &mut FrameCx<'_>) -> Prepared<Self::Frame> {
        if cx.preinit {
            return Prepared::Passthrough;
        }
        let smax_sc = i32::try_from(c.amount * 255 / 100).unwrap_or(0);
        Prepared::Render((smax_sc, c.static_grain, c.blend_mode))
    }
}

/// The pixel stage's random state: `randtab`, its position, the static
/// pattern (`depthBuffer`) and a generator.
#[derive(Debug)]
pub struct GrainState {
    rng: LegacyRng,
    tab: [u8; 491],
    pos: usize,
    pattern: Vec<[u8; 2]>,
}

impl GrainState {
    fn rand(&mut self) -> usize {
        self.rng.next_u15() as usize
    }

    /// `fastrandbyte`.
    fn byte(&mut self) -> i32 {
        let r = self.tab[self.pos];
        self.pos += 1;
        if self.pos.is_multiple_of(16) {
            self.pos += self.rand() % 73;
        }
        if self.pos >= 491 {
            self.pos -= 491;
        }
        i32::from(r)
    }
}

/// Each channel times `s`, `>> 8`, in the original's int arithmetic
/// (the red product overflows for bright reds and wraps).
fn scaled(p: Px, s: i32) -> Px {
    let v = p.0.cast_signed();
    let mut c = 0;
    for mask in [0xff_0000, 0xff00, 0xff] {
        let r = ((v & mask).wrapping_mul(s) >> 8).min(mask);
        c |= r & mask;
    }
    Px(c.cast_unsigned())
}

impl Pixels<Cpu> for Grain {
    type State = GrainState;

    fn create_state(_: &GrainConfig, _: &mut rvs_core::backend::CpuDevice) -> GrainState {
        let mut rng = LegacyRng::new(1);
        let tab = std::array::from_fn(|_| (rng.next_u15() & 255) as u8);
        let pos = rng.next_u15() as usize % 491;
        GrainState {
            rng,
            tab,
            pos,
            pattern: Vec::new(),
        }
    }

    #[expect(clippy::cast_possible_truncation, reason = "values below 255")]
    fn render(
        st: &mut GrainState,
        &(smax_sc, static_grain, blend): &(i32, bool, SimpleBlend),
        t: &mut CpuTarget<'_>,
    ) {
        let fb = t.front_mut();
        if st.pattern.len() != fb.len() {
            st.pattern = (0..fb.len())
                .map(|_| [(st.rand() % 255) as u8, (st.rand() % 100) as u8])
                .collect();
        }
        st.pos += st.rand() % 300;
        if st.pos >= 491 {
            st.pos -= 491;
        }
        for i in 0..fb.len() {
            let p = fb[i];
            if p.0 == 0 {
                continue;
            }
            let c = if static_grain {
                let [s, q] = st.pattern[i];
                if i32::from(q) < smax_sc {
                    scaled(p, i32::from(s))
                } else {
                    Px(0)
                }
            } else if st.byte() < smax_sc {
                let s = st.byte();
                scaled(p, s)
            } else {
                Px(0)
            };
            fb[i] = blend.apply(p, c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn red_product_wraps_like_c() {
        // 0xff0000·255 overflows i32 (wraps, like C); the masked bits match
        // the true product.
        assert_eq!(scaled(Px(0x00ff_0000), 255).0, 0x00fe_0000);
        assert_eq!(scaled(Px(0x0000_8080), 128).0, 0x0000_4040);
    }
}
