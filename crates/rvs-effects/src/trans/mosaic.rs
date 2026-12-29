//! Mosaic (original `r_mosaic.cpp`): pixelates to `quality` blocks across;
//! on beats it can jump to another quality and glide back.
//!
//! The write position runs on through the whole frame like the original's
//! pointers: when a block start passes the right edge, the rest of that row
//! isn't written and the following rows start that much earlier; when the
//! source row passes the bottom, the rest of the frame keeps whatever the
//! output buffer held.

#![expect(
    clippy::many_single_char_names,
    clippy::similar_names,
    reason = "names as in the original (sXInc, sYInc, dpos, xpos, …)"
)]

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared};
use serde::{Deserialize, Serialize};

use crate::codec::Payload;
use crate::render::common::{SIMPLE_BLEND, SimpleBlend};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MosaicConfig {
    /// Blocks across, 1..=100 (100 = off).
    pub quality: i64,
    pub beat_quality: i64,
    pub blend_mode: SimpleBlend,
    pub on_beat: bool,
    pub beat_duration: i64,
}

impl Default for MosaicConfig {
    fn default() -> Self {
        MosaicConfig {
            quality: 50,
            beat_quality: 50,
            blend_mode: SimpleBlend::Replace,
            on_beat: false,
            beat_duration: 15,
        }
    }
}

const QUALITY: ParamKind = ParamKind::Int { min: 1, max: 100 };
const SCHEMA: &[ParamSpec] = &[
    ParamSpec {
        key: "quality",
        label: "Quality",
        help: None,
        kind: QUALITY,
        group: None,
    },
    ParamSpec {
        key: "beat_quality",
        label: "Beat Quality",
        help: None,
        kind: QUALITY,
        group: None,
    },
    SIMPLE_BLEND,
    ParamSpec {
        key: "on_beat",
        label: "On Beat",
        help: None,
        kind: ParamKind::Bool,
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
rvs_core::impl_params_via_serde!(MosaicConfig, SCHEMA);

impl MosaicConfig {
    /// `load_config`: enabled, quality, quality2, blend, blendavg, onbeat,
    /// durFrames.
    pub fn from_legacy(data: &[u8]) -> (Self, bool) {
        let mut p = Payload::new(data);
        let d = Self::default();
        let enabled = p.i32().is_none_or(|v| v != 0);
        let mut int = |v: i64| p.i32().map_or(v, i64::from);
        let quality = int(d.quality);
        let beat_quality = int(d.beat_quality);
        let (additive, average) = (int(0) != 0, int(0) != 0);
        let on_beat = int(0) != 0;
        let beat_duration = int(d.beat_duration);
        let c = MosaicConfig {
            quality,
            beat_quality,
            blend_mode: SimpleBlend::from_flags(additive, average),
            on_beat,
            beat_duration,
        };
        (c, enabled)
    }
}

#[derive(Debug, Default)]
pub struct Mosaic {
    quality: i64,
    frames_left: i64,
}

impl Effect for Mosaic {
    type Config = MosaicConfig;
    type Frame = (i32, SimpleBlend);

    const INFO: EffectInfo = EffectInfo {
        key: "trans/mosaic",
        group: Group::Trans,
        name: "Mosaic",
        help: "Pixelates the image.",
        legacy: Some(LegacyId::Builtin(30)),
        reference: rvs_core::Reference::Original("r_mosaic.cpp"),
        can_have_children: false,
    };

    fn new(_: &MosaicConfig, _: &mut SetupCx<'_>) -> Self {
        Mosaic::default()
    }

    fn prepare(&mut self, c: &MosaicConfig, cx: &mut FrameCx<'_>) -> Prepared<(i32, SimpleBlend)> {
        if cx.preinit {
            return Prepared::Passthrough;
        }
        if c.on_beat && cx.beat {
            self.quality = c.beat_quality;
            self.frames_left = c.beat_duration;
        } else if self.frames_left == 0 {
            self.quality = c.quality;
        }
        let quality = self.quality;
        if self.frames_left != 0 {
            self.frames_left -= 1;
            if self.frames_left != 0 {
                // durFrames 0 divides by zero in the original.
                let a = (c.quality - c.beat_quality).abs() / c.beat_duration.max(1);
                self.quality += a * if c.beat_quality > c.quality { -1 } else { 1 };
            }
        }
        // Quality 0 divides by zero in the original; ≥ 100 means off.
        match i32::try_from(quality) {
            Ok(q @ 1..=99) => Prepared::Render((q, c.blend_mode)),
            _ => Prepared::Passthrough,
        }
    }
}

impl Pixels<Cpu> for Mosaic {
    type State = ();
    fn create_state(_: &MosaicConfig, _: &mut rvs_core::backend::CpuDevice) {}

    #[expect(
        clippy::cast_sign_loss,
        clippy::cast_possible_wrap,
        reason = "16.16 positions as in the original"
    )]
    fn render((): &mut (), &(quality, blend): &(i32, SimpleBlend), t: &mut CpuTarget<'_>) {
        let (w, h) = (t.size.w as i32, t.size.h as i32);
        let (src, dst) = t.src_dst();
        let sx_inc = (w * 65536) / quality;
        let sy_inc = (h * 65536) / quality;
        let (mut ypos, mut dypos) = (sy_inc >> 17, 0);
        let mut p = 0usize; // output and blend-in position, like p and p2
        for _ in 0..h {
            let row = (ypos * w) as usize;
            let (mut dpos, mut xpos) = (0, sx_inc >> 17);
            let mut s = src[row + xpos as usize];
            for _ in 0..w {
                dst[p] = blend.apply(src[p], s);
                p += 1;
                dpos += 1 << 16;
                if dpos >= sx_inc {
                    xpos += dpos >> 16;
                    if xpos >= w {
                        break;
                    }
                    s = src[row + xpos as usize];
                    dpos -= sx_inc;
                }
            }
            dypos += 1 << 16;
            if dypos >= sy_inc {
                ypos += dypos >> 16;
                dypos -= sy_inc;
                if ypos >= h {
                    break;
                }
            }
        }
        t.swap();
    }
}
