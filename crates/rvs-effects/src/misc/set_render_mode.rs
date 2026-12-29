//! Set Render Mode (`vis_avs/avs/vis_avs/e_setrendermode.cpp`): sets the
//! blend mode and line width that later line-drawing effects use.
//!
//! Legacy keeps this in the global `g_line_blend_mode`; rvs writes
//! [`RenderState`] in chain order, and every Effect List resets it to
//! [`RenderState::ZERO`] for its children and restores it afterwards.

use rvs_core::frame::{FrameCx, RenderState, SetupCx};
use rvs_core::params::{ParamKind, ParamSpec};
use rvs_core::{BlendMode, Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared};
use serde::{Deserialize, Serialize};

use crate::codec::Payload;

/// `blend_modes` (`vis_avs/avs/vis_avs/effect_common.cpp:62`), in legacy
/// index order; names are vis_avs' JSON option names.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LineBlend {
    #[default]
    Replace,
    Additive,
    Maximum,
    #[serde(rename = "50/50")]
    FiftyFifty,
    #[serde(rename = "Subtractive 1")]
    Subtractive1,
    #[serde(rename = "Subtractive 2")]
    Subtractive2,
    Multiply,
    Adjustable,
    #[serde(rename = "XOR")]
    Xor,
    Minimum,
}

const BLEND_OPTIONS: &[&str] = &[
    "Replace",
    "Additive",
    "Maximum",
    "50/50",
    "Subtractive 1",
    "Subtractive 2",
    "Multiply",
    "Adjustable",
    "XOR",
    "Minimum",
];

impl LineBlend {
    /// Legacy index; out-of-range values fall back to Replace like
    /// `blend_default_1px` does.
    fn from_index(i: u32) -> Self {
        use LineBlend::{
            Additive, Adjustable, FiftyFifty, Maximum, Minimum, Multiply, Replace, Subtractive1,
            Subtractive2, Xor,
        };
        [
            Replace,
            Additive,
            Maximum,
            FiftyFifty,
            Subtractive1,
            Subtractive2,
            Multiply,
            Adjustable,
            Xor,
            Minimum,
        ]
        .get(i as usize)
        .copied()
        .unwrap_or(Replace)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetRenderModeConfig {
    pub blend: LineBlend,
    pub adjustable_blend: i64,
    pub line_size: i64,
}

impl Default for SetRenderModeConfig {
    fn default() -> Self {
        SetRenderModeConfig {
            blend: LineBlend::Replace,
            adjustable_blend: 128,
            line_size: 1,
        }
    }
}

const SCHEMA: &[ParamSpec] = &[
    ParamSpec {
        key: "blend",
        label: "Blend",
        help: None,
        kind: ParamKind::Select {
            options: BLEND_OPTIONS,
        },
        group: None,
    },
    ParamSpec {
        key: "adjustable_blend",
        label: "Adjustable Blend",
        help: None,
        kind: ParamKind::Int { min: 0, max: 255 },
        group: None,
    },
    ParamSpec {
        key: "line_size",
        label: "Line Size",
        help: None,
        kind: ParamKind::Int { min: 0, max: 255 },
        group: None,
    },
];
rvs_core::impl_params_via_serde!(SetRenderModeConfig, SCHEMA);

impl SetRenderModeConfig {
    /// `E_SetRenderMode::load_legacy`: one packed int
    /// `enabled<<31 | line_size<<16 | adjustable<<8 | blend`. Returns the
    /// config and the enabled bit.
    pub fn from_legacy(data: &[u8]) -> (Self, bool) {
        let Some(mode) = Payload::new(data).i32().map(i32::cast_unsigned) else {
            return (Self::default(), true);
        };
        let config = SetRenderModeConfig {
            blend: LineBlend::from_index(mode & 0xff),
            adjustable_blend: i64::from((mode >> 8) & 0xff),
            line_size: i64::from((mode >> 16) & 0xff),
        };
        (config, mode >> 31 != 0)
    }

    pub fn render_state(&self) -> RenderState {
        let adjustable = u8::try_from(self.adjustable_blend.clamp(0, 255)).unwrap_or(u8::MAX);
        RenderState {
            line_blend: match self.blend {
                LineBlend::Replace => BlendMode::Replace,
                LineBlend::Additive => BlendMode::Additive,
                LineBlend::Maximum => BlendMode::Maximum,
                LineBlend::FiftyFifty => BlendMode::FiftyFifty,
                LineBlend::Subtractive1 => BlendMode::Subtractive1,
                LineBlend::Subtractive2 => BlendMode::Subtractive2,
                LineBlend::Multiply => BlendMode::Multiply,
                LineBlend::Adjustable => BlendMode::Adjustable(adjustable),
                LineBlend::Xor => BlendMode::Xor,
                LineBlend::Minimum => BlendMode::Minimum,
            },
            line_width: u8::try_from(self.line_size.clamp(0, 255)).unwrap_or(u8::MAX),
        }
    }
}

#[derive(Debug)]
pub struct SetRenderMode;

impl Effect for SetRenderMode {
    type Config = SetRenderModeConfig;
    type Frame = ();

    const INFO: EffectInfo = EffectInfo {
        key: "misc/set-render-mode",
        group: Group::Misc,
        name: "Set Render Mode",
        help: "Blend mode and line width for the line-drawing effects after it.",
        legacy: Some(LegacyId::Builtin(40)),
        reference: rvs_core::Reference::Original("r_linemode.cpp"),
        can_have_children: false,
    };

    fn new(_: &SetRenderModeConfig, _: &mut SetupCx<'_>) -> Self {
        SetRenderMode
    }

    /// `E_SetRenderMode::render`: nothing in pre-init frames; else if
    /// enabled, overwrite the render state.
    fn prepare(&mut self, config: &SetRenderModeConfig, cx: &mut FrameCx<'_>) -> Prepared<()> {
        if !cx.preinit && cx.enabled {
            *cx.render = config.render_state();
        }
        Prepared::Passthrough
    }
}

impl Pixels<Cpu> for SetRenderMode {
    type State = ();
    fn create_state(_: &SetRenderModeConfig, _: &mut rvs_core::backend::CpuDevice) {}
    fn render((): &mut (), (): &(), _: &mut CpuTarget<'_>) {}
}
