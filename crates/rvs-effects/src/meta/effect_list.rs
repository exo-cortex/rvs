//! Effect List (`vis_avs/avs/vis_avs/e_effectlist.cpp`): runs its children
//! on its own framebuffer and blends that with the parent's.
//!
//! This module is the control half. Running the children and the buffer
//! work is the engine's job (`rvs-engine`, tree executor): [`ListFrame`]
//! tells it what to do this frame.
//!
//! ```text
//!   disabled (and no on-beat frames left) ─► Passthrough: children don't run, own buffer dropped
//!   input = output = Replace              ─► Inline: children run on the parent's buffers
//!   otherwise                             ─► Own: [clear] → blend in → children → blend out
//! ```
//!
//! Not on `main`: the AVS 2.8+ list code (`use_code`, init/frame with
//! `enabled`, `clear`, `beat`, `alphain`, `alphaout`). It is decoded and kept
//! but not run until EEL is decided (PLAN.md, section "EEL").

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{CodeLang, ParamKind, ParamSpec};
use rvs_core::{BlendMode, Effect, EffectInfo, Group, LegacyId, Prepared};
use rvs_preset::legacy::ListHeader;
use rvs_preset::text::decode_win1252;
use serde::{Deserialize, Serialize};

/// The list's blend modes, in legacy index order (`EffectList_Blend_Modes`);
/// names are vis_avs' JSON option names.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ListBlend {
    #[default]
    Ignore,
    Replace,
    #[serde(rename = "50/50")]
    FiftyFifty,
    Maximum,
    Additive,
    #[serde(rename = "Subtractive 1")]
    Subtractive1,
    #[serde(rename = "Subtractive 2")]
    Subtractive2,
    #[serde(rename = "Every Other Line")]
    EveryOtherLine,
    #[serde(rename = "Every Other Pixel")]
    EveryOtherPixel,
    #[serde(rename = "XOR")]
    Xor,
    Adjustable,
    Multiply,
    Buffer,
    Minimum,
}

const BLEND_OPTIONS: &[&str] = &[
    "Ignore",
    "Replace",
    "50/50",
    "Maximum",
    "Additive",
    "Subtractive 1",
    "Subtractive 2",
    "Every Other Line",
    "Every Other Pixel",
    "XOR",
    "Adjustable",
    "Multiply",
    "Buffer",
    "Minimum",
];

impl ListBlend {
    /// Unknown indices blend nothing (the `default: break` in vis_avs).
    fn from_index(i: u8) -> Self {
        use ListBlend::{
            Additive, Adjustable, Buffer, EveryOtherLine, EveryOtherPixel, FiftyFifty, Ignore,
            Maximum, Minimum, Multiply, Replace, Subtractive1, Subtractive2, Xor,
        };
        [
            Ignore,
            Replace,
            FiftyFifty,
            Maximum,
            Additive,
            Subtractive1,
            Subtractive2,
            EveryOtherLine,
            EveryOtherPixel,
            Xor,
            Adjustable,
            Multiply,
            Buffer,
            Minimum,
        ]
        .get(usize::from(i))
        .copied()
        .unwrap_or(Ignore)
    }

    /// The blend to run (`r_list.cpp:580`): Adjustable ≥ 255 is Replace
    /// (vis_avs also maps ≤ 0 to Ignore; the original blends with 0, which
    /// darkens slightly). Buffer `n` (1-based in the config) is global
    /// buffer `n − 1`; a missing buffer blends nothing.
    pub fn resolve(self, adjustable: i64, buffer: i64, invert: bool) -> BlendMode {
        match self {
            ListBlend::Ignore => BlendMode::Ignore,
            ListBlend::Replace => BlendMode::Replace,
            ListBlend::FiftyFifty => BlendMode::FiftyFifty,
            ListBlend::Maximum => BlendMode::Maximum,
            ListBlend::Additive => BlendMode::Additive,
            ListBlend::Subtractive1 => BlendMode::Subtractive1,
            ListBlend::Subtractive2 => BlendMode::Subtractive2,
            ListBlend::EveryOtherLine => BlendMode::EveryOtherLine,
            ListBlend::EveryOtherPixel => BlendMode::EveryOtherPixel,
            ListBlend::Xor => BlendMode::Xor,
            ListBlend::Multiply => BlendMode::Multiply,
            ListBlend::Minimum => BlendMode::Minimum,
            ListBlend::Adjustable if adjustable >= 255 => BlendMode::Replace,
            ListBlend::Adjustable => {
                BlendMode::Adjustable(u8::try_from(adjustable.clamp(0, 254)).unwrap_or(0))
            }
            ListBlend::Buffer => match u8::try_from(buffer - 1) {
                Ok(index) if usize::from(index) < rvs_core::types::GLOBAL_BUFFERS => {
                    BlendMode::Buffer { index, invert }
                }
                _ => BlendMode::Ignore,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "mirrors vis_avs' EffectList_Config"
)]
pub struct EffectListConfig {
    pub clear_every_frame: bool,
    pub input_blend: ListBlend,
    pub input_adjustable: i64,
    pub input_buffer: i64,
    pub input_buffer_invert: bool,
    pub output_blend: ListBlend,
    pub output_adjustable: i64,
    pub output_buffer: i64,
    pub output_buffer_invert: bool,
    pub on_beat: bool,
    pub on_beat_frames: i64,
    pub use_code: bool,
    pub init: String,
    pub frame: String,
}

/// `EffectList_Config` defaults (`e_effectlist.h:58`).
impl Default for EffectListConfig {
    fn default() -> Self {
        EffectListConfig {
            clear_every_frame: false,
            input_blend: ListBlend::Ignore,
            input_adjustable: 128,
            input_buffer: 1,
            input_buffer_invert: false,
            output_blend: ListBlend::Replace,
            output_adjustable: 128,
            output_buffer: 1,
            output_buffer_invert: false,
            on_beat: false,
            on_beat_frames: 1,
            use_code: false,
            init: String::new(),
            frame: String::new(),
        }
    }
}

const fn spec(
    key: &'static str,
    label: &'static str,
    kind: ParamKind,
    group: &'static str,
) -> ParamSpec {
    ParamSpec {
        key,
        label,
        help: None,
        kind,
        group: Some(group),
    }
}

const BLEND: ParamKind = ParamKind::Select {
    options: BLEND_OPTIONS,
};
const BYTE: ParamKind = ParamKind::Int { min: 0, max: 255 };
const BUFFER: ParamKind = ParamKind::Int { min: 1, max: 8 };
const CODE: ParamKind = ParamKind::Text {
    code: Some(CodeLang::Eel2),
};

const SCHEMA: &[ParamSpec] = &[
    spec(
        "clear_every_frame",
        "Clear Every Frame",
        ParamKind::Bool,
        "Frame",
    ),
    spec("input_blend", "Input Blending", BLEND, "Input"),
    spec("input_adjustable", "Input Blend Amount", BYTE, "Input"),
    spec("input_buffer", "Input Buffer", BUFFER, "Input"),
    spec(
        "input_buffer_invert",
        "Invert Input Buffer",
        ParamKind::Bool,
        "Input",
    ),
    spec("output_blend", "Output Blending", BLEND, "Output"),
    spec("output_adjustable", "Output Blend Amount", BYTE, "Output"),
    spec("output_buffer", "Output Buffer", BUFFER, "Output"),
    spec(
        "output_buffer_invert",
        "Invert Output Buffer",
        ParamKind::Bool,
        "Output",
    ),
    spec("on_beat", "Enable On Beat", ParamKind::Bool, "On Beat"),
    spec(
        "on_beat_frames",
        "On Beat Frames",
        ParamKind::Int {
            min: 0,
            max: 1_000_000,
        },
        "On Beat",
    ),
    spec("use_code", "Use Code", ParamKind::Bool, "Code"),
    spec("init", "Init", CODE, "Code"),
    spec("frame", "Frame", CODE, "Code"),
];
rvs_core::impl_params_via_serde!(EffectListConfig, SCHEMA);

impl EffectListConfig {
    /// From the legacy header (`E_EffectList::load_legacy`, `r_list.cpp:60`; the container
    /// parsing is in `rvs-preset`). The enabled bit is the node's.
    pub fn from_legacy(h: &ListHeader) -> Self {
        let code = h.code.as_ref();
        EffectListConfig {
            clear_every_frame: h.clear_every_frame,
            input_blend: ListBlend::from_index(h.input_blend_mode),
            input_adjustable: i64::from(h.input_blend_adjustable),
            // The legacy value is the 0-based combo box index (`r_list.cpp:1149`).
            input_buffer: i64::from(h.input_blend_buffer) + 1,
            input_buffer_invert: h.input_blend_buffer_invert != 0,
            output_blend: ListBlend::from_index(h.output_blend_mode),
            output_adjustable: i64::from(h.output_blend_adjustable),
            output_buffer: i64::from(h.output_blend_buffer) + 1,
            output_buffer_invert: h.output_blend_buffer_invert != 0,
            on_beat: h.on_beat != 0,
            on_beat_frames: i64::from(h.on_beat_frames),
            use_code: code.is_some_and(|c| c.use_code != 0),
            init: code.map(|c| decode_win1252(&c.init)).unwrap_or_default(),
            frame: code.map(|c| decode_win1252(&c.frame)).unwrap_or_default(),
        }
    }
}

/// What the engine does with the list this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListFrame {
    /// Input and output are Replace: the children render directly into the
    /// parent's buffers and the list has no framebuffer of its own.
    /// (vis_avs' clear check in this branch can never fire.)
    Inline,
    /// Own framebuffer: optionally cleared, `input` blends the parent's
    /// image into it, the children render, `output` blends it back.
    Own {
        clear: bool,
        input: BlendMode,
        output: BlendMode,
    },
}

#[derive(Debug, Default)]
pub struct EffectList {
    /// `on_beat_frames_cooldown`; counts down every frame the list runs and
    /// may go negative, as in vis_avs.
    cooldown: i64,
}

impl Effect for EffectList {
    type Config = EffectListConfig;
    type Frame = ListFrame;

    const INFO: EffectInfo = EffectInfo {
        key: "meta/effect-list",
        group: Group::Meta,
        name: "Effect List",
        help: "Groups effects; renders them on its own buffer and blends the result.",
        legacy: Some(LegacyId::Builtin(-2)),
        reference: rvs_core::Reference::Original("r_list.cpp"),
        can_have_children: true,
    };

    fn new(_: &EffectListConfig, _: &mut SetupCx<'_>) -> Self {
        EffectList::default()
    }

    /// The control part of `E_EffectList::render` (`e_effectlist.cpp:107`).
    fn prepare(&mut self, c: &EffectListConfig, cx: &mut FrameCx<'_>) -> Prepared<ListFrame> {
        if cx.beat && c.on_beat {
            self.cooldown = c.on_beat_frames;
        }
        let enabled = cx.enabled || self.cooldown > 0;
        if enabled && c.input_blend == ListBlend::Replace && c.output_blend == ListBlend::Replace {
            self.cooldown -= 1;
            return Prepared::Render(ListFrame::Inline);
        }
        if !enabled {
            return Prepared::Passthrough;
        }
        self.cooldown -= 1;
        Prepared::Render(ListFrame::Own {
            clear: c.clear_every_frame,
            input: c
                .input_blend
                .resolve(c.input_adjustable, c.input_buffer, c.input_buffer_invert),
            output: c.output_blend.resolve(
                c.output_adjustable,
                c.output_buffer,
                c.output_buffer_invert,
            ),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adjustable_and_buffer_shortcuts() {
        assert_eq!(
            ListBlend::Adjustable.resolve(255, 1, false),
            BlendMode::Replace
        );
        assert_eq!(
            ListBlend::Adjustable.resolve(0, 1, false),
            BlendMode::Adjustable(0)
        );
        assert_eq!(
            ListBlend::Adjustable.resolve(77, 1, false),
            BlendMode::Adjustable(77)
        );
        assert_eq!(
            ListBlend::Buffer.resolve(0, 3, true),
            BlendMode::Buffer {
                index: 2,
                invert: true
            }
        );
        assert_eq!(ListBlend::Buffer.resolve(0, 9, true), BlendMode::Ignore);
        assert_eq!(ListBlend::from_index(42), ListBlend::Ignore);
    }

    #[test]
    fn json_uses_vis_avs_option_names() {
        let c = EffectListConfig {
            input_blend: ListBlend::FiftyFifty,
            ..Default::default()
        };
        let v = serde_json::to_value(&c).unwrap();
        assert_eq!(v["input_blend"], "50/50");
        assert_eq!(v["output_blend"], "Replace");
    }
}
