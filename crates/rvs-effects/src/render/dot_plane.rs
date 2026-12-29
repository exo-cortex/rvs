//! Dot Plane (original `r_dotpln.cpp`): a 64×64 grid of dots; each frame the
//! spectrum enters as a new front row (height and colour), older rows move
//! back and their heights bounce under gravity. Rotating camera; drawn back
//! to front.

#![expect(clippy::many_single_char_names, reason = "names as in the original")]

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px};

use crate::matrix::{dot_camera, project};
use crate::render::common::{Dots, color_tab5};
use crate::render::dot_fountain::{DotFountainConfig, spin};

const N: usize = 64;

/// Same settings as Dot Fountain.
pub type DotPlaneConfig = DotFountainConfig;

#[derive(Debug)]
pub struct DotPlane {
    heights: Vec<f32>,
    velocities: Vec<f32>,
    colors: Vec<Px>,
    r: f32,
}

impl Effect for DotPlane {
    type Config = DotPlaneConfig;
    type Frame = Dots;

    const INFO: EffectInfo = EffectInfo {
        key: "render/dot-plane",
        group: Group::Render,
        name: "Dot Plane",
        help: "A rotating plane of dots, the spectrum flowing across it.",
        legacy: Some(LegacyId::Builtin(1)),
        reference: rvs_core::Reference::Original("r_dotpln.cpp"),
        can_have_children: false,
    };

    #[expect(
        clippy::cast_possible_truncation,
        reason = "the original keeps r as float"
    )]
    fn new(c: &DotPlaneConfig, _: &mut SetupCx<'_>) -> Self {
        DotPlane {
            heights: vec![0.0; N * N],
            velocities: vec![0.0; N * N],
            colors: vec![Px(0); N * N],
            r: c.rotation as f32,
        }
    }

    #[expect(clippy::cast_precision_loss, reason = "the original's float math")]
    fn prepare(&mut self, c: &DotPlaneConfig, cx: &mut FrameCx<'_>) -> Prepared<Dots> {
        if cx.preinit {
            return Prepared::Passthrough;
        }
        let tab = color_tab5(&c.colors);
        let m = dot_camera(self.r, c.angle as f32);
        let front: Vec<f32> = self.heights[..N].to_vec();
        // Rows shift from t to t+N (back to front order as in the original).
        for fo in 0..N {
            let o = (N - 1 - fo) * N; // = t + N with t = (N − (fo+2))·N
            if fo == N - 1 {
                let spec = &cx.audio.legacy.spectrum[0];
                for p in 0..N {
                    let t = spec[p * 3].max(spec[p * 3 + 1]).max(spec[p * 3 + 2]);
                    self.heights[o + p] = f32::from(t);
                    self.colors[o + p] = tab[usize::from(t >> 2).min(63)];
                    self.velocities[o + p] = (self.heights[o + p] - front[p]) / 90.0;
                }
            } else {
                let i = o - N;
                for p in 0..N {
                    let h = (self.heights[i + p] + self.velocities[i + p]).max(0.0);
                    self.heights[o + p] = h;
                    self.velocities[o + p] = self.velocities[i + p] - 0.15 * (h / 255.0);
                    self.colors[o + p] = self.colors[i + p];
                }
            }
        }
        let (w, h) = (
            i32::try_from(cx.size.w).unwrap_or(0),
            i32::try_from(cx.size.h).unwrap_or(0),
        );
        let r = self.r;
        let mut dots = Vec::with_capacity(N * N);
        for fo in 0..N {
            let f = if r < 90.0 || r > 270.0 {
                N - fo - 1
            } else {
                fo
            };
            let mut dw = 350.0 / N as f32;
            let mut x = -(N as f32 * 0.5) * dw;
            let q = (f as f32 - N as f32 * 0.5) * dw;
            let reverse = r < 180.0;
            if reverse {
                dw = -dw;
                x = -x + dw;
            }
            for k in 0..N {
                let p = if reverse { N - 1 - k } else { k };
                let idx = f * N + p;
                if let Some(i) = project(&m, (x, 64.0 - self.heights[idx], q), w, h) {
                    dots.push((i, self.colors[idx]));
                }
                x += dw;
            }
        }
        spin(&mut self.r, c.rotation_speed);
        Prepared::Render(Dots {
            dots,
            mode: cx.render.line_blend,
        })
    }
}

impl Pixels<Cpu> for DotPlane {
    type State = ();
    fn create_state(_: &DotPlaneConfig, _: &mut rvs_core::backend::CpuDevice) {}
    fn render((): &mut (), f: &Dots, t: &mut CpuTarget<'_>) {
        f.draw(t.front_mut());
    }
}
