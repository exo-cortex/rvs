//! Add Borders (APE "Virtual Effect: Addborders", no 2.81 source): paints a
//! border of `size` % of the frame (at least 1 px) in a colour.
//!
//! Reference: vis_avs `e_addborders.cpp` (`dev`). Like vis_avs it also
//! draws on preinit frames.

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px, Rgb};
use serde::{Deserialize, Serialize};

use crate::codec::Payload;
use crate::render::clear_screen::rgb_from_legacy;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AddBordersConfig {
    pub color: Rgb,
    /// Percent of width/height, 1..=50.
    pub size: i64,
}

impl Default for AddBordersConfig {
    fn default() -> Self {
        AddBordersConfig {
            color: Rgb { r: 0, g: 0, b: 0 },
            size: 1,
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
        key: "size",
        label: "Size",
        help: None,
        kind: ParamKind::Int { min: 1, max: 50 },
        group: None,
    },
];
rvs_core::impl_params_via_serde!(AddBordersConfig, SCHEMA);

impl AddBordersConfig {
    /// `load_legacy`: enabled (missing → off), colour, size.
    pub fn from_legacy(data: &[u8]) -> (Self, bool) {
        let mut p = Payload::new(data);
        let enabled = p.i32().is_some_and(|v| v != 0);
        let color = p.i32().map_or(Rgb { r: 0, g: 0, b: 0 }, rgb_from_legacy);
        let size = p.i32().map_or(1, i64::from);
        (AddBordersConfig { color, size }, enabled)
    }
}

#[derive(Debug, Default)]
pub struct AddBorders;

impl Effect for AddBorders {
    type Config = AddBordersConfig;
    type Frame = (Px, i64);

    const INFO: EffectInfo = EffectInfo {
        key: "render/add-borders",
        group: Group::Render,
        name: "Add Borders",
        help: "Paints a border around the frame.",
        legacy: Some(LegacyId::Ape("Virtual Effect: Addborders")),
        reference: rvs_core::Reference::VisAvs("e_addborders.cpp"),
        can_have_children: false,
    };

    fn new(_: &AddBordersConfig, _: &mut SetupCx<'_>) -> Self {
        AddBorders
    }

    fn prepare(&mut self, c: &AddBordersConfig, _: &mut FrameCx<'_>) -> Prepared<(Px, i64)> {
        Prepared::Render((Px::from(c.color), c.size))
    }
}

impl Pixels<Cpu> for AddBorders {
    type State = ();
    fn create_state(_: &AddBordersConfig, _: &mut rvs_core::backend::CpuDevice) {}
    fn render((): &mut (), &(color, size): &(Px, i64), t: &mut CpuTarget<'_>) {
        let (w, h) = (t.size.w as usize, t.size.h as usize);
        let px = |n: usize| {
            usize::try_from(i64::try_from(n).unwrap_or(0) * size / 100)
                .unwrap_or(0)
                .max(1)
        };
        // Beyond half the frame the original writes outside it; clamp.
        let (bh, bw) = (px(h).min(h), px(w).min(w));
        let fb = t.front_mut();
        for y in (0..bh).chain(h - bh..h) {
            fb[y * w..(y + 1) * w].fill(color);
        }
        for row in fb.chunks_mut(w) {
            row[..bw].fill(color);
            row[w - bw..].fill(color);
        }
    }
}
