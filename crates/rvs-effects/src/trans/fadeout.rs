//! Fadeout (original `r_fadeout.cpp`, vis_avs `e_fadeout.cpp`): moves every
//! colour byte a fixed step toward a target colour each frame.

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px, Rgb};
use serde::{Deserialize, Serialize};

use crate::codec::Payload;
use crate::render::clear_screen::rgb_from_legacy;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FadeoutConfig {
    pub fadelen: i64,
    pub color: Rgb,
}

impl Default for FadeoutConfig {
    fn default() -> Self {
        FadeoutConfig {
            fadelen: 16,
            color: Rgb::default(),
        }
    }
}

const SCHEMA: &[ParamSpec] = &[
    ParamSpec {
        key: "fadelen",
        label: "Fade Velocity",
        help: None,
        kind: ParamKind::Int { min: 0, max: 92 },
        group: None,
    },
    ParamSpec {
        key: "color",
        label: "Fade to Color",
        help: None,
        kind: ParamKind::Color,
        group: None,
    },
];
rvs_core::impl_params_via_serde!(FadeoutConfig, SCHEMA);

impl FadeoutConfig {
    pub fn from_legacy(data: &[u8]) -> Self {
        let mut p = Payload::new(data);
        let mut c = Self::default();
        if let Some(v) = p.i32() {
            c.fadelen = i64::from(v);
        }
        if let Some(v) = p.i32() {
            c.color = rgb_from_legacy(v);
        }
        c
    }

    /// `maketab`: per channel, step `fadelen` toward the target, snapping to
    /// it when closer than that. Index 0 is the low (blue) byte.
    fn table(&self) -> [[u8; 256]; 3] {
        let target = Px::from(self.color);
        let seek = [
            i64::from(target.b()),
            i64::from(target.g()),
            i64::from(target.r()),
        ];
        let mut t = [[0u8; 256]; 3];
        for (c, row) in t.iter_mut().enumerate() {
            for (x, v) in (0i64..).zip(row.iter_mut()) {
                let y = if x <= seek[c] - self.fadelen {
                    x + self.fadelen
                } else if x >= seek[c] + self.fadelen {
                    x - self.fadelen
                } else {
                    seek[c]
                };
                *v = u8::try_from(y.clamp(0, 255)).unwrap_or(0);
            }
        }
        t
    }
}

#[derive(Debug)]
pub struct Fadeout;

impl Effect for Fadeout {
    type Config = FadeoutConfig;
    type Frame = ();

    const INFO: EffectInfo = EffectInfo {
        key: "trans/fadeout",
        group: Group::Trans,
        name: "Fadeout",
        help: "Fades the whole frame toward a colour, a fixed amount per frame.",
        legacy: Some(LegacyId::Builtin(3)),
        reference: rvs_core::Reference::Original("r_fadeout.cpp"),
        can_have_children: false,
    };

    fn new(_: &FadeoutConfig, _: &mut SetupCx<'_>) -> Self {
        Fadeout
    }

    fn prepare(&mut self, c: &FadeoutConfig, cx: &mut FrameCx<'_>) -> Prepared<()> {
        if cx.preinit || c.fadelen == 0 {
            Prepared::Passthrough
        } else {
            Prepared::Render(())
        }
    }
}

impl Pixels<Cpu> for Fadeout {
    /// The lookup table (3 × 256), rebuilt when the config changes.
    type State = [[u8; 256]; 3];

    fn create_state(c: &FadeoutConfig, _: &mut rvs_core::backend::CpuDevice) -> Self::State {
        c.table()
    }

    fn reconfigure_state(
        state: &mut Self::State,
        c: &FadeoutConfig,
        _: &mut rvs_core::backend::CpuDevice,
    ) {
        *state = c.table();
    }

    /// `r_fadeout.cpp`: the table on the three colour bytes. (For a black
    /// target the original runs an MMX saturating subtract instead, which
    /// gives the same colour bytes and also fades the unused top byte.)
    fn render(table: &mut Self::State, (): &(), target: &mut CpuTarget<'_>) {
        for p in target.front_mut() {
            let v = p.0;
            let b = u32::from(table[0][(v & 0xff) as usize]);
            let g = u32::from(table[1][((v >> 8) & 0xff) as usize]);
            let r = u32::from(table[2][((v >> 16) & 0xff) as usize]);
            *p = Px((v & 0xff00_0000) | (r << 16) | (g << 8) | b);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_toward_the_target_and_snaps() {
        let t = FadeoutConfig {
            fadelen: 10,
            color: Rgb { r: 0, g: 100, b: 0 },
        }
        .table();
        assert_eq!((t[0][5], t[0][200]), (0, 190)); // blue → 0
        assert_eq!((t[1][50], t[1][95], t[1][150]), (60, 100, 140)); // green → 100
    }
}
