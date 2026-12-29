//! Blitter Feedback (original `r_blit.cpp`): zooms the frame in (scale < 32,
//! redrawn into the back buffer) or out (scale > 32, a shrunk copy pasted
//! into the centre of the frame); on beats it can jump to a second scale.
//!
//! Zooming in writes through one running output position like the
//! original: `w/4·4` pixels per row (`w/2·2` with bilinear, then back by
//! `w` and `w/4·4` again when blending), so rows drift when `w` isn't a
//! multiple of 4; the unwritten rest keeps the old back buffer.

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px};
use serde::{Deserialize, Serialize};

use crate::blend::{avg, blend4_mmx};
use crate::codec::Payload;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BlitterFeedbackConfig {
    /// 0..=256: below 32 zooms in, above 32 zooms out.
    pub zoom: i64,
    pub beat_zoom: i64,
    /// 50/50 with the frame.
    pub blend: bool,
    pub on_beat: bool,
    pub subpixel: bool,
}

impl Default for BlitterFeedbackConfig {
    fn default() -> Self {
        BlitterFeedbackConfig {
            zoom: 30,
            beat_zoom: 30,
            blend: false,
            on_beat: false,
            subpixel: true,
        }
    }
}

const ZOOM: ParamKind = ParamKind::Int { min: 0, max: 256 };
const SCHEMA: &[ParamSpec] = &[
    ParamSpec {
        key: "zoom",
        label: "Zoom",
        help: None,
        kind: ZOOM,
        group: None,
    },
    ParamSpec {
        key: "beat_zoom",
        label: "Beat Zoom",
        help: None,
        kind: ZOOM,
        group: None,
    },
    ParamSpec {
        key: "blend",
        label: "Blend",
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
        key: "subpixel",
        label: "Bilinear Filtering",
        help: None,
        kind: ParamKind::Bool,
        group: None,
    },
];
rvs_core::impl_params_via_serde!(BlitterFeedbackConfig, SCHEMA);

impl BlitterFeedbackConfig {
    /// `load_config`: scale, scale2, blend, beatch, subpixel (missing → off).
    pub fn from_legacy(data: &[u8]) -> Self {
        let mut p = Payload::new(data);
        let d = Self::default();
        let mut int = |v: i64| p.i32().map_or(v, i64::from);
        let zoom = int(d.zoom);
        let beat_zoom = int(d.beat_zoom);
        let blend = int(0) != 0;
        let on_beat = int(0) != 0;
        let subpixel = int(0) != 0;
        BlitterFeedbackConfig {
            zoom,
            beat_zoom,
            blend,
            on_beat,
            subpixel,
        }
    }
}

#[derive(Debug)]
pub struct BlitterFeedback {
    fpos: i64,
}

impl Effect for BlitterFeedback {
    type Config = BlitterFeedbackConfig;
    type Frame = (i32, bool, bool);

    const INFO: EffectInfo = EffectInfo {
        key: "trans/blitter-feedback",
        group: Group::Trans,
        name: "Blitter Feedback",
        help: "Zooms the image in or out.",
        legacy: Some(LegacyId::Builtin(4)),
        reference: rvs_core::Reference::Original("r_blit.cpp"),
        can_have_children: false,
    };

    fn new(c: &BlitterFeedbackConfig, _: &mut SetupCx<'_>) -> Self {
        BlitterFeedback { fpos: c.zoom }
    }

    fn prepare(
        &mut self,
        c: &BlitterFeedbackConfig,
        cx: &mut FrameCx<'_>,
    ) -> Prepared<Self::Frame> {
        if cx.preinit {
            return Prepared::Passthrough;
        }
        if cx.beat && c.on_beat {
            self.fpos = c.beat_zoom;
        }
        let f = if c.zoom < c.beat_zoom {
            let f = self.fpos.max(c.zoom);
            self.fpos = self.fpos.saturating_sub(3);
            f
        } else {
            let f = self.fpos.min(c.zoom);
            self.fpos = self.fpos.saturating_add(3);
            f
        };
        match i32::try_from(f.max(0)) {
            Ok(32) | Err(_) => Prepared::Passthrough,
            Ok(f) => Prepared::Render((f, c.blend, c.subpixel)),
        }
    }
}

/// Write at a running position; the original writes outside the buffer
/// where this skips.
fn put(dst: &mut [Px], o: i64, v: Px) {
    if let Some(p) = usize::try_from(o).ok().and_then(|i| dst.get_mut(i)) {
        *p = v;
    }
}

/// `blitter_normal` (zoom in), into `dst`.
#[expect(clippy::cast_sign_loss, reason = "16.16 positions as in the original")]
fn zoom_in(src: &[Px], dst: &mut [Px], w: i32, h: i32, f: i32, blend: bool, subpixel: bool) {
    let ds_x = ((f + 32) << 16) / 64;
    let isx = ((w << 16) - ds_x * w) / 2;
    let mut s_y = ((h << 16) - ds_x * h) / 2;
    let wu = w as usize;
    let mut o: i64 = 0;
    for y in 0..h {
        let row = ((s_y >> 16) * w) as usize;
        let ypart = ((s_y >> 8) & 0xff) as u32;
        s_y += ds_x;
        let mut s_x = isx;
        let s2 = (y * w) as usize;
        if subpixel {
            for _ in 0..(w / 2) * 2 {
                let fx = ((s_x >> 8) & 0xff) as u32;
                put(
                    dst,
                    o,
                    blend4_mmx(src, row + (s_x >> 16) as usize, wu, fx, ypart),
                );
                o += 1;
                s_x += ds_x;
            }
            if blend {
                o -= i64::from(w);
                for k in 0..(w / 4) * 4 {
                    if let Some(i) = usize::try_from(o).ok().filter(|&i| i < dst.len()) {
                        dst[i] = avg(dst[i], src[s2 + k as usize]);
                    }
                    o += 1;
                }
            }
        } else {
            for k in 0..(w / 4) * 4 {
                let moved = src[row + (s_x >> 16) as usize];
                put(
                    dst,
                    o,
                    if blend {
                        avg(src[s2 + k as usize], moved)
                    } else {
                        moved
                    },
                );
                o += 1;
                s_x += ds_x;
            }
        }
    }
}

/// `blitter_out` (zoom out): a shrunk copy into the centre of `fb`; `tmp`
/// is scratch (the original uses fbout). `false` when nothing was drawn.
#[expect(clippy::cast_sign_loss, reason = "16.16 positions as in the original")]
fn zoom_out(fb: &mut [Px], tmp: &mut [Px], w: i32, h: i32, f: i32, blend: bool) {
    let adj = 7;
    let ds_x = (f + (1 << adj) - 32) << (16 - adj);
    let x_len = ((w << 16) / ds_x) & !3;
    let y_len = (h << 16) / ds_x;
    if x_len >= w || y_len >= h {
        return;
    }
    let (start_x, start_y) = ((w - x_len) / 2, (h - y_len) / 2);
    let mut s_y = 32768;
    for y in 0..y_len {
        let row = ((s_y >> 16) * w) as usize;
        s_y += ds_x;
        let out = ((y + start_y) * w + start_x) as usize;
        let mut s_x = 32768;
        for k in 0..x_len as usize {
            let moved = fb[row + (s_x >> 16) as usize];
            tmp[out + k] = if blend {
                avg(fb[out + k], moved)
            } else {
                moved
            };
            s_x += ds_x;
        }
    }
    for y in 0..y_len {
        let a = ((y + start_y) * w + start_x) as usize;
        fb[a..a + x_len as usize].copy_from_slice(&tmp[a..a + x_len as usize]);
    }
}

impl Pixels<Cpu> for BlitterFeedback {
    type State = ();
    fn create_state(_: &BlitterFeedbackConfig, _: &mut rvs_core::backend::CpuDevice) {}

    #[expect(clippy::cast_possible_wrap, reason = "frame sizes")]
    fn render((): &mut (), &(f, blend, subpixel): &(i32, bool, bool), t: &mut CpuTarget<'_>) {
        let (w, h) = (t.size.w as i32, t.size.h as i32);
        let (src, dst) = t.src_dst();
        if f < 32 {
            zoom_in(src, dst, w, h, f, blend, subpixel);
            t.swap();
        } else {
            let (fb, tmp, _) = t.front_back_buffers();
            zoom_out(fb, tmp, w, h, f, blend);
        }
    }
}
