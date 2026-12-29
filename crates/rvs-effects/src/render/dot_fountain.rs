//! Dot Fountain (original `r_dotfnt.cpp`): a ring of 30 dots is launched each
//! frame with a speed from the waveform (more on beats); 256 generations fly
//! up, out and fall back, seen through a rotating camera.

#![expect(clippy::approx_constant, reason = "the original uses 3.14159, not π")]

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px, Rgb};
use serde::{Deserialize, Serialize};

use crate::codec::Payload;
use crate::matrix::{dot_camera, project};
use crate::render::clear_screen::rgb_from_legacy;
use crate::render::common::{DOT_COLORS, Dots, color_tab5};

const DIV: usize = 30;
const HEIGHT: usize = 256;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DotFountainConfig {
    /// Degrees per frame ×5.
    pub rotation_speed: i64,
    /// Camera tilt in degrees.
    pub angle: i64,
    /// Starting rotation in degrees (the original saves the current one).
    pub rotation: f64,
    /// Five colours, from slow (bottom) to fast (top).
    pub colors: Vec<Rgb>,
}

impl Default for DotFountainConfig {
    fn default() -> Self {
        DotFountainConfig {
            rotation_speed: 16,
            angle: -20,
            rotation: 0.0,
            colors: DOT_COLORS.map(rgb_from_legacy).to_vec(),
        }
    }
}

pub(crate) const DOT_SCHEMA: &[ParamSpec] = &[
    ParamSpec {
        key: "rotation_speed",
        label: "Rotation",
        help: None,
        kind: ParamKind::Int { min: -50, max: 50 },
        group: None,
    },
    ParamSpec {
        key: "angle",
        label: "Angle",
        help: None,
        kind: ParamKind::Int { min: -90, max: 91 },
        group: None,
    },
    ParamSpec {
        key: "rotation",
        label: "Start Rotation",
        help: None,
        kind: ParamKind::Float {
            min: 0.0,
            max: 360.0,
        },
        group: None,
    },
    ParamSpec {
        key: "colors",
        label: "Colors",
        help: None,
        kind: ParamKind::List {
            item: &[ParamSpec {
                key: "color",
                label: "Color",
                help: None,
                kind: ParamKind::Color,
                group: None,
            }],
            min_len: 5,
            max_len: 5,
        },
        group: None,
    },
];
rvs_core::impl_params_via_serde!(DotFountainConfig, DOT_SCHEMA);

/// `load_config` of Dot Fountain and Dot Plane: rotvel, 5 colours, angle, r·32.
pub(crate) fn dot_legacy(data: &[u8]) -> DotFountainConfig {
    let mut p = Payload::new(data);
    let mut c = DotFountainConfig::default();
    if let Some(v) = p.i32() {
        c.rotation_speed = i64::from(v);
    }
    for color in &mut c.colors {
        if let Some(v) = p.i32() {
            *color = rgb_from_legacy(v);
        }
    }
    if let Some(v) = p.i32() {
        c.angle = i64::from(v);
    }
    if let Some(v) = p.i32() {
        c.rotation = f64::from(v) / 32.0;
    }
    c
}

impl DotFountainConfig {
    pub fn from_legacy(data: &[u8]) -> Self {
        dot_legacy(data)
    }
}

/// `r += rotvel/5`, wrapped to 0..360.
#[expect(clippy::cast_precision_loss, reason = "small ints")]
pub(crate) fn spin(r: &mut f32, rotation_speed: i64) {
    *r += rotation_speed as f32 / 5.0;
    if *r >= 360.0 {
        *r -= 360.0;
    }
    if *r < 0.0 {
        *r += 360.0;
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct FountainPoint {
    r: f32,
    dr: f32,
    h: f32,
    dh: f32,
    ax: f32,
    ay: f32,
    c: Px,
}

#[derive(Debug)]
pub struct DotFountain {
    points: Vec<[FountainPoint; DIV]>,
    r: f32,
}

impl Effect for DotFountain {
    type Config = DotFountainConfig;
    type Frame = Dots;

    const INFO: EffectInfo = EffectInfo {
        key: "render/dot-fountain",
        group: Group::Render,
        name: "Dot Fountain",
        help: "A rotating fountain of dots driven by the waveform.",
        legacy: Some(LegacyId::Builtin(19)),
        reference: rvs_core::Reference::Original("r_dotfnt.cpp"),
        can_have_children: false,
    };

    #[expect(
        clippy::cast_possible_truncation,
        reason = "the original keeps r as float"
    )]
    fn new(c: &DotFountainConfig, _: &mut SetupCx<'_>) -> Self {
        DotFountain {
            points: vec![[FountainPoint::default(); DIV]; HEIGHT],
            r: c.rotation as f32,
        }
    }

    #[expect(clippy::cast_precision_loss, reason = "the original's float math")]
    fn prepare(&mut self, c: &DotFountainConfig, cx: &mut FrameCx<'_>) -> Prepared<Dots> {
        if cx.preinit {
            return Prepared::Passthrough;
        }
        let tab = color_tab5(&c.colors);
        let m = dot_camera(self.r, c.angle as f32);
        let pb = self.points[0];
        // Move every generation one row up and advance it.
        for fo in (0..HEIGHT - 1).rev() {
            let booga = 1.3 / (fo as f32 + 100.0);
            for p in 0..DIV {
                let mut q = self.points[fo][p];
                q.r += q.dr;
                q.dh += 0.05;
                q.dr += booga;
                q.h += q.dh;
                self.points[fo + 1][p] = q;
            }
        }
        // New ring from the left waveform.
        let wave = &cx.audio.legacy.waveform[0];
        for p in 0..DIV {
            let mut t = i32::from(wave[p].cast_unsigned() ^ 128);
            t = t * 5 / 4 - 64;
            if cx.beat {
                t += 128;
            }
            t = t.min(255);
            let out = &mut self.points[0][p];
            out.r = 1.0;
            let dr = (t as f32 / 200.0).abs() + 1.0;
            out.h = 250.0;
            // (out.dh − in.dh) is always 0: row 0 still holds what pb copied.
            out.dh = -dr * (100.0 + (out.dh - pb[p].dh)) / 100.0 * 2.8;
            // t/4 can go down to −16; the original then reads before its
            // colour table (deviations.md). Clamped to 0 here.
            out.c = tab[usize::try_from((t / 4).min(63)).unwrap_or(0)];
            let a = p as f32 * 3.14159 * 2.0 / DIV as f32;
            out.ax = a.sin();
            out.ay = a.cos();
            out.dr = 0.0;
        }
        let (w, h) = (
            i32::try_from(cx.size.w).unwrap_or(0),
            i32::try_from(cx.size.h).unwrap_or(0),
        );
        let dots = self
            .points
            .iter()
            .flatten()
            .filter_map(|q| project(&m, (q.ax * q.r, q.h, q.ay * q.r), w, h).map(|i| (i, q.c)))
            .collect();
        spin(&mut self.r, c.rotation_speed);
        Prepared::Render(Dots {
            dots,
            mode: cx.render.line_blend,
        })
    }
}

impl Pixels<Cpu> for DotFountain {
    type State = ();
    fn create_state(_: &DotFountainConfig, _: &mut rvs_core::backend::CpuDevice) {}
    fn render((): &mut (), f: &Dots, t: &mut CpuTarget<'_>) {
        f.draw(t.front_mut());
    }
}
