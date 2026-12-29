//! Color Modifier (original `r_dcolormod.cpp`): EEL code maps each channel
//! level 0..1 (`red`, `green`, `blue`) to a new level; the result is a
//! 256-entry table per channel, rebuilt every frame or once.

#![expect(
    clippy::many_single_char_names,
    reason = "EEL variable names (red, green, blue, …)"
)]

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{CodeLang, ParamKind, ParamPath, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px};
use rvs_eel::{Code, VarId, Vm};
use rvs_preset::text::encode_win1252;
use serde::{Deserialize, Serialize};

use crate::codec::Payload;
use crate::eel::{FrameHost, x86_int};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColorModifierConfig {
    pub init: String,
    pub frame: String,
    pub beat: String,
    /// Per level (256 runs per table build).
    pub level: String,
    /// Rebuild the table every frame.
    pub recompute: bool,
}

impl Default for ColorModifierConfig {
    fn default() -> Self {
        ColorModifierConfig {
            init: String::new(),
            frame: String::new(),
            beat: String::new(),
            level: String::new(),
            recompute: true,
        }
    }
}

const CODE: ParamKind = ParamKind::Text {
    code: Some(CodeLang::Eel2),
};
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
        key: "level",
        label: "Level",
        help: None,
        kind: CODE,
        group: None,
    },
    ParamSpec {
        key: "recompute",
        label: "Recompute Every Frame",
        help: None,
        kind: ParamKind::Bool,
        group: None,
    },
];
rvs_core::impl_params_via_serde!(ColorModifierConfig, SCHEMA);

impl ColorModifierConfig {
    /// `load_config`: level, frame, beat, init code, m_recompute.
    pub fn from_legacy(data: &[u8]) -> Self {
        let mut p = Payload::new(data);
        let mut c = Self::default();
        [c.level, c.frame, c.beat, c.init] = p.code_blocks();
        if let Some(v) = p.i32() {
            c.recompute = v != 0;
        }
        c
    }
}

#[derive(Debug)]
struct Vars {
    red: VarId,
    green: VarId,
    blue: VarId,
    beat: VarId,
}

#[derive(Debug)]
pub struct ColorModifier {
    vm: Vm,
    vars: Vars,
    /// level, frame, beat, init.
    code: [Code; 4],
    inited: bool,
    /// Bytes 0, 1, 2 (blue, green, red in the original's naming).
    table: Option<Box<[[u8; 256]; 3]>>,
}

impl ColorModifier {
    fn compile(&mut self, c: &ColorModifierConfig) {
        let src = [&c.level, &c.frame, &c.beat, &c.init];
        self.code = src.map(|s| self.vm.compile(&encode_win1252(s)));
        self.table = None;
    }
}

impl Effect for ColorModifier {
    type Config = ColorModifierConfig;
    type Frame = Box<[[u8; 256]; 3]>;

    const INFO: EffectInfo = EffectInfo {
        key: "trans/color-modifier",
        group: Group::Trans,
        name: "Color Modifier",
        help: "Maps each colour channel through code.",
        legacy: Some(LegacyId::Builtin(45)),
        reference: rvs_core::Reference::Original("r_dcolormod.cpp"),
        can_have_children: false,
    };

    fn new(c: &ColorModifierConfig, _: &mut SetupCx<'_>) -> Self {
        let mut vm = Vm::new();
        let vars = Vars {
            red: vm.var("red"),
            green: vm.var("green"),
            blue: vm.var("blue"),
            beat: vm.var("beat"),
        };
        let code = std::array::from_fn(|_| vm.compile(b""));
        let mut s = ColorModifier {
            vm,
            vars,
            code,
            inited: false,
            table: None,
        };
        s.compile(c);
        s
    }

    fn reconfigure(&mut self, c: &ColorModifierConfig, _: &ParamPath, _: &mut SetupCx<'_>) {
        self.compile(c);
    }

    fn prepare(&mut self, c: &ColorModifierConfig, cx: &mut FrameCx<'_>) -> Prepared<Self::Frame> {
        if cx.preinit {
            return Prepared::Passthrough;
        }
        let (vm, v) = (&mut self.vm, &self.vars);
        vm.set(v.beat, if cx.beat { 1.0 } else { 0.0 });
        let mut host = FrameHost {
            audio: cx.audio,
            time: cx.time,
        };
        let globals = &mut *cx.globals;
        let [level, frame, beat, init] = &self.code;
        if !init.is_empty() && !self.inited {
            vm.run(init, globals, &mut host);
            self.inited = true;
        }
        vm.run(frame, globals, &mut host);
        if cx.beat {
            vm.run(beat, globals, &mut host);
        }
        if c.recompute || self.table.is_none() {
            let mut t = Box::new([[0u8; 256]; 3]);
            for x in 0..256 {
                let l = f64::from(x) / 255.0;
                vm.set(v.red, l);
                vm.set(v.green, l);
                vm.set(v.blue, l);
                vm.run(level, globals, &mut host);
                let level =
                    |id| u8::try_from(x86_int(vm.get(id) * 255.0 + 0.5).clamp(0, 255)).unwrap_or(0);
                let i = usize::try_from(x).unwrap_or(0);
                t[0][i] = level(v.blue);
                t[1][i] = level(v.green);
                t[2][i] = level(v.red);
            }
            self.table = Some(t);
        }
        self.table
            .clone()
            .map_or(Prepared::Passthrough, Prepared::Render)
    }
}

impl Pixels<Cpu> for ColorModifier {
    type State = ();
    fn create_state(_: &ColorModifierConfig, _: &mut rvs_core::backend::CpuDevice) {}
    fn render((): &mut (), t: &Box<[[u8; 256]; 3]>, target: &mut CpuTarget<'_>) {
        for p in target.front_mut() {
            let ch = |k: usize| u32::from(t[k][((p.0 >> (8 * k)) & 0xff) as usize]) << (8 * k);
            *p = Px((p.0 & 0xff00_0000) | ch(0) | ch(1) | ch(2));
        }
    }
}
