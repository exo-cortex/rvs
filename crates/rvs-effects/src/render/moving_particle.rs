//! Moving Particle (original `r_parts.cpp`): a dot pulled toward a target
//! that jumps to a random spot on each beat (damped spring), drawn as a
//! filled disc whose size can pop up on beats and shrink back.

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamSpec};
use rvs_core::{
    BlendMode, Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px, Rgb,
};
use serde::{Deserialize, Serialize};

use crate::blend::line_blend;
use crate::codec::Payload;
use crate::render::clear_screen::rgb_from_legacy;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ParticleBlend {
    Replace,
    #[default]
    Additive,
    #[serde(rename = "50/50")]
    FiftyFifty,
    Default,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MovingParticleConfig {
    pub color: Rgb,
    pub distance: i64,
    pub size: i64,
    pub on_beat_size_change: bool,
    pub on_beat_size: i64,
    pub blend_mode: ParticleBlend,
}

impl Default for MovingParticleConfig {
    fn default() -> Self {
        MovingParticleConfig {
            color: Rgb {
                r: 255,
                g: 255,
                b: 255,
            },
            distance: 16,
            size: 8,
            on_beat_size_change: false,
            on_beat_size: 8,
            blend_mode: ParticleBlend::Additive,
        }
    }
}

const fn int(key: &'static str, label: &'static str, min: i64, max: i64) -> ParamSpec {
    ParamSpec {
        key,
        label,
        help: None,
        kind: ParamKind::Int { min, max },
        group: None,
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
    int("distance", "Distance", 1, 32),
    int("size", "Size", 1, 128),
    ParamSpec {
        key: "on_beat_size_change",
        label: "On Beat Size Change",
        help: None,
        kind: ParamKind::Bool,
        group: None,
    },
    int("on_beat_size", "On Beat Size", 1, 128),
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
rvs_core::impl_params_via_serde!(MovingParticleConfig, SCHEMA);

impl MovingParticleConfig {
    /// `load_config`: enabled (bit 0 on, bit 1 on-beat size change), colour,
    /// maxdist, size, size2, blend (0 replace, 2 50/50, 3 default, else additive).
    pub fn from_legacy(data: &[u8]) -> (Self, bool) {
        let mut p = Payload::new(data);
        let flags = p.i32().unwrap_or(1);
        let mut c = Self {
            on_beat_size_change: flags & 2 != 0,
            ..Self::default()
        };
        if let Some(v) = p.i32() {
            c.color = rgb_from_legacy(v);
        }
        if let Some(v) = p.i32() {
            c.distance = i64::from(v);
        }
        if let Some(v) = p.i32() {
            c.size = i64::from(v);
        }
        if let Some(v) = p.i32() {
            c.on_beat_size = i64::from(v);
        }
        if let Some(v) = p.i32() {
            c.blend_mode = match v {
                0 => ParticleBlend::Replace,
                2 => ParticleBlend::FiftyFifty,
                3 => ParticleBlend::Default,
                _ => ParticleBlend::Additive,
            };
        }
        (c, flags & 1 != 0)
    }
}

/// Position, velocity and target of the spring, and the current size.
#[derive(Debug)]
pub struct MovingParticle {
    target: [f64; 2],
    velocity: [f64; 2],
    position: [f64; 2],
    size: i64,
}

#[derive(Debug, Clone, Copy)]
pub struct ParticleFrame {
    x: i32,
    y: i32,
    size: i32,
    color: Px,
    mode: BlendMode,
}

impl Effect for MovingParticle {
    type Config = MovingParticleConfig;
    type Frame = ParticleFrame;

    const INFO: EffectInfo = EffectInfo {
        key: "render/moving-particle",
        group: Group::Render,
        name: "Moving Particle",
        help: "A dot that springs to a new random spot on every beat.",
        legacy: Some(LegacyId::Builtin(8)),
        reference: rvs_core::Reference::Original("r_parts.cpp"),
        can_have_children: false,
    };

    /// Constructor defaults; the size starts at `size` (`load_config`).
    fn new(c: &MovingParticleConfig, _: &mut SetupCx<'_>) -> Self {
        MovingParticle {
            target: [0.0; 2],
            velocity: [-0.01551, 0.0],
            position: [-0.6, 0.3],
            size: c.size,
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::many_single_char_names,
        clippy::manual_midpoint,
        reason = "the original's casts and names; (a + b) / 2 rounds like C"
    )]
    fn prepare(
        &mut self,
        c: &MovingParticleConfig,
        cx: &mut FrameCx<'_>,
    ) -> Prepared<ParticleFrame> {
        if cx.preinit {
            return Prepared::Passthrough;
        }
        let (w, h) = (i64::from(cx.size.w), i64::from(cx.size.h));
        let ss = (h / 2).min(w * 3 / 8) as f64;
        if cx.beat {
            for t in &mut self.target {
                let r = i32::try_from(cx.rng.next_u15() % 33).unwrap_or(0) - 16;
                *t = f64::from(r as f32 / 48.0);
            }
        }
        for i in 0..2 {
            self.velocity[i] -= 0.004 * (self.position[i] - self.target[i]);
            self.position[i] += self.velocity[i];
            self.velocity[i] *= 0.991;
        }
        let scale = ss * (c.distance as f64 / 32.0);
        let x = (self.position[0] * scale) as i64 + w / 2;
        let y = (self.position[1] * scale) as i64 + h / 2;
        if cx.beat && c.on_beat_size_change {
            self.size = c.on_beat_size;
        }
        let size = self.size;
        self.size = (self.size + c.size) / 2;
        let mode = match c.blend_mode {
            ParticleBlend::Replace => BlendMode::Replace,
            ParticleBlend::Additive => BlendMode::Additive,
            ParticleBlend::FiftyFifty => BlendMode::FiftyFifty,
            ParticleBlend::Default => cx.render.line_blend,
        };
        Prepared::Render(ParticleFrame {
            x: x as i32,
            y: y as i32,
            size: size.min(i64::from(i32::MAX)) as i32,
            color: c.color.into(),
            mode,
        })
    }
}

impl Pixels<Cpu> for MovingParticle {
    type State = ();
    fn create_state(_: &MovingParticleConfig, _: &mut rvs_core::backend::CpuDevice) {}

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the original's casts; indices are clipped"
    )]
    fn render((): &mut (), f: &ParticleFrame, target: &mut CpuTarget<'_>) {
        let (w, h) = (target.size.w.cast_signed(), target.size.h.cast_signed());
        let fb = target.front_mut();
        let mut put = |x: i32, y: i32| {
            let p = &mut fb[(x + y * w) as usize];
            *p = line_blend(f.mode, *p, f.color);
        };
        if f.size <= 1 {
            if (0..w).contains(&f.x) && (0..h).contains(&f.y) {
                put(f.x, f.y);
            }
            return;
        }
        // Disc, one span per row (`r_parts.cpp`).
        let sz = f.size.min(128);
        let md = f64::from(sz * sz) * 0.25;
        let top = f.y - sz / 2;
        for row in 0..sz {
            let y = top + row;
            if !(0..h).contains(&y) {
                continue;
            }
            let yd = f64::from(row) - f64::from(sz) * 0.5;
            let half = ((md - yd * yd).sqrt() + 0.99) as i32;
            let half = half.max(1);
            for x in (f.x - half).max(0)..(f.x + half).min(w) {
                put(x, y);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disc_rows() {
        let size = rvs_core::Size { w: 9, h: 9 };
        let mut front = vec![Px(0); 81];
        let mut back = front.clone();
        let mut buffers: [Option<rvs_core::Image>; 8] = Default::default();
        let f = ParticleFrame {
            x: 4,
            y: 4,
            size: 6,
            color: Px(1),
            mode: BlendMode::Replace,
        };
        MovingParticle::render(
            &mut (),
            &f,
            &mut CpuTarget::new(size, &mut front, &mut back, &mut buffers),
        );
        let rows: Vec<String> = front
            .chunks(9)
            .map(|r| r.iter().map(|p| if p.0 != 0 { '#' } else { '.' }).collect())
            .collect();
        // Spans of half-width ceil(sqrt(9 − yd²) − 0.01), rows 1..=6.
        // Top row: half-width clamped to 1 → span x−1..x+1 (end exclusive).
        assert_eq!(rows[1], "...##....");
        assert_eq!(rows[4], ".######..");
        assert_eq!(rows[0], ".........");
    }
}
