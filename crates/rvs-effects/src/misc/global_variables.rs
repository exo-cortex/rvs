//! Global Variables (APE "Jheriko: Global", no 2.81 source): init / frame /
//! beat EEL code without drawing, for setting up `reg00..99` and
//! `gmegabuf` for other effects.
//!
//! Reference: vis_avs `e_globalvariables.cpp` (`dev`). Kept: init runs
//! before `w`, `h`, `b`, `load`, `save` are set, and those are only set
//! once (after init). Not run yet (questions in `wiki/legacy/avs-trans.md`):
//! loading code from the `.gvm` file and saving register / gmegabuf ranges
//! to it; the settings are kept.

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{CodeLang, ParamKind, ParamPath, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared};
use rvs_eel::{Code, VarId, Vm};
use rvs_preset::text::{decode_win1252, encode_win1252};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LoadTime {
    #[default]
    None,
    Once,
    #[serde(rename = "Code Control")]
    Code,
    #[serde(rename = "Every Frame")]
    Frame,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GlobalVariablesConfig {
    pub init: String,
    pub frame: String,
    pub beat: String,
    /// When to run the code in `file` (not supported yet).
    pub load_time: LoadTime,
    pub file: String,
    pub save_reg_ranges: String,
    pub save_buf_ranges: String,
}

const CODE: ParamKind = ParamKind::Text {
    code: Some(CodeLang::Eel2),
};
const TEXT: ParamKind = ParamKind::Text { code: None };
const SCHEMA: &[ParamSpec] = &[
    ParamSpec {
        key: "init",
        label: "Init",
        help: None,
        kind: CODE,
        group: None,
    },
    ParamSpec {
        key: "frame",
        label: "Frame",
        help: None,
        kind: CODE,
        group: None,
    },
    ParamSpec {
        key: "beat",
        label: "Beat",
        help: None,
        kind: CODE,
        group: None,
    },
    ParamSpec {
        key: "load_time",
        label: "Load File (not supported)",
        help: None,
        kind: ParamKind::Select {
            options: &["None", "Once", "Code Control", "Every Frame"],
        },
        group: None,
    },
    ParamSpec {
        key: "file",
        label: "File",
        help: None,
        kind: TEXT,
        group: None,
    },
    ParamSpec {
        key: "save_reg_ranges",
        label: "Save Reg Range",
        help: None,
        kind: TEXT,
        group: None,
    },
    ParamSpec {
        key: "save_buf_ranges",
        label: "Save Buf Range",
        help: None,
        kind: TEXT,
        group: None,
    },
];
rvs_core::impl_params_via_serde!(GlobalVariablesConfig, SCHEMA);

impl GlobalVariablesConfig {
    /// `load_legacy`: load time, 24 unknown bytes, then init, frame, beat,
    /// file, reg ranges, buf ranges as NUL-terminated strings.
    pub fn from_legacy(data: &[u8]) -> Self {
        let load_time = match data
            .get(..4)
            .map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        {
            Some(1) => LoadTime::Once,
            Some(2) => LoadTime::Code,
            Some(3) => LoadTime::Frame,
            _ => LoadTime::None,
        };
        let mut parts = data
            .get(28..)
            .unwrap_or_default()
            .split(|&b| b == 0)
            .map(decode_win1252);
        let mut next = || parts.next().unwrap_or_default();
        GlobalVariablesConfig {
            init: next(),
            frame: next(),
            beat: next(),
            load_time,
            file: next(),
            save_reg_ranges: next(),
            save_buf_ranges: next(),
        }
    }
}

#[derive(Debug)]
pub struct GlobalVariables {
    vm: Vm,
    vars: [VarId; 5],
    /// init, frame, beat.
    code: [Code; 3],
    need_init: bool,
}

impl GlobalVariables {
    fn compile(&mut self, c: &GlobalVariablesConfig) {
        let src = [&c.init, &c.frame, &c.beat];
        self.code = src.map(|s| self.vm.compile(&encode_win1252(s)));
    }
}

impl Effect for GlobalVariables {
    type Config = GlobalVariablesConfig;
    type Frame = ();

    const INFO: EffectInfo = EffectInfo {
        key: "misc/global-variables",
        group: Group::Misc,
        name: "Global Variables",
        help: "Runs code for the global registers and gmegabuf.",
        legacy: Some(LegacyId::Ape("Jheriko: Global")),
        reference: rvs_core::Reference::VisAvs("e_globalvariables.cpp"),
        can_have_children: false,
    };

    fn new(c: &GlobalVariablesConfig, _: &mut SetupCx<'_>) -> Self {
        let mut vm = Vm::new();
        let vars = ["w", "h", "b", "load", "save"].map(|n| vm.var(n));
        let code = std::array::from_fn(|_| vm.compile(b""));
        let mut g = GlobalVariables {
            vm,
            vars,
            code,
            need_init: true,
        };
        g.compile(c);
        g
    }

    fn reconfigure(&mut self, c: &GlobalVariablesConfig, _: &ParamPath, _: &mut SetupCx<'_>) {
        self.compile(c);
    }

    fn prepare(&mut self, _: &GlobalVariablesConfig, cx: &mut FrameCx<'_>) -> Prepared<()> {
        if cx.preinit {
            return Prepared::Passthrough;
        }
        let mut host = crate::eel::FrameHost {
            audio: cx.audio,
            time: cx.time,
        };
        let globals = &mut *cx.globals;
        let [init, frame, beat] = &self.code;
        if self.need_init {
            self.vm.run(init, globals, &mut host);
            let [w, h, b, load, save] = self.vars;
            self.vm.set(w, f64::from(cx.size.w));
            self.vm.set(h, f64::from(cx.size.h));
            self.vm.set(b, if cx.beat { 1.0 } else { 0.0 });
            self.vm.set(load, 0.0);
            self.vm.set(save, 0.0);
            self.need_init = false;
        }
        self.vm.run(frame, globals, &mut host);
        if cx.beat {
            self.vm.run(beat, globals, &mut host);
        }
        Prepared::Passthrough
    }
}

impl Pixels<Cpu> for GlobalVariables {
    type State = ();
    fn create_state(_: &GlobalVariablesConfig, _: &mut rvs_core::backend::CpuDevice) {}
    fn render((): &mut (), (): &(), _: &mut CpuTarget<'_>) {}
}
