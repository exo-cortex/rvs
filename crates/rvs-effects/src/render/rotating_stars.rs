//! Rotating Stars (original `r_rotstar.cpp`): two five-pointed stars circling
//! the centre; their size follows the strongest spectrum peak (bins 3..14).

#![expect(clippy::approx_constant, reason = "the original uses 3.14159, not π")]

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::ParamSpec;
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Rgb};
use serde::{Deserialize, Serialize};

use crate::codec::Payload;
use crate::render::common::{ColorCycle, Segments, TooManyColors, legacy_colors};
use crate::render::ring::COLORS;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RotatingStarsConfig {
    pub colors: Vec<Rgb>,
}

impl Default for RotatingStarsConfig {
    fn default() -> Self {
        RotatingStarsConfig {
            colors: vec![Rgb {
                r: 255,
                g: 255,
                b: 255,
            }],
        }
    }
}

const SCHEMA: &[ParamSpec] = &[COLORS];
rvs_core::impl_params_via_serde!(RotatingStarsConfig, SCHEMA);

impl RotatingStarsConfig {
    /// `load_config`: colours only (more than 16 → none).
    pub fn from_legacy(data: &[u8]) -> Self {
        RotatingStarsConfig {
            colors: legacy_colors(&mut Payload::new(data), TooManyColors::None),
        }
    }
}

#[derive(Debug, Default)]
pub struct RotatingStars {
    cycle: ColorCycle,
    angle: f64,
}

impl Effect for RotatingStars {
    type Config = RotatingStarsConfig;
    type Frame = Segments;

    const INFO: EffectInfo = EffectInfo {
        key: "render/rotating-stars",
        group: Group::Render,
        name: "Rotating Stars",
        help: "Two stars circling the centre, sized by the spectrum.",
        legacy: Some(LegacyId::Builtin(13)),
        reference: rvs_core::Reference::Original("r_rotstar.cpp"),
        can_have_children: false,
    };

    fn new(_: &RotatingStarsConfig, _: &mut SetupCx<'_>) -> Self {
        RotatingStars::default()
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::many_single_char_names,
        reason = "the original's int conversions and names"
    )]
    fn prepare(&mut self, c: &RotatingStarsConfig, cx: &mut FrameCx<'_>) -> Prepared<Segments> {
        if cx.preinit {
            return Prepared::Passthrough;
        }
        let Some(color) = self.cycle.next(&c.colors) else {
            return Prepared::Passthrough;
        };
        let (w, h) = (
            i32::try_from(cx.size.w).unwrap_or(0),
            i32::try_from(cx.size.h).unwrap_or(0),
        );
        let (wf, hf) = (f64::from(w), f64::from(h));
        let x = (self.angle.cos() * wf / 4.0) as i32;
        let y = (self.angle.sin() * hf / 4.0) as i32;
        let mut lines = Vec::with_capacity(10);
        for (ch, bins) in cx.audio.legacy.spectrum.iter().enumerate() {
            // Strongest local peak in bins 3..14; `visdata` is signed char,
            // so bins above 127 count as negative and never win.
            let spec = |l: usize| i32::from(bins[l].cast_signed());
            let mut s = 0;
            for l in 3..14 {
                if spec(l) > s && spec(l) > spec(l + 1) + 4 && spec(l) > spec(l - 1) + 4 {
                    s = spec(l);
                }
            }
            let (a, b) = if ch == 1 { (-x, -y) } else { (x, y) };
            let vw = wf / 8.0 * f64::from(s + 9) / 88.0;
            let vh = hf / 8.0 * f64::from(s + 9) / 88.0;
            let mut r2 = -self.angle;
            let mut lx = w / 2 + a + (r2.cos() * vw) as i32;
            let mut ly = h / 2 + b + (r2.sin() * vh) as i32;
            r2 += 3.14159 * 4.0 / 5.0;
            for _ in 0..5 {
                let nx = (r2.cos() * vw + f64::from(w / 2 + a)) as i32;
                let ny = (r2.sin() * vh + f64::from(h / 2 + b)) as i32;
                r2 += 3.14159 * 4.0 / 5.0;
                lines.push([lx, ly, nx, ny]);
                (lx, ly) = (nx, ny);
            }
        }
        self.angle += 0.1;
        Prepared::Render(Segments {
            lines,
            color,
            width: i32::from(cx.render.line_width),
            mode: cx.render.line_blend,
        })
    }
}

impl Pixels<Cpu> for RotatingStars {
    type State = ();
    fn create_state(_: &RotatingStarsConfig, _: &mut rvs_core::backend::CpuDevice) {}
    fn render((): &mut (), f: &Segments, t: &mut CpuTarget<'_>) {
        let (w, h) = (t.size.w.cast_signed(), t.size.h.cast_signed());
        f.draw(t.front_mut(), w, h);
    }
}
