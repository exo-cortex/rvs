//! AVS Trans Automation (APE "Misc: AVSTrans Automation", no 2.81 source):
//! holds macro code and switches; the engine translates every EEL block of
//! the preset with it before compiling (`rvs_eel::avstrans`, engine
//! `apply_avs_trans`). The effect itself draws nothing.
//!
//! Reference: vis_avs `e_eeltrans.cpp` (`dev`). Its settings are global
//! there: translation is on if any instance is enabled, "translate first
//! level" comes from the last one loaded, and the code of all instances is
//! the prefix of every block. Logging (`log_enabled`) is not supported.

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{CodeLang, ParamKind, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared};
use rvs_preset::text::decode_win1252;
use serde::{Deserialize, Serialize};

use crate::codec::Payload;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AvsTransConfig {
    /// Macros (`#define`), settings comments, includes.
    pub code: String,
    /// Fold the top level into `assign()`/`exec()` as well.
    pub translate_first_level: bool,
    /// Saved; vis_avs writes code logs to disk (not supported).
    pub log: bool,
    /// Saved; unused by the translator.
    pub read_comment_codes: bool,
}

const SCHEMA: &[ParamSpec] = &[
    ParamSpec {
        key: "code",
        label: "Code",
        help: None,
        kind: ParamKind::Text {
            code: Some(CodeLang::Eel2),
        },
        group: None,
    },
    ParamSpec {
        key: "translate_first_level",
        label: "Translate First Level",
        help: None,
        kind: ParamKind::Bool,
        group: None,
    },
    ParamSpec {
        key: "log",
        label: "Log (not supported)",
        help: None,
        kind: ParamKind::Bool,
        group: None,
    },
    ParamSpec {
        key: "read_comment_codes",
        label: "Read Comment Codes",
        help: None,
        kind: ParamKind::Bool,
        group: None,
    },
];
rvs_core::impl_params_via_serde!(AvsTransConfig, SCHEMA);

impl AvsTransConfig {
    /// `load_legacy`: translate enabled, log, first level, comment codes,
    /// then the code (NUL-terminated).
    pub fn from_legacy(data: &[u8]) -> (Self, bool) {
        let mut p = Payload::new(data);
        let enabled = p.i32().is_some_and(|v| v != 0);
        let log = p.i32().is_some_and(|v| v != 0);
        let translate_first_level = p.i32().is_some_and(|v| v != 0);
        let read_comment_codes = p.i32().is_some_and(|v| v != 0);
        let rest = data.get(16..).unwrap_or_default();
        let code = decode_win1252(
            rest.iter()
                .position(|&b| b == 0)
                .map_or(rest, |k| &rest[..k]),
        );
        (
            AvsTransConfig {
                code,
                translate_first_level,
                log,
                read_comment_codes,
            },
            enabled,
        )
    }
}

#[derive(Debug, Default)]
pub struct AvsTrans;

impl Effect for AvsTrans {
    type Config = AvsTransConfig;
    type Frame = ();

    const INFO: EffectInfo = EffectInfo {
        key: "misc/avs-trans",
        group: Group::Misc,
        name: "AVS Trans Automation",
        help: "Translates the preset's EEL code (macros, settings) before it is compiled.",
        legacy: Some(LegacyId::Ape("Misc: AVSTrans Automation")),
        reference: rvs_core::Reference::VisAvs("e_eeltrans.cpp"),
        can_have_children: false,
    };

    fn new(_: &AvsTransConfig, _: &mut SetupCx<'_>) -> Self {
        AvsTrans
    }

    fn prepare(&mut self, _: &AvsTransConfig, _: &mut FrameCx<'_>) -> Prepared<()> {
        Prepared::Passthrough
    }
}

impl Pixels<Cpu> for AvsTrans {
    type State = ();
    fn create_state(_: &AvsTransConfig, _: &mut rvs_core::backend::CpuDevice) {}
    fn render((): &mut (), (): &(), _: &mut CpuTarget<'_>) {}
}
