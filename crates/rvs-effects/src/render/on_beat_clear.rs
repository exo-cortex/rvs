//! On Beat Clear (original `r_nfclr.cpp`): every `n`-th beat, fill the frame
//! with a colour or blend it 50/50.

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px, Rgb};
use serde::{Deserialize, Serialize};

use crate::blend::avg;
use crate::codec::Payload;
use crate::render::clear_screen::rgb_from_legacy;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OnBeatClearConfig {
    pub color: Rgb,
    /// 50/50 instead of replace.
    pub blend: bool,
    /// Clear on every n-th beat (0 = never).
    pub every_n_beats: i64,
}

impl Default for OnBeatClearConfig {
    fn default() -> Self {
        OnBeatClearConfig {
            color: Rgb {
                r: 255,
                g: 255,
                b: 255,
            },
            blend: false,
            every_n_beats: 1,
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
        key: "blend",
        label: "Blend To Color",
        help: None,
        kind: ParamKind::Bool,
        group: None,
    },
    ParamSpec {
        key: "every_n_beats",
        label: "Clear Every N Beats",
        help: None,
        kind: ParamKind::Int { min: 0, max: 100 },
        group: None,
    },
];
rvs_core::impl_params_via_serde!(OnBeatClearConfig, SCHEMA);

impl OnBeatClearConfig {
    /// `load_config`: color, blend, nf.
    pub fn from_legacy(data: &[u8]) -> Self {
        let mut p = Payload::new(data);
        let mut c = Self::default();
        if let Some(v) = p.i32() {
            c.color = rgb_from_legacy(v);
        }
        if let Some(v) = p.i32() {
            c.blend = v != 0;
        }
        if let Some(v) = p.i32() {
            c.every_n_beats = i64::from(v);
        }
        c
    }
}

#[derive(Debug, Default)]
pub struct OnBeatClear {
    beats: i64,
}

impl Effect for OnBeatClear {
    type Config = OnBeatClearConfig;
    type Frame = (Px, bool);

    const INFO: EffectInfo = EffectInfo {
        key: "render/on-beat-clear",
        group: Group::Render,
        name: "On Beat Clear",
        help: "Clears the frame every n-th beat.",
        legacy: Some(LegacyId::Builtin(5)),
        reference: rvs_core::Reference::Original("r_nfclr.cpp"),
        can_have_children: false,
    };

    fn new(_: &OnBeatClearConfig, _: &mut SetupCx<'_>) -> Self {
        OnBeatClear::default()
    }

    fn prepare(&mut self, c: &OnBeatClearConfig, cx: &mut FrameCx<'_>) -> Prepared<(Px, bool)> {
        if cx.preinit || !cx.beat || c.every_n_beats == 0 {
            return Prepared::Passthrough;
        }
        self.beats += 1;
        if self.beats < c.every_n_beats {
            return Prepared::Passthrough;
        }
        self.beats = 0;
        Prepared::Render((Px::from(c.color), c.blend))
    }
}

impl Pixels<Cpu> for OnBeatClear {
    type State = ();
    fn create_state(_: &OnBeatClearConfig, _: &mut rvs_core::backend::CpuDevice) {}
    fn render((): &mut (), &(color, blend): &(Px, bool), t: &mut CpuTarget<'_>) {
        let fb = t.front_mut();
        if blend {
            // MMX, 4 pixels per step: the last n % 4 pixels stay as they are.
            let n = fb.len() / 4 * 4;
            for p in &mut fb[..n] {
                *p = avg(*p, color);
            }
        } else {
            fb.fill(color);
        }
    }
}
