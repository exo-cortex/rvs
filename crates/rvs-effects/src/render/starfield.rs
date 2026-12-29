//! Starfield (original `r_stars.cpp`): stars fly toward the viewer; on beats
//! the warp speed can jump and glide back.
//!
//! As in the original, the beat speed-up and the (re)initialisation after a
//! resize also happen on preinit frames, and the star count scales with the
//! frame area (`MulDiv(count, w·h, 512·384)`, at most 4095).

#![expect(clippy::many_single_char_names, reason = "names as in the original")]

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px, Rgb};
use serde::{Deserialize, Serialize};

use crate::codec::Payload;
use crate::render::clear_screen::rgb_from_legacy;
use crate::render::common::{SIMPLE_BLEND, SimpleBlend};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StarfieldConfig {
    pub color: Rgb,
    pub blend_mode: SimpleBlend,
    pub warp_speed: f64,
    /// Stars at 512×384 (scaled with the frame area).
    pub stars: i64,
    pub on_beat: bool,
    pub beat_speed: f64,
    pub beat_duration: i64,
}

impl Default for StarfieldConfig {
    fn default() -> Self {
        StarfieldConfig {
            color: Rgb {
                r: 255,
                g: 255,
                b: 255,
            },
            blend_mode: SimpleBlend::Replace,
            warp_speed: 6.0,
            stars: 350,
            on_beat: false,
            beat_speed: 4.0,
            beat_duration: 15,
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
    SIMPLE_BLEND,
    ParamSpec {
        key: "warp_speed",
        label: "Warp Speed",
        help: None,
        kind: ParamKind::Float {
            min: 0.01,
            max: 50.0,
        },
        group: None,
    },
    ParamSpec {
        key: "stars",
        label: "Stars",
        help: None,
        kind: ParamKind::Int {
            min: 100,
            max: 4095,
        },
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
        key: "beat_speed",
        label: "Beat Speed",
        help: None,
        kind: ParamKind::Float {
            min: 0.01,
            max: 50.0,
        },
        group: None,
    },
    ParamSpec {
        key: "beat_duration",
        label: "Beat Duration",
        help: None,
        kind: ParamKind::Int { min: 1, max: 100 },
        group: None,
    },
];
rvs_core::impl_params_via_serde!(StarfieldConfig, SCHEMA);

impl StarfieldConfig {
    /// `load_config`: enabled, color, blend, blendavg, WarpSpeed (float),
    /// MaxStars_set, onbeat, spdBeat (float), durFrames.
    pub fn from_legacy(data: &[u8]) -> (Self, bool) {
        let mut p = Payload::new(data);
        let d = Self::default();
        let enabled = p.i32().is_none_or(|v| v != 0);
        let color = p.i32().map_or(d.color, rgb_from_legacy);
        let additive = p.i32().is_some_and(|v| v != 0);
        let average = p.i32().is_some_and(|v| v != 0);
        let warp_speed = p.f32().map_or(d.warp_speed, f64::from);
        let stars = p.i32().map_or(d.stars, i64::from);
        let on_beat = p.i32().is_some_and(|v| v != 0);
        let beat_speed = p.f32().map_or(d.beat_speed, f64::from);
        let beat_duration = p.i32().map_or(d.beat_duration, i64::from);
        let c = StarfieldConfig {
            color,
            blend_mode: SimpleBlend::from_flags(additive, average),
            warp_speed,
            stars,
            on_beat,
            beat_speed,
            beat_duration,
        };
        (c, enabled)
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Star {
    x: i32,
    y: i32,
    z: f32,
    speed: f32,
}

#[derive(Debug)]
pub struct Starfield {
    stars: Vec<Star>,
    size: (i32, i32),
    current_speed: f32,
    inc_beat: f32,
    nc: i64,
}

#[derive(Debug, Clone)]
pub struct StarFrame {
    dots: Vec<(usize, Px)>,
    blend: SimpleBlend,
}

/// `BLEND_ADAPT` (`r_stars.cpp:187`): 4-bit lerp, `d` of 16 toward `b`.
fn adapt(a: u32, b: u32, d: u32) -> u32 {
    ((a >> 4) & 0x0f_0f0f)
        .wrapping_mul(16u32.wrapping_sub(d))
        .wrapping_add(((b >> 4) & 0x0f_0f0f).wrapping_mul(d))
}

impl Effect for Starfield {
    type Config = StarfieldConfig;
    type Frame = StarFrame;

    const INFO: EffectInfo = EffectInfo {
        key: "render/starfield",
        group: Group::Render,
        name: "Starfield",
        help: "Stars flying toward the viewer.",
        legacy: Some(LegacyId::Builtin(27)),
        reference: rvs_core::Reference::Original("r_stars.cpp"),
        can_have_children: false,
    };

    #[expect(clippy::cast_possible_truncation, reason = "the original keeps floats")]
    fn new(c: &StarfieldConfig, _: &mut SetupCx<'_>) -> Self {
        Starfield {
            stars: Vec::new(),
            size: (0, 0),
            current_speed: c.warp_speed as f32,
            inc_beat: 0.0,
            nc: 0,
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss,
        reason = "the original's int/float conversions"
    )]
    fn prepare(&mut self, c: &StarfieldConfig, cx: &mut FrameCx<'_>) -> Prepared<StarFrame> {
        let (w, h) = (
            i32::try_from(cx.size.w).unwrap_or(0),
            i32::try_from(cx.size.h).unwrap_or(0),
        );
        let (warp, beat_speed) = (c.warp_speed as f32, c.beat_speed as f32);
        if c.on_beat && cx.beat {
            self.current_speed = beat_speed;
            self.inc_beat = (warp - self.current_speed) / c.beat_duration as f32;
            self.nc = c.beat_duration;
        }
        let (xoff, yoff) = (w / 2, h / 2);
        let mut rand = |m: i32| {
            if m > 0 {
                cx.rng.next_u15().cast_signed() % m
            } else {
                0
            }
        };
        if self.size != (w, h) {
            self.size = (w, h);
            // MulDiv rounds to nearest.
            let n = (c.stars * i64::from(w) * i64::from(h) + 512 * 384 / 2) / (512 * 384);
            self.stars = (0..n.clamp(0, 4095))
                .map(|_| {
                    let x = rand(w) - xoff;
                    let y = rand(h) - yoff;
                    let z = rand(255) as f32;
                    let speed = (rand(9) + 1) as f32 / 10.0;
                    Star { x, y, z, speed }
                })
                .collect();
        }
        if cx.preinit {
            return Prepared::Passthrough;
        }
        let color = Px::from(c.color).0;
        let mut dots = Vec::with_capacity(self.stars.len());
        for s in &mut self.stars {
            let zi = s.z as i32;
            let visible = zi > 0 && {
                let nx = (s.x << 7) / zi + xoff;
                let ny = (s.y << 7) / zi + yoff;
                if nx > 0 && nx < w && ny > 0 && ny < h {
                    let v = ((255 - zi) as f32 * s.speed) as i32;
                    let grey = (v | (v << 8) | (v << 16)).cast_unsigned();
                    let px = if color == 0xff_ffff {
                        grey
                    } else {
                        adapt(grey, color, (v >> 4).cast_unsigned())
                    };
                    dots.push(((ny * w + nx) as usize, Px(px)));
                    s.z -= s.speed * self.current_speed;
                    true
                } else {
                    false
                }
            };
            if !visible {
                s.x = rand(w) - xoff;
                s.y = rand(h) - yoff;
                s.z = 255.0;
            }
        }
        if self.nc == 0 {
            self.current_speed = warp;
        } else {
            self.current_speed = (self.current_speed + self.inc_beat).max(0.0);
            self.nc -= 1;
        }
        Prepared::Render(StarFrame {
            dots,
            blend: c.blend_mode,
        })
    }
}

impl Pixels<Cpu> for Starfield {
    type State = ();
    fn create_state(_: &StarfieldConfig, _: &mut rvs_core::backend::CpuDevice) {}
    fn render((): &mut (), f: &StarFrame, t: &mut CpuTarget<'_>) {
        let fb = t.front_mut();
        for &(i, c) in &f.dots {
            if let Some(p) = fb.get_mut(i) {
                *p = f.blend.apply(*p, c);
            }
        }
    }
}
