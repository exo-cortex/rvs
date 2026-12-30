//! Picture (original `r_picture.cpp`): an image stretched over the frame
//! (optionally keeping its aspect ratio, black around it), blended in;
//! "adapt" adds it on beats and for `persist` frames after, else 50/50.
//!
//! The image is looked up next to the preset; a missing file gives the
//! built-in texture (assets plan, `wiki/legacy/deviations.md`); no name
//! draws nothing, as in the original. Scaling is nearest neighbour like
//! GDI's `StretchBlt` in `COLORONCOLOR` mode (`x · src_w / dst_w`; GDI's
//! exact rounding is not reproduced).

use std::sync::Arc;

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamPath, ParamSpec, ResourceKind};
use rvs_core::{
    Cpu, CpuTarget, Effect, EffectInfo, Group, Image, LegacyId, Pixels, Prepared, Px, Size,
};
use serde::{Deserialize, Serialize};

use crate::blend::avg;
use crate::codec::Payload;
use crate::render::common::SimpleBlend;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PictureBlend {
    Replace,
    Additive,
    #[default]
    #[serde(rename = "50/50")]
    FiftyFifty,
    /// Additive on beats (and `persist` frames after), else 50/50.
    Adapt,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FitAxis {
    #[default]
    Width,
    Height,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PictureConfig {
    pub image: String,
    pub blend_mode: PictureBlend,
    pub persist: i64,
    /// Keep the aspect ratio, fitting the given axis.
    pub keep_ratio: bool,
    pub fit: FitAxis,
}

impl Default for PictureConfig {
    fn default() -> Self {
        PictureConfig {
            image: String::new(),
            blend_mode: PictureBlend::FiftyFifty,
            persist: 6,
            keep_ratio: false,
            fit: FitAxis::Width,
        }
    }
}

const SCHEMA: &[ParamSpec] = &[
    ParamSpec {
        key: "image",
        label: "Image",
        help: None,
        kind: ParamKind::Resource {
            kind: ResourceKind::Image,
        },
        group: None,
    },
    ParamSpec {
        key: "blend_mode",
        label: "Blend Mode",
        help: None,
        kind: ParamKind::Select {
            options: &["Replace", "Additive", "50/50", "Adapt"],
        },
        group: None,
    },
    ParamSpec {
        key: "persist",
        label: "Persist",
        help: None,
        kind: ParamKind::Int { min: 0, max: 32 },
        group: None,
    },
    ParamSpec {
        key: "keep_ratio",
        label: "Keep Aspect Ratio",
        help: None,
        kind: ParamKind::Bool,
        group: None,
    },
    ParamSpec {
        key: "fit",
        label: "Fit",
        help: None,
        kind: ParamKind::Select {
            options: &["Width", "Height"],
        },
        group: None,
    },
];
rvs_core::impl_params_via_serde!(PictureConfig, SCHEMA);

impl PictureConfig {
    /// `load_config`: enabled, blend, blendavg, adapt, persist, file name
    /// (NUL-terminated), ratio, axis_ratio. Additive wins over adapt, adapt
    /// over 50/50.
    pub fn from_legacy(data: &[u8]) -> (Self, bool) {
        let mut p = Payload::new(data);
        let mut c = Self::default();
        let enabled = p.i32().is_none_or(|v| v != 0);
        let additive = p.i32().is_some_and(|v| v != 0);
        let average = p.i32().is_none_or(|v| v != 0);
        let adapt = p.i32().is_some_and(|v| v != 0);
        c.blend_mode = if additive {
            PictureBlend::Additive
        } else if adapt {
            PictureBlend::Adapt
        } else if average {
            PictureBlend::FiftyFifty
        } else {
            PictureBlend::Replace
        };
        if let Some(v) = p.i32() {
            c.persist = i64::from(v);
        }
        let rest = data.get(20..).unwrap_or_default();
        let name_len = rest.iter().position(|&b| b == 0).unwrap_or(rest.len());
        c.image = rvs_preset::text::decode_win1252(&rest[..name_len]);
        p.bytes((name_len + 1).min(rest.len()));
        c.keep_ratio = p.i32().is_some_and(|v| v != 0);
        c.fit = if p.i32().is_some_and(|v| v != 0) {
            FitAxis::Height
        } else {
            FitAxis::Width
        };
        (c, enabled)
    }
}

#[derive(Debug)]
pub struct Picture {
    image: Option<Arc<Image>>,
    persist_count: i64,
}

fn load(c: &PictureConfig, cx: &SetupCx<'_>) -> Option<Arc<Image>> {
    if c.image.is_empty() {
        return None;
    }
    cx.resources
        .image(&c.image)
        .ok()
        .filter(|i| i.size.w > 0 && i.size.h > 0)
        .map(Arc::new)
}

#[derive(Debug, Clone)]
pub struct PictureFrame {
    image: Arc<Image>,
    keep_ratio: bool,
    fit: FitAxis,
    blend: SimpleBlend,
}

impl Effect for Picture {
    type Config = PictureConfig;
    type Frame = PictureFrame;

    const INFO: EffectInfo = EffectInfo {
        key: "render/picture",
        group: Group::Render,
        name: "Picture",
        help: "Shows an image.",
        legacy: Some(LegacyId::Builtin(34)),
        reference: rvs_core::Reference::Original("r_picture.cpp"),
        can_have_children: false,
    };

    fn new(c: &PictureConfig, cx: &mut SetupCx<'_>) -> Self {
        Picture {
            image: load(c, cx),
            persist_count: 0,
        }
    }

    fn reconfigure(&mut self, c: &PictureConfig, _: &ParamPath, cx: &mut SetupCx<'_>) {
        self.image = load(c, cx);
    }

    fn prepare(&mut self, c: &PictureConfig, cx: &mut FrameCx<'_>) -> Prepared<PictureFrame> {
        let Some(image) = &self.image else {
            return Prepared::Passthrough;
        };
        if cx.preinit {
            return Prepared::Passthrough;
        }
        if cx.beat {
            self.persist_count = c.persist;
        } else if self.persist_count > 0 {
            self.persist_count -= 1;
        }
        let blend = match c.blend_mode {
            PictureBlend::Replace => SimpleBlend::Replace,
            PictureBlend::Additive => SimpleBlend::Additive,
            PictureBlend::Adapt if cx.beat || self.persist_count > 0 => SimpleBlend::Additive,
            PictureBlend::FiftyFifty | PictureBlend::Adapt => SimpleBlend::FiftyFifty,
        };
        Prepared::Render(PictureFrame {
            image: Arc::clone(image),
            keep_ratio: c.keep_ratio,
            fit: c.fit,
            blend,
        })
    }
}

/// `StretchBlt` onto a black `w×h` canvas, nearest neighbour.
#[expect(
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::cast_possible_truncation,
    reason = "frame sizes"
)]
fn stretch(img: &Image, w: usize, h: usize, keep_ratio: bool, fit: FitAxis) -> Vec<Px> {
    let (iw, ih) = (img.size.w as usize, img.size.h as usize);
    let (mut fw, mut fh, mut x0, mut y0) = (w as i64, h as i64, 0i64, 0i64);
    if keep_ratio {
        match fit {
            FitAxis::Width => {
                fh = (ih * w / iw) as i64;
                y0 = (h / 2) as i64 - fh / 2;
            }
            FitAxis::Height => {
                fw = (iw * h / ih) as i64;
                x0 = (w / 2) as i64 - fw / 2;
            }
        }
    }
    let mut out = vec![Px(0); w * h];
    if fw <= 0 || fh <= 0 {
        return out;
    }
    for y in 0..fh {
        let ty = y0 + y;
        if !(0..h as i64).contains(&ty) {
            continue;
        }
        let sy = (y * ih as i64 / fh) as usize;
        for x in 0..fw {
            let tx = x0 + x;
            if (0..w as i64).contains(&tx) {
                let sx = (x * iw as i64 / fw) as usize;
                out[ty as usize * w + tx as usize] = Px(img.data[sy * iw + sx].0 & 0xff_ffff);
            }
        }
    }
    out
}

/// The stretched image for the last size and settings.
#[derive(Debug, Default)]
pub struct Scaled {
    key: Option<(usize, Size, bool, FitAxis)>,
    pixels: Vec<Px>,
}

impl Pixels<Cpu> for Picture {
    type State = Scaled;

    fn create_state(_: &PictureConfig, _: &mut rvs_core::backend::CpuDevice) -> Scaled {
        Scaled::default()
    }

    fn render(st: &mut Scaled, f: &PictureFrame, t: &mut CpuTarget<'_>) {
        let size = t.size;
        let key = (Arc::as_ptr(&f.image) as usize, size, f.keep_ratio, f.fit);
        if st.key != Some(key) {
            st.pixels = stretch(
                &f.image,
                size.w as usize,
                size.h as usize,
                f.keep_ratio,
                f.fit,
            );
            st.key = Some(key);
        }
        for (d, &p) in t.front_mut().iter_mut().zip(&st.pixels) {
            *d = match f.blend {
                SimpleBlend::FiftyFifty => avg(p, *d),
                other => other.apply(*d, p),
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stretch_keeps_ratio_with_black_bars() {
        let img = Image {
            size: Size { w: 2, h: 1 },
            data: vec![Px(1), Px(2)],
        };
        let out = stretch(&img, 4, 4, true, FitAxis::Width);
        // 2×1 fitted to width 4 → 4×2, centred: rows 1 and 2.
        assert_eq!(
            out.iter().map(|p| p.0).collect::<Vec<_>>(),
            [0, 0, 0, 0, 1, 1, 2, 2, 1, 1, 2, 2, 0, 0, 0, 0]
        );
    }
}
