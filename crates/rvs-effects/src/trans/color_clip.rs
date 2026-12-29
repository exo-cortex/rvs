//! Color Clip (original `r_contrast.cpp`): pixels below, above or near a
//! colour are replaced by another colour (the top byte is kept).

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px, Rgb};
use serde::{Deserialize, Serialize};

use crate::codec::Payload;
use crate::render::clear_screen::rgb_from_legacy;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClipMode {
    Off,
    #[default]
    Below,
    Above,
    Near,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColorClipConfig {
    pub mode: ClipMode,
    pub color: Rgb,
    pub out_color: Rgb,
    /// For "Near": maximum distance.
    pub distance: i64,
}

impl Default for ColorClipConfig {
    fn default() -> Self {
        let c = Rgb {
            r: 32,
            g: 32,
            b: 32,
        };
        ColorClipConfig {
            mode: ClipMode::Below,
            color: c,
            out_color: c,
            distance: 10,
        }
    }
}

const SCHEMA: &[ParamSpec] = &[
    ParamSpec {
        key: "mode",
        label: "Mode",
        help: None,
        kind: ParamKind::Select {
            options: &["Off", "Below", "Above", "Near"],
        },
        group: None,
    },
    ParamSpec {
        key: "color",
        label: "Color",
        help: None,
        kind: ParamKind::Color,
        group: None,
    },
    ParamSpec {
        key: "out_color",
        label: "Out Color",
        help: None,
        kind: ParamKind::Color,
        group: None,
    },
    ParamSpec {
        key: "distance",
        label: "Distance",
        help: None,
        kind: ParamKind::Int { min: 0, max: 64 },
        group: None,
    },
];
rvs_core::impl_params_via_serde!(ColorClipConfig, SCHEMA);

impl ColorClipConfig {
    /// `load_config`: enabled (0 off, 1 below, 2 above, else near), colour,
    /// out colour (missing → same), distance.
    pub fn from_legacy(data: &[u8]) -> Self {
        let mut p = Payload::new(data);
        let mut c = Self::default();
        if let Some(v) = p.i32() {
            c.mode = match v {
                0 => ClipMode::Off,
                1 => ClipMode::Below,
                2 => ClipMode::Above,
                _ => ClipMode::Near,
            };
        }
        if let Some(v) = p.i32() {
            c.color = rgb_from_legacy(v);
            c.out_color = c.color;
        }
        if let Some(v) = p.i32() {
            c.out_color = rgb_from_legacy(v);
        }
        if let Some(v) = p.i32() {
            c.distance = i64::from(v);
        }
        c
    }
}

#[derive(Debug, Default)]
pub struct ColorClip;

impl Effect for ColorClip {
    type Config = ColorClipConfig;
    type Frame = (ClipMode, Px, Px, i64);

    const INFO: EffectInfo = EffectInfo {
        key: "trans/color-clip",
        group: Group::Trans,
        name: "Color Clip",
        help: "Replaces colours below, above or near a colour.",
        legacy: Some(LegacyId::Builtin(12)),
        reference: rvs_core::Reference::Original("r_contrast.cpp"),
        can_have_children: false,
    };

    fn new(_: &ColorClipConfig, _: &mut SetupCx<'_>) -> Self {
        ColorClip
    }

    fn prepare(&mut self, c: &ColorClipConfig, cx: &mut FrameCx<'_>) -> Prepared<Self::Frame> {
        if cx.preinit || c.mode == ClipMode::Off {
            return Prepared::Passthrough;
        }
        Prepared::Render((c.mode, Px::from(c.color), Px::from(c.out_color), c.distance))
    }
}

impl Pixels<Cpu> for ColorClip {
    type State = ();
    fn create_state(_: &ColorClipConfig, _: &mut rvs_core::backend::CpuDevice) {}
    fn render(
        (): &mut (),
        &(mode, clip, out, dist): &(ClipMode, Px, Px, i64),
        t: &mut CpuTarget<'_>,
    ) {
        let ch = |p: Px, s: u32| i64::from((p.0 >> s) & 0xff);
        let l = (dist * 2) * (dist * 2);
        for p in t.front_mut() {
            let hit = match mode {
                ClipMode::Off => false,
                ClipMode::Below => [0, 8, 16].iter().all(|&s| ch(*p, s) <= ch(clip, s)),
                ClipMode::Above => [0, 8, 16].iter().all(|&s| ch(*p, s) >= ch(clip, s)),
                ClipMode::Near => {
                    [0, 8, 16]
                        .iter()
                        .map(|&s| (ch(*p, s) - ch(clip, s)).pow(2))
                        .sum::<i64>()
                        <= l
                }
            };
            if hit {
                *p = Px((p.0 & 0xff00_0000) | out.0);
            }
        }
    }
}
