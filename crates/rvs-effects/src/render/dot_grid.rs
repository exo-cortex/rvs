//! Dot Grid (original `r_dotgrid.cpp`): a grid of single pixels that drifts
//! by `x_move`/`y_move` per frame (8.8 fixed point), with the colour cycle.

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamSpec};
use rvs_core::{
    BlendMode, Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px, Rgb,
};
use serde::{Deserialize, Serialize};

use crate::blend::line_blend;
use crate::codec::Payload;
use crate::render::common::{ColorCycle, TooManyColors, legacy_colors};
use crate::render::moving_particle::ParticleBlend;
use crate::render::ring::COLORS;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DotGridConfig {
    pub colors: Vec<Rgb>,
    pub spacing: i64,
    pub x_move: i64,
    pub y_move: i64,
    pub blend_mode: ParticleBlend,
}

impl Default for DotGridConfig {
    fn default() -> Self {
        DotGridConfig {
            colors: vec![Rgb {
                r: 255,
                g: 255,
                b: 255,
            }],
            spacing: 8,
            x_move: 128,
            y_move: 128,
            blend_mode: ParticleBlend::Default,
        }
    }
}

const SCHEMA: &[ParamSpec] = &[
    COLORS,
    ParamSpec {
        key: "spacing",
        label: "Spacing",
        help: None,
        kind: ParamKind::Int { min: 2, max: 256 },
        group: None,
    },
    ParamSpec {
        key: "x_move",
        label: "X Move",
        help: None,
        kind: ParamKind::Int {
            min: -512,
            max: 512,
        },
        group: None,
    },
    ParamSpec {
        key: "y_move",
        label: "Y Move",
        help: None,
        kind: ParamKind::Int {
            min: -512,
            max: 512,
        },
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
];
rvs_core::impl_params_via_serde!(DotGridConfig, SCHEMA);

impl DotGridConfig {
    /// `load_config`: colours (more than 16 → none), spacing, x/y move, blend
    /// (1 additive, 2 50/50, 3 default, else replace).
    pub fn from_legacy(data: &[u8]) -> Self {
        let mut p = Payload::new(data);
        let mut c = DotGridConfig {
            colors: legacy_colors(&mut p, TooManyColors::None),
            ..Self::default()
        };
        if let Some(v) = p.i32() {
            c.spacing = i64::from(v);
        }
        if let Some(v) = p.i32() {
            c.x_move = i64::from(v);
        }
        if let Some(v) = p.i32() {
            c.y_move = i64::from(v);
        }
        if let Some(v) = p.i32() {
            c.blend_mode = match v {
                1 => ParticleBlend::Additive,
                2 => ParticleBlend::FiftyFifty,
                3 => ParticleBlend::Default,
                _ => ParticleBlend::Replace,
            };
        }
        c
    }
}

#[derive(Debug, Default)]
pub struct DotGrid {
    cycle: ColorCycle,
    xp: i64,
    yp: i64,
}

#[derive(Debug, Clone, Copy)]
pub struct DotGridFrame {
    sx: i32,
    sy: i32,
    spacing: i32,
    color: Px,
    mode: BlendMode,
}

impl Effect for DotGrid {
    type Config = DotGridConfig;
    type Frame = DotGridFrame;

    const INFO: EffectInfo = EffectInfo {
        key: "render/dot-grid",
        group: Group::Render,
        name: "Dot Grid",
        help: "A moving grid of dots.",
        legacy: Some(LegacyId::Builtin(17)),
        reference: rvs_core::Reference::Original("r_dotgrid.cpp"),
        can_have_children: false,
    };

    fn new(_: &DotGridConfig, _: &mut SetupCx<'_>) -> Self {
        DotGrid::default()
    }

    fn prepare(&mut self, c: &DotGridConfig, cx: &mut FrameCx<'_>) -> Prepared<DotGridFrame> {
        if cx.preinit {
            return Prepared::Passthrough;
        }
        let Some(color) = self.cycle.next(&c.colors) else {
            return Prepared::Passthrough;
        };
        let spacing = c.spacing.max(2);
        while self.yp < 0 {
            self.yp += spacing * 256;
        }
        while self.xp < 0 {
            self.xp += spacing * 256;
        }
        let sy = (self.yp >> 8) % spacing;
        let sx = (self.xp >> 8) % spacing;
        self.xp += c.x_move;
        self.yp += c.y_move;
        let mode = match c.blend_mode {
            ParticleBlend::Replace => BlendMode::Replace,
            ParticleBlend::Additive => BlendMode::Additive,
            ParticleBlend::FiftyFifty => BlendMode::FiftyFifty,
            ParticleBlend::Default => cx.render.line_blend,
        };
        let int = |v: i64| i32::try_from(v).unwrap_or(i32::MAX);
        Prepared::Render(DotGridFrame {
            sx: int(sx),
            sy: int(sy),
            spacing: int(spacing),
            color,
            mode,
        })
    }
}

impl Pixels<Cpu> for DotGrid {
    type State = ();
    fn create_state(_: &DotGridConfig, _: &mut rvs_core::backend::CpuDevice) {}

    #[expect(clippy::cast_sign_loss, reason = "start offsets are non-negative")]
    fn render((): &mut (), f: &DotGridFrame, target: &mut CpuTarget<'_>) {
        let w = target.size.w as usize;
        let step = f.spacing as usize;
        for row in target
            .front_mut()
            .chunks_mut(w)
            .skip(f.sy as usize)
            .step_by(step)
        {
            for p in row.iter_mut().skip(f.sx as usize).step_by(step) {
                *p = line_blend(f.mode, *p, f.color);
            }
        }
    }
}
