//! Comment (`vis_avs/avs/vis_avs/e_comment.cpp`): a note in the preset, no output.

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared};
use serde::{Deserialize, Serialize};

use crate::codec::Payload;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CommentConfig {
    pub comment: String,
}

const SCHEMA: &[ParamSpec] = &[ParamSpec {
    key: "comment",
    label: "Comment",
    help: None,
    kind: ParamKind::Text { code: None },
    group: None,
}];
rvs_core::impl_params_via_serde!(CommentConfig, SCHEMA);

impl CommentConfig {
    /// `E_Comment::load_legacy`: one sized string.
    pub fn from_legacy(data: &[u8]) -> Self {
        CommentConfig {
            comment: Payload::new(data).sized_string(),
        }
    }
}

#[derive(Debug)]
pub struct Comment;

impl Effect for Comment {
    type Config = CommentConfig;
    type Frame = ();

    const INFO: EffectInfo = EffectInfo {
        key: "misc/comment",
        group: Group::Misc,
        name: "Comment",
        help: "A note for whoever opens the preset. Does nothing.",
        legacy: Some(LegacyId::Builtin(21)),
        reference: rvs_core::Reference::Original("r_comment.cpp"),
        can_have_children: false,
    };

    fn new(_: &CommentConfig, _: &mut SetupCx<'_>) -> Self {
        Comment
    }

    fn prepare(&mut self, _: &CommentConfig, _: &mut FrameCx<'_>) -> Prepared<()> {
        Prepared::Passthrough
    }
}

impl Pixels<Cpu> for Comment {
    type State = ();
    fn create_state(_: &CommentConfig, _: &mut rvs_core::backend::CpuDevice) {}
    fn render((): &mut (), (): &(), _: &mut CpuTarget<'_>) {}
}
