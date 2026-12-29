//! Buffer Save (original `r_stack.cpp`, vis_avs `e_buffersave.cpp`): copies
//! the frame into one of the 8 global buffers or back, with a blend mode.
//!
//! ```text
//!  Save / Restore / Alternate Save-Restore / Alternate Restore-Save
//!  save:    buffer = blend(frame, buffer)      restore: frame = blend(buffer, frame)
//! ```
//!
//! A missing or wrongly sized buffer is allocated black, except when
//! restoring: then it is dropped and nothing happens (`getGlobalBuffer`,
//! `rlib.cpp:430`). The alternating modes flip every frame in which the
//! buffer existed, so that state lives on the pixel side.

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamError, ParamKind, ParamPath, ParamSpec};
use rvs_core::types::GLOBAL_BUFFERS;
use rvs_core::{
    BlendMode, Cpu, CpuTarget, Effect, EffectInfo, Group, Image, LegacyId, Pixels, Prepared, Px,
};
use serde::{Deserialize, Serialize};

use crate::blend::list_blend;
use crate::codec::Payload;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BufferAction {
    #[default]
    Save,
    Restore,
    #[serde(rename = "Alternate Save/Restore")]
    AlternateSaveRestore,
    #[serde(rename = "Alternate Restore/Save")]
    AlternateRestoreSave,
}

/// Option names as in vis_avs; the legacy index order differs (see `from_legacy`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BufferBlend {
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
    #[serde(rename = "Every Other Pixel")]
    EveryOtherPixel,
    #[serde(rename = "Every Other Line")]
    EveryOtherLine,
}

impl BufferBlend {
    /// Legacy `blend` index (`r_stack.cpp:129`); unknown values copy.
    fn from_index(i: i32) -> Self {
        use BufferBlend::{
            Additive, Adjustable, EveryOtherLine, EveryOtherPixel, FiftyFifty, Maximum, Minimum,
            Multiply, Replace, Subtractive1, Subtractive2, Xor,
        };
        match i {
            1 => FiftyFifty,
            2 => Additive,
            3 => EveryOtherPixel,
            4 => Subtractive1,
            5 => EveryOtherLine,
            6 => Xor,
            7 => Maximum,
            8 => Minimum,
            9 => Subtractive2,
            10 => Multiply,
            11 => Adjustable,
            _ => Replace,
        }
    }

    fn mode(self, adjustable: i64) -> BlendMode {
        match self {
            BufferBlend::Replace => BlendMode::Replace,
            BufferBlend::Additive => BlendMode::Additive,
            BufferBlend::Maximum => BlendMode::Maximum,
            BufferBlend::FiftyFifty => BlendMode::FiftyFifty,
            BufferBlend::Subtractive1 => BlendMode::Subtractive1,
            BufferBlend::Subtractive2 => BlendMode::Subtractive2,
            BufferBlend::Multiply => BlendMode::Multiply,
            // MMX packs the value with saturation; no Replace shortcut here.
            BufferBlend::Adjustable => {
                BlendMode::Adjustable(u8::try_from(adjustable.clamp(0, 255)).unwrap_or(0))
            }
            BufferBlend::Xor => BlendMode::Xor,
            BufferBlend::Minimum => BlendMode::Minimum,
            BufferBlend::EveryOtherPixel => BlendMode::EveryOtherPixel,
            BufferBlend::EveryOtherLine => BlendMode::EveryOtherLine,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BufferSaveConfig {
    pub action: BufferAction,
    /// 1..=8.
    pub buffer: i64,
    pub blend_mode: BufferBlend,
    pub adjustable_blend: i64,
}

impl Default for BufferSaveConfig {
    fn default() -> Self {
        BufferSaveConfig {
            action: BufferAction::Save,
            buffer: 1,
            blend_mode: BufferBlend::Replace,
            adjustable_blend: 128,
        }
    }
}

const SCHEMA: &[ParamSpec] = &[
    ParamSpec {
        key: "action",
        label: "Action",
        help: None,
        kind: ParamKind::Select {
            options: &[
                "Save",
                "Restore",
                "Alternate Save/Restore",
                "Alternate Restore/Save",
            ],
        },
        group: None,
    },
    ParamSpec {
        key: "buffer",
        label: "Buffer",
        help: None,
        kind: ParamKind::Int { min: 1, max: 8 },
        group: None,
    },
    ParamSpec {
        key: "blend_mode",
        label: "Blend Mode",
        help: None,
        kind: ParamKind::Select {
            options: &[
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
                "Every Other Pixel",
                "Every Other Line",
            ],
        },
        group: None,
    },
    ParamSpec {
        key: "adjustable_blend",
        label: "Adjust Blend",
        help: None,
        kind: ParamKind::Int { min: 0, max: 255 },
        group: None,
    },
    ParamSpec {
        key: "clear_buffer",
        label: "Clear Buffer",
        help: None,
        kind: ParamKind::Action,
        group: None,
    },
];
rvs_core::impl_params_via_serde!(BufferSaveConfig, SCHEMA);

impl BufferSaveConfig {
    /// `load_config` (`r_stack.cpp:70`): dir, which (0-based, clamped), blend, adjblend.
    pub fn from_legacy(data: &[u8]) -> Self {
        let mut p = Payload::new(data);
        let action = match p.i32() {
            Some(1) => BufferAction::Restore,
            Some(2) => BufferAction::AlternateSaveRestore,
            Some(3) => BufferAction::AlternateRestoreSave,
            _ => BufferAction::Save,
        };
        let mut c = BufferSaveConfig {
            action,
            ..Self::default()
        };
        if let Some(w) = p.i32() {
            c.buffer = i64::from(w.clamp(0, 7)) + 1;
        }
        if let Some(b) = p.i32() {
            c.blend_mode = BufferBlend::from_index(b);
        }
        if let Some(v) = p.i32() {
            c.adjustable_blend = i64::from(v);
        }
        c
    }
}

#[derive(Debug, Default)]
pub struct BufferSave {
    clear_pending: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct BufferFrame {
    action: BufferAction,
    index: usize,
    mode: BlendMode,
    clear: bool,
}

impl Effect for BufferSave {
    type Config = BufferSaveConfig;
    type Frame = BufferFrame;

    const INFO: EffectInfo = EffectInfo {
        key: "misc/buffer-save",
        group: Group::Misc,
        name: "Buffer Save",
        help: "Saves the frame into a global buffer or restores it from one.",
        legacy: Some(LegacyId::Builtin(18)),
        reference: rvs_core::Reference::Original("r_stack.cpp"),
        can_have_children: false,
    };

    fn new(_: &BufferSaveConfig, _: &mut SetupCx<'_>) -> Self {
        BufferSave::default()
    }

    fn run_action(
        &mut self,
        _: &mut BufferSaveConfig,
        action: &ParamPath,
        _: &mut SetupCx<'_>,
    ) -> Result<(), ParamError> {
        if *action == ParamPath::key("clear_buffer") {
            self.clear_pending = true;
            Ok(())
        } else {
            Err(ParamError::NoSuchPath(action.to_string()))
        }
    }

    fn prepare(&mut self, c: &BufferSaveConfig, cx: &mut FrameCx<'_>) -> Prepared<BufferFrame> {
        if cx.preinit {
            return Prepared::Passthrough;
        }
        let index = usize::try_from(c.buffer - 1)
            .unwrap_or(0)
            .min(GLOBAL_BUFFERS - 1);
        Prepared::Render(BufferFrame {
            action: c.action,
            index,
            mode: c.blend_mode.mode(c.adjustable_blend),
            clear: std::mem::take(&mut self.clear_pending),
        })
    }
}

impl Pixels<Cpu> for BufferSave {
    /// `dir_ch`: flips each frame the buffer existed.
    type State = bool;

    fn create_state(_: &BufferSaveConfig, _: &mut rvs_core::backend::CpuDevice) -> bool {
        false
    }

    fn render(flip: &mut bool, f: &BufferFrame, target: &mut CpuTarget<'_>) {
        let size = target.size;
        let width = size.w as usize;
        let (front, buffers) = target.front_and_buffers_mut();
        let slot = &mut buffers[f.index];
        if slot.as_ref().is_none_or(|b| b.size != size) {
            *slot = (f.action != BufferAction::Restore).then(|| Image {
                size,
                data: vec![Px::BLACK; size.area()],
            });
        }
        let Some(buffer) = slot else { return };
        if f.clear {
            buffer.data.fill(Px::BLACK);
        }
        let restore = match f.action {
            BufferAction::Save => false,
            BufferAction::Restore => true,
            BufferAction::AlternateSaveRestore => *flip,
            BufferAction::AlternateRestoreSave => !*flip,
        };
        *flip = !*flip;
        if restore {
            list_blend(f.mode, &buffer.data, front, width, &[]);
        } else {
            list_blend(f.mode, front, &mut buffer.data, width, &[]);
        }
    }
}
