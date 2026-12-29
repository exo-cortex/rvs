//! Interferences (original `r_interf.cpp`): sums 1..8 shifted copies of the
//! frame (points on a rotating circle), each weighted by `alpha`; on beats
//! distance, alpha and rotation speed swing to second values and back.
//! With 3 or 6 points and "RGB", each copy contributes one channel.

#![expect(clippy::many_single_char_names, reason = "names as in the original")]

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px};
use serde::{Deserialize, Serialize};

use crate::blend::{avg, blend_table, line_blend};
use crate::codec::Payload;
use crate::render::common::{SIMPLE_BLEND, SimpleBlend};

/// The original's `#define PI 3.14159`.
#[expect(clippy::approx_constant, reason = "the original's value, not π")]
const PI: f32 = 3.14159;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InterferencesConfig {
    pub points: i64,
    /// Starting rotation, 0..255 = one turn.
    pub rotation: i64,
    pub distance: i64,
    pub alpha: i64,
    pub rotation_speed: i64,
    pub blend_mode: SimpleBlend,
    pub beat_distance: i64,
    pub beat_alpha: i64,
    pub beat_rotation_speed: i64,
    /// One channel per copy with 3 or 6 points.
    pub rgb: bool,
    pub on_beat: bool,
    /// How fast the beat swing runs (radians of a half sine per frame).
    pub speed: f64,
}

impl Default for InterferencesConfig {
    fn default() -> Self {
        InterferencesConfig {
            points: 2,
            rotation: 0,
            distance: 10,
            alpha: 128,
            rotation_speed: 0,
            blend_mode: SimpleBlend::Replace,
            beat_distance: 32,
            beat_alpha: 192,
            beat_rotation_speed: 25,
            rgb: true,
            on_beat: true,
            speed: 0.2,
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
    int("points", "Points", 0, 8),
    int("rotation", "Rotation", 0, 255),
    int("distance", "Distance", 1, 64),
    int("alpha", "Alpha", 1, 255),
    int("rotation_speed", "Rotation Speed", -32, 32),
    SIMPLE_BLEND,
    int("beat_distance", "Beat Distance", 1, 64),
    int("beat_alpha", "Beat Alpha", 1, 255),
    int("beat_rotation_speed", "Beat Rotation Speed", -32, 32),
    ParamSpec {
        key: "rgb",
        label: "Separate RGB",
        help: None,
        kind: ParamKind::Bool,
        group: None,
    },
    ParamSpec {
        key: "on_beat",
        label: "On Beat",
        help: None,
        kind: ParamKind::Bool,
        group: None,
    },
    ParamSpec {
        key: "speed",
        label: "Speed",
        help: None,
        kind: ParamKind::Float {
            min: 0.01,
            max: 1.28,
        },
        group: None,
    },
];
rvs_core::impl_params_via_serde!(InterferencesConfig, SCHEMA);

impl InterferencesConfig {
    /// `load_config`: enabled, nPoints, rotation, distance, alpha,
    /// rotationinc, blend, blendavg, distance2, alpha2, rotationinc2, rgb,
    /// onbeat, speed (float).
    pub fn from_legacy(data: &[u8]) -> (Self, bool) {
        let mut p = Payload::new(data);
        let d = Self::default();
        let enabled = p.i32().is_none_or(|v| v != 0);
        let mut i = |v: i64| p.i32().map_or(v, i64::from);
        let points = i(d.points);
        let rotation = i(d.rotation);
        let distance = i(d.distance);
        let alpha = i(d.alpha);
        let rotation_speed = i(d.rotation_speed);
        let (additive, average) = (i(0) != 0, i(0) != 0);
        let beat_distance = i(d.beat_distance);
        let beat_alpha = i(d.beat_alpha);
        let beat_rotation_speed = i(d.beat_rotation_speed);
        let rgb = i(1) != 0;
        let on_beat = i(1) != 0;
        let speed = p.f32().map_or(d.speed, f64::from);
        let c = InterferencesConfig {
            points,
            rotation,
            distance,
            alpha,
            rotation_speed,
            blend_mode: SimpleBlend::from_flags(additive, average),
            beat_distance,
            beat_alpha,
            beat_rotation_speed,
            rgb,
            on_beat,
            speed,
        };
        (c, enabled)
    }
}

#[derive(Debug)]
pub struct Interferences {
    rotation: i64,
    status: f32,
}

#[derive(Debug, Clone)]
pub struct InterfFrame {
    points: Vec<(i32, i32)>,
    alpha: usize,
    rgb: bool,
    blend: SimpleBlend,
}

impl Effect for Interferences {
    type Config = InterferencesConfig;
    type Frame = InterfFrame;

    const INFO: EffectInfo = EffectInfo {
        key: "trans/interferences",
        group: Group::Trans,
        name: "Interferences",
        help: "Overlays shifted copies of the image.",
        legacy: Some(LegacyId::Builtin(41)),
        reference: rvs_core::Reference::Original("r_interf.cpp"),
        can_have_children: false,
    };

    fn new(c: &InterferencesConfig, _: &mut SetupCx<'_>) -> Self {
        Interferences {
            rotation: c.rotation,
            status: PI,
        }
    }

    #[expect(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        reason = "the original's float maths"
    )]
    fn prepare(&mut self, c: &InterferencesConfig, cx: &mut FrameCx<'_>) -> Prepared<InterfFrame> {
        if cx.preinit || c.points <= 0 {
            return Prepared::Passthrough;
        }
        let pnts = c.points.min(8);
        let angle = (2.0 * f64::from(PI)) as f32 / pnts as f32;
        if c.on_beat && cx.beat && self.status >= PI {
            self.status = 0.0;
        }
        let s = f64::from(self.status).sin() as f32;
        let lerp = |a: i64, b: i64| a + i64::from(((b - a) as f32 * s) as i32);
        let rot_inc = lerp(c.rotation_speed, c.beat_rotation_speed);
        let alpha = lerp(c.alpha, c.beat_alpha);
        let distance = lerp(c.distance, c.beat_distance);
        let mut a = self.rotation as f32 / 255.0 * PI * 2.0;
        let points = (0..pnts)
            .map(|_| {
                let p = (
                    (f64::from(a).cos() * distance as f64) as i32,
                    (f64::from(a).sin() * distance as f64) as i32,
                );
                a += angle;
                p
            })
            .collect();
        self.rotation += rot_inc;
        if self.rotation > 255 {
            self.rotation -= 255;
        }
        if self.rotation < -255 {
            self.rotation += 255;
        }
        self.status = (self.status + c.speed as f32).min(PI);
        if self.status < -PI {
            self.status = PI;
        }
        // alpha outside 0..=255 indexes outside g_blendtable in the original.
        let alpha = usize::try_from(alpha.clamp(0, 255)).unwrap_or(0);
        Prepared::Render(InterfFrame {
            points,
            alpha,
            rgb: c.rgb,
            blend: c.blend_mode,
        })
    }
}

impl Pixels<Cpu> for Interferences {
    type State = ();
    fn create_state(_: &InterferencesConfig, _: &mut rvs_core::backend::CpuDevice) {}

    #[expect(
        clippy::cast_sign_loss,
        clippy::cast_possible_wrap,
        reason = "frame sizes"
    )]
    fn render((): &mut (), f: &InterfFrame, target: &mut CpuTarget<'_>) {
        let (w, h) = (target.size.w as i32, target.size.h as i32);
        let bt = &blend_table()[f.alpha];
        let (src, dst) = target.src_dst();
        let n = f.points.len();
        let rgb = f.rgb && (n == 3 || n == 6);
        let mut o = 0usize;
        for y in 0..h {
            for x in 0..w {
                let mut sum = [0u32; 3];
                for (k, &(px, py)) in f.points.iter().enumerate() {
                    let (xp, yp) = (x - px, y - py);
                    if !(0..w).contains(&xp) || !(0..h).contains(&yp) {
                        continue;
                    }
                    let pix = src[(yp * w + xp) as usize].0;
                    let ch = |s: u32| u32::from(bt[((pix >> s) & 0xff) as usize]);
                    if rgb {
                        sum[k % 3] += ch(8 * (k % 3) as u32);
                    } else {
                        for (c, s) in sum.iter_mut().zip([0, 8, 16]) {
                            *c += ch(s);
                        }
                    }
                }
                let [r, g, b] = sum.map(|v| v.min(255));
                dst[o] = Px(r | g << 8 | b << 16);
                o += 1;
            }
        }
        match f.blend {
            SimpleBlend::Replace => target.swap(),
            blend => {
                // MMX / unrolled by 4: the last n % 4 pixels keep the frame.
                let (fb, out, _) = target.front_back_buffers();
                let m = fb.len() / 4 * 4;
                for (p, &d) in fb[..m].iter_mut().zip(&out[..m]) {
                    *p = if blend == SimpleBlend::FiftyFifty {
                        avg(*p, d)
                    } else {
                        line_blend(rvs_core::BlendMode::Additive, d, *p)
                    };
                }
            }
        }
    }
}
