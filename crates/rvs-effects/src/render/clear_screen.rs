//! Clear Screen (original `r_clear.cpp`, vis_avs `e_clearscreen.cpp`):
//! fills the frame with one colour, optionally blended.

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamPath, ParamSpec};
use rvs_core::{
    BlendMode, Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px, Rgb,
};
use serde::{Deserialize, Serialize};

use crate::blend::line_blend;
use crate::codec::Payload;

/// vis_avs' option names; "Default" uses the line blend mode (Set Render Mode).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClearBlend {
    #[default]
    Replace,
    Additive,
    #[serde(rename = "50/50")]
    FiftyFifty,
    Default,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClearScreenConfig {
    pub color: Rgb,
    pub blend_mode: ClearBlend,
    pub only_first: bool,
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
        key: "blend_mode",
        label: "Blend Mode",
        help: None,
        kind: ParamKind::Select {
            options: &["Replace", "Additive", "50/50", "Default"],
        },
        group: None,
    },
    ParamSpec {
        key: "only_first",
        label: "Only First",
        help: Some("Clear only the first frame."),
        kind: ParamKind::Bool,
        group: None,
    },
];
rvs_core::impl_params_via_serde!(ClearScreenConfig, SCHEMA);

/// Legacy colour ints are pixel values: blue in the low byte.
pub(crate) fn rgb_from_legacy(c: i32) -> Rgb {
    let p = Px(c.cast_unsigned());
    Rgb {
        r: p.r(),
        g: p.g(),
        b: p.b(),
    }
}

impl ClearScreenConfig {
    /// `load_config` (`r_clear.cpp:82`): enabled, color, blend, blendavg,
    /// onlyfirst. The original checks `blend` (2 = default, else additive)
    /// before `blendavg`; vis_avs gives 50/50 priority.
    pub fn from_legacy(data: &[u8]) -> (Self, bool) {
        let mut p = Payload::new(data);
        let enabled = p.i32().is_none_or(|v| v != 0);
        let color = p.i32().map(rgb_from_legacy).unwrap_or_default();
        let blend = p.i32().unwrap_or(0);
        let blend_avg = p.i32().unwrap_or(0);
        let blend_mode = match (blend, blend_avg) {
            (2, _) => ClearBlend::Default,
            (b, _) if b != 0 => ClearBlend::Additive,
            (_, a) if a != 0 => ClearBlend::FiftyFifty,
            _ => ClearBlend::Replace,
        };
        let only_first = p.i32().is_some_and(|v| v != 0);
        (
            ClearScreenConfig {
                color,
                blend_mode,
                only_first,
            },
            enabled,
        )
    }
}

#[derive(Debug, Default)]
pub struct ClearScreen {
    frames: u64,
}

#[derive(Debug, Clone, Copy)]
pub struct ClearFrame {
    color: Px,
    mode: BlendMode,
}

impl Effect for ClearScreen {
    type Config = ClearScreenConfig;
    type Frame = ClearFrame;

    const INFO: EffectInfo = EffectInfo {
        key: "render/clear-screen",
        group: Group::Render,
        name: "Clear Screen",
        help: "Fills the frame with a colour.",
        legacy: Some(LegacyId::Builtin(25)),
        reference: rvs_core::Reference::Original("r_clear.cpp"),
        can_have_children: false,
    };

    fn new(_: &ClearScreenConfig, _: &mut SetupCx<'_>) -> Self {
        ClearScreen::default()
    }

    fn reconfigure(&mut self, _: &ClearScreenConfig, changed: &ParamPath, _: &mut SetupCx<'_>) {
        if *changed == ParamPath::key("only_first") {
            self.frames = 0;
        }
    }

    /// `r_clear.cpp:110`: "only first" before the pre-init check; only
    /// rendered frames count.
    fn prepare(&mut self, c: &ClearScreenConfig, cx: &mut FrameCx<'_>) -> Prepared<ClearFrame> {
        if (c.only_first && self.frames > 0) || cx.preinit {
            return Prepared::Passthrough;
        }
        self.frames += 1;
        let mode = match c.blend_mode {
            ClearBlend::Replace => BlendMode::Replace,
            ClearBlend::Additive => BlendMode::Additive,
            ClearBlend::FiftyFifty => BlendMode::FiftyFifty,
            ClearBlend::Default => cx.render.line_blend,
        };
        Prepared::Render(ClearFrame {
            color: c.color.into(),
            mode,
        })
    }
}

impl Pixels<Cpu> for ClearScreen {
    type State = ();
    fn create_state(_: &ClearScreenConfig, _: &mut rvs_core::backend::CpuDevice) {}
    fn render((): &mut (), f: &ClearFrame, t: &mut CpuTarget<'_>) {
        let fb = t.front_mut();
        match f.mode {
            BlendMode::Replace => fb.fill(f.color),
            mode => fb
                .iter_mut()
                .for_each(|p| *p = line_blend(mode, *p, f.color)),
        }
    }
}
