//! Water (original `r_water.cpp`): a ripple simulation. Per colour channel,
//! the sum of the neighbours (halved, except at corners) minus the previous
//! frame, clamped to 0..=255; out of place (back buffer + swap). Afterwards
//! the input frame becomes the "previous frame".
//!
//! ```text
//!   corners: 2 neighbours        edges: 3 neighbours / 2        interior: 4 / 2
//! ```
//!
//! The unused top byte comes out 0. The original's interior runs in MMX
//! **(verify: assumed identical)**.

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px};
use serde::{Deserialize, Serialize};

/// Water has no settings besides the node's enabled flag.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WaterConfig {}
rvs_core::impl_params_via_serde!(WaterConfig, &[]);

impl WaterConfig {
    pub fn from_legacy(data: &[u8]) -> (Self, bool) {
        (
            WaterConfig {},
            crate::codec::Payload::new(data)
                .i32()
                .is_none_or(|v| v != 0),
        )
    }
}

#[derive(Debug)]
pub struct Water;

impl Effect for Water {
    type Config = WaterConfig;
    type Frame = ();

    const INFO: EffectInfo = EffectInfo {
        key: "trans/water",
        group: Group::Trans,
        name: "Water",
        help: "Ripples the frame like water.",
        legacy: Some(LegacyId::Builtin(20)),
        reference: rvs_core::Reference::Original("r_water.cpp"),
        can_have_children: false,
    };

    fn new(_: &WaterConfig, _: &mut SetupCx<'_>) -> Self {
        Water
    }

    fn prepare(&mut self, _: &WaterConfig, cx: &mut FrameCx<'_>) -> Prepared<()> {
        if cx.preinit {
            Prepared::Passthrough
        } else {
            Prepared::Render(())
        }
    }
}

impl Pixels<Cpu> for Water {
    /// `lastframe`, black when first used or after a resize.
    type State = Vec<Px>;

    fn create_state(_: &WaterConfig, _: &mut rvs_core::backend::CpuDevice) -> Vec<Px> {
        Vec::new()
    }

    fn render(last: &mut Vec<Px>, (): &(), target: &mut CpuTarget<'_>) {
        let (w, h) = (target.size.w as usize, target.size.h as usize);
        if last.len() != w * h {
            *last = vec![Px::BLACK; w * h];
        }
        // The original reads outside the frame below 2×2; do nothing instead.
        if w < 2 || h < 2 {
            return;
        }
        let (src, dst) = target.src_dst();
        water(src, last, dst, w, h);
        last.copy_from_slice(src);
        target.swap();
    }
}

fn water(src: &[Px], last: &[Px], dst: &mut [Px], w: usize, h: usize) {
    let ch = |p: Px, c: u32| i32::try_from((p.0 >> (8 * c)) & 0xff).unwrap_or(0);
    for y in 0..h {
        for x in 0..w {
            let mut taps = [None; 4];
            if x > 0 {
                taps[0] = Some(src[y * w + x - 1]);
            }
            if x + 1 < w {
                taps[1] = Some(src[y * w + x + 1]);
            }
            if y > 0 {
                taps[2] = Some(src[(y - 1) * w + x]);
            }
            if y + 1 < h {
                taps[3] = Some(src[(y + 1) * w + x]);
            }
            let corner = (x == 0 || x == w - 1) && (y == 0 || y == h - 1);
            let mut out = 0u32;
            for c in 0..3 {
                let sum: i32 = taps.iter().flatten().map(|&p| ch(p, c)).sum();
                let v = if corner { sum } else { sum / 2 } - ch(last[y * w + x], c);
                out |= v.clamp(0, 255).cast_unsigned() << (8 * c);
            }
            dst[y * w + x] = Px(out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ripple_rule() {
        // 3×3, a single bright pixel in the middle, nothing before.
        let mut src = vec![Px(0); 9];
        src[4] = Px(0x0064_6464); // 100
        let last = vec![Px(0); 9];
        let mut dst = vec![Px(0); 9];
        water(&src, &last, &mut dst, 3, 3);
        // Edge-middle pixels have the centre as one of 3 neighbours: 100 / 2.
        assert_eq!(dst[1].0, 0x0032_3232);
        // The centre's neighbours are dark; corners only see edges.
        assert_eq!((dst[4].0, dst[0].0), (0, 0));
        // The previous frame is subtracted.
        let last = vec![Px(0x0010_1010); 9];
        water(&src, &last, &mut dst, 3, 3);
        assert_eq!(dst[1].0, 0x0022_2222);
    }
}
