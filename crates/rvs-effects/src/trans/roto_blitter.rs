//! Roto Blitter (original `r_rotblit.cpp`): rotates and zooms the frame
//! (wrapping at the edges); on beats the rotation can reverse (smoothly)
//! and the zoom can jump.

#![expect(
    clippy::many_single_char_names,
    clippy::similar_names,
    reason = "names as in the original (ds_dx, dt_dx, ds_dy, dt_dy, …)"
)]

use std::f64::consts::PI;

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared};
use serde::{Deserialize, Serialize};

use crate::blend::{avg, blend4_16_mmx};
use crate::codec::Payload;
use crate::eel::x86_int;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[expect(clippy::struct_excessive_bools, reason = "the original's flags")]
pub struct RotoBlitterConfig {
    /// 0..=256, 31 = no zoom.
    pub zoom: i64,
    /// 0..=64, 32 = no rotation.
    pub rotation: i64,
    pub blend: bool,
    pub on_beat_reverse: bool,
    /// How slowly the reversal turns (0 = instantly).
    pub reverse_speed: i64,
    pub beat_zoom: i64,
    pub on_beat_zoom: bool,
    pub subpixel: bool,
}

impl Default for RotoBlitterConfig {
    fn default() -> Self {
        RotoBlitterConfig {
            zoom: 31,
            rotation: 31,
            blend: false,
            on_beat_reverse: false,
            reverse_speed: 0,
            beat_zoom: 31,
            on_beat_zoom: false,
            subpixel: true,
        }
    }
}

const fn flag(key: &'static str, label: &'static str) -> ParamSpec {
    ParamSpec {
        key,
        label,
        help: None,
        kind: ParamKind::Bool,
        group: None,
    }
}
const SCHEMA: &[ParamSpec] = &[
    ParamSpec {
        key: "zoom",
        label: "Zoom",
        help: None,
        kind: ParamKind::Int { min: 0, max: 256 },
        group: None,
    },
    ParamSpec {
        key: "rotation",
        label: "Rotation",
        help: None,
        kind: ParamKind::Int { min: 0, max: 64 },
        group: None,
    },
    flag("blend", "Blend"),
    flag("on_beat_reverse", "Reverse On Beat"),
    ParamSpec {
        key: "reverse_speed",
        label: "Reverse Speed",
        help: None,
        kind: ParamKind::Int { min: 0, max: 8 },
        group: None,
    },
    ParamSpec {
        key: "beat_zoom",
        label: "Beat Zoom",
        help: None,
        kind: ParamKind::Int { min: 0, max: 256 },
        group: None,
    },
    flag("on_beat_zoom", "Zoom On Beat"),
    flag("subpixel", "Bilinear Filtering"),
];
rvs_core::impl_params_via_serde!(RotoBlitterConfig, SCHEMA);

impl RotoBlitterConfig {
    /// `load_config`: zoom_scale, rot_dir, blend, beatch, beatch_speed,
    /// zoom_scale2, beatch_scale, subpixel (missing → off).
    pub fn from_legacy(data: &[u8]) -> Self {
        let mut p = Payload::new(data);
        let d = Self::default();
        let mut int = |v: i64| p.i32().map_or(v, i64::from);
        let zoom = int(d.zoom);
        let rotation = int(d.rotation);
        let blend = int(0) != 0;
        let on_beat_reverse = int(0) != 0;
        let reverse_speed = int(0);
        let beat_zoom = int(d.beat_zoom);
        let on_beat_zoom = int(0) != 0;
        let subpixel = int(0) != 0;
        RotoBlitterConfig {
            zoom,
            rotation,
            blend,
            on_beat_reverse,
            reverse_speed,
            beat_zoom,
            on_beat_zoom,
            subpixel,
        }
    }
}

#[derive(Debug)]
pub struct RotoBlitter {
    rot_rev: f64,
    rot_rev_pos: f64,
    scale_fpos: i64,
}

#[derive(Debug, Clone, Copy)]
pub struct RotoFrame {
    ds_dx: i32,
    dt_dx: i32,
    ds_dy: i32,
    dt_dy: i32,
    blend: bool,
    subpixel: bool,
}

impl Effect for RotoBlitter {
    type Config = RotoBlitterConfig;
    type Frame = RotoFrame;

    const INFO: EffectInfo = EffectInfo {
        key: "trans/roto-blitter",
        group: Group::Trans,
        name: "Roto Blitter",
        help: "Rotates and zooms the image.",
        legacy: Some(LegacyId::Builtin(9)),
        reference: rvs_core::Reference::Original("r_rotblit.cpp"),
        can_have_children: false,
    };

    fn new(c: &RotoBlitterConfig, _: &mut SetupCx<'_>) -> Self {
        RotoBlitter {
            rot_rev: 1.0,
            rot_rev_pos: 1.0,
            scale_fpos: c.zoom,
        }
    }

    #[expect(clippy::cast_precision_loss, reason = "small ints")]
    fn prepare(&mut self, c: &RotoBlitterConfig, cx: &mut FrameCx<'_>) -> Prepared<RotoFrame> {
        if cx.preinit {
            return Prepared::Passthrough;
        }
        if cx.beat && c.on_beat_reverse {
            self.rot_rev = -self.rot_rev;
        }
        if !c.on_beat_reverse {
            self.rot_rev = 1.0;
        }
        self.rot_rev_pos +=
            (1.0 / (1.0 + c.reverse_speed as f64 * 4.0)) * (self.rot_rev - self.rot_rev_pos);
        if self.rot_rev_pos > self.rot_rev && self.rot_rev > 0.0 {
            self.rot_rev_pos = self.rot_rev;
        }
        if self.rot_rev_pos < self.rot_rev && self.rot_rev < 0.0 {
            self.rot_rev_pos = self.rot_rev;
        }
        if cx.beat && c.on_beat_zoom {
            self.scale_fpos = c.beat_zoom;
        }
        let f_val = if c.zoom < c.beat_zoom {
            let f = self.scale_fpos.max(c.zoom);
            if self.scale_fpos > c.zoom {
                self.scale_fpos -= 3;
            }
            f
        } else {
            let f = self.scale_fpos.min(c.zoom);
            if self.scale_fpos < c.zoom {
                self.scale_fpos += 3;
            }
            f
        };
        let zoom = 1.0 + (f_val - 31) as f64 / 31.0;
        let theta = (c.rotation - 32) as f64 * self.rot_rev_pos;
        let cs = (theta * PI / 180.0).cos() * zoom;
        let sn = (theta * PI / 180.0).sin() * zoom;
        let (ds_dx, dt_dy) = (x86_int(cs * 65536.0), x86_int(cs * 65536.0));
        let (ds_dy, dt_dx) = (x86_int(sn * 65536.0).wrapping_neg(), x86_int(sn * 65536.0));
        Prepared::Render(RotoFrame {
            ds_dx,
            dt_dx,
            ds_dy,
            dt_dy,
            blend: c.blend,
            subpixel: c.subpixel,
        })
    }
}

impl Pixels<Cpu> for RotoBlitter {
    type State = ();
    fn create_state(_: &RotoBlitterConfig, _: &mut rvs_core::backend::CpuDevice) {}

    #[expect(
        clippy::cast_sign_loss,
        clippy::cast_possible_wrap,
        reason = "16.16 positions as in the original"
    )]
    fn render((): &mut (), f: &RotoFrame, target: &mut CpuTarget<'_>) {
        let (w, h) = (target.size.w as i32, target.size.h as i32);
        let wu = w as usize;
        let (src, dst) = target.src_dst();
        let (ds_dx, dt_dx, ds_dy, dt_dy) = (f.ds_dx, f.dt_dx, f.ds_dy, f.dt_dy);
        let mut sstart = (-(((w - 1) / 2)
            .wrapping_mul(ds_dx)
            .wrapping_add(((h - 1) / 2).wrapping_mul(ds_dy))))
        .wrapping_add((w - 1).wrapping_mul(32768 + (1 << 20)));
        let mut tstart = (-(((w - 1) / 2)
            .wrapping_mul(dt_dx)
            .wrapping_add(((h - 1) / 2).wrapping_mul(dt_dy))))
        .wrapping_add((h - 1).wrapping_mul(32768 + (1 << 20)));
        let (ds, dt) = ((w - 1) << 16, (h - 1) << 16);
        // Too much zoom: the original writes nothing but still swaps.
        let skip = ds_dx <= -ds || ds_dx >= ds || dt_dx <= -dt || dt_dx >= dt;
        if !skip && ds > 0 && dt > 0 {
            let (mut s, mut t) = (sstart, tstart);
            let mut o = 0usize;
            for _ in 0..h {
                s %= ds;
                t %= dt;
                if s < 0 {
                    s += ds;
                }
                if t < 0 {
                    t += dt;
                }
                for _ in 0..w {
                    if ds_dx <= 0 {
                        if s < 0 {
                            s += ds;
                        }
                    } else if s >= ds {
                        s -= ds;
                    }
                    if dt_dx <= 0 {
                        if t < 0 {
                            t += dt;
                        }
                    } else if t >= dt {
                        t -= dt;
                    }
                    let i = (s >> 16) as usize + (t >> 16) as usize * wu;
                    let moved = if f.subpixel {
                        blend4_16_mmx(src, i, wu, s, t)
                    } else {
                        src[i]
                    };
                    dst[o] = if f.blend { avg(src[o], moved) } else { moved };
                    o += 1;
                    s += ds_dx;
                    t += dt_dx;
                }
                sstart = sstart.wrapping_add(ds_dy);
                tstart = tstart.wrapping_add(dt_dy);
                (s, t) = (sstart, tstart);
            }
        }
        target.swap();
    }
}
