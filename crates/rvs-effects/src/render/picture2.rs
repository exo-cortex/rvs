//! Picture II (APE "Picture II", no 2.81 source): an image stretched to the
//! frame (nearest or bilinear) with its own blend mode, bilinear switch and
//! adjustable value for beat and non-beat frames.
//!
//! Reference: vis_avs `e_picture2.cpp` (`dev`). The blends use rvs' line
//! blends (the original AVS arithmetic); vis_avs' blend library rounds a
//! little differently in places. An empty image name draws nothing; a
//! missing file gives the built-in texture (assets plan).

#![expect(clippy::many_single_char_names, reason = "names as in the reference")]

use std::sync::Arc;

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamPath, ParamSpec, ResourceKind};
use rvs_core::{
    BlendMode, Cpu, CpuTarget, Effect, EffectInfo, Group, Image, LegacyId, Pixels, Prepared, Px,
    Size,
};
use rvs_preset::text::decode_win1252;
use serde::{Deserialize, Serialize};

use crate::blend::line_blend;
use crate::codec::Payload;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum P2Blend {
    #[default]
    Replace,
    Additive,
    Maximum,
    #[serde(rename = "50/50")]
    FiftyFifty,
    #[serde(rename = "Subtractive 1")]
    Sub1,
    #[serde(rename = "Subtractive 2")]
    Sub2,
    Multiply,
    Adjustable,
    Xor,
    Minimum,
    Ignore,
}

/// The legacy format's order (`common_to_legacy_blend_translate`).
const LEGACY_ORDER: [(u32, P2Blend); 11] = [
    (0, P2Blend::Replace),
    (1, P2Blend::Additive),
    (2, P2Blend::Maximum),
    (4, P2Blend::FiftyFifty),
    (5, P2Blend::Sub1),
    (6, P2Blend::Sub2),
    (7, P2Blend::Multiply),
    (9, P2Blend::Adjustable),
    (8, P2Blend::Xor),
    (3, P2Blend::Minimum),
    (10, P2Blend::Ignore),
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Picture2Config {
    pub image: String,
    pub blend_mode: P2Blend,
    pub on_beat_blend_mode: P2Blend,
    pub bilinear: bool,
    pub on_beat_bilinear: bool,
    pub adjust_blend: i64,
    pub on_beat_adjust_blend: i64,
}

impl Default for Picture2Config {
    fn default() -> Self {
        Picture2Config {
            image: String::new(),
            blend_mode: P2Blend::Replace,
            on_beat_blend_mode: P2Blend::Replace,
            bilinear: true,
            on_beat_bilinear: true,
            adjust_blend: 128,
            on_beat_adjust_blend: 128,
        }
    }
}

const MODES: ParamKind = ParamKind::Select {
    options: &[
        "Replace",
        "Additive",
        "Maximum",
        "50/50",
        "Subtractive 1",
        "Subtractive 2",
        "Multiply",
        "Adjustable",
        "Xor",
        "Minimum",
        "Ignore",
    ],
};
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
        kind: MODES,
        group: None,
    },
    ParamSpec {
        key: "on_beat_blend_mode",
        label: "On Beat Blend Mode",
        help: None,
        kind: MODES,
        group: None,
    },
    ParamSpec {
        key: "bilinear",
        label: "Bilinear",
        help: None,
        kind: ParamKind::Bool,
        group: None,
    },
    ParamSpec {
        key: "on_beat_bilinear",
        label: "On Beat Bilinear",
        help: None,
        kind: ParamKind::Bool,
        group: None,
    },
    ParamSpec {
        key: "adjust_blend",
        label: "Adjustable",
        help: None,
        kind: ParamKind::Int { min: 0, max: 255 },
        group: None,
    },
    ParamSpec {
        key: "on_beat_adjust_blend",
        label: "On Beat Adjustable",
        help: None,
        kind: ParamKind::Int { min: 0, max: 255 },
        group: None,
    },
];
rvs_core::impl_params_via_serde!(Picture2Config, SCHEMA);

impl Picture2Config {
    /// `load_legacy`: image (260 bytes), blend mode, beat blend mode (legacy
    /// order), bilinear, beat bilinear, adjustable, beat adjustable.
    pub fn from_legacy(data: &[u8]) -> Self {
        let mut c = Self::default();
        let name = data.get(..260.min(data.len())).unwrap_or_default();
        c.image = decode_win1252(
            name.iter()
                .position(|&b| b == 0)
                .map_or(name, |k| &name[..k]),
        );
        let mut p = Payload::new(data.get(260..).unwrap_or_default());
        let mode = |v: i32| {
            LEGACY_ORDER
                .iter()
                .find(|(l, _)| i64::from(*l) == i64::from(v))
                .map_or(P2Blend::Replace, |m| m.1)
        };
        if let Some(v) = p.i32() {
            c.blend_mode = mode(v);
        }
        if let Some(v) = p.i32() {
            c.on_beat_blend_mode = mode(v);
        }
        if let Some(v) = p.i32() {
            c.bilinear = v != 0;
        }
        if let Some(v) = p.i32() {
            c.on_beat_bilinear = v != 0;
        }
        if let Some(v) = p.i32() {
            c.adjust_blend = i64::from(v);
        }
        if let Some(v) = p.i32() {
            c.on_beat_adjust_blend = i64::from(v);
        }
        c
    }
}

#[derive(Debug)]
pub struct Picture2 {
    image: Option<Arc<Image>>,
}

fn load(c: &Picture2Config, cx: &SetupCx<'_>) -> Option<Arc<Image>> {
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
pub struct P2Frame {
    image: Arc<Image>,
    bilinear: bool,
    mode: BlendMode,
}

impl Effect for Picture2 {
    type Config = Picture2Config;
    type Frame = P2Frame;

    const INFO: EffectInfo = EffectInfo {
        key: "render/picture-ii",
        group: Group::Render,
        name: "Picture II",
        help: "Shows an image, with separate settings on beats.",
        legacy: Some(LegacyId::Ape("Picture II")),
        reference: rvs_core::Reference::VisAvs("e_picture2.cpp"),
        can_have_children: false,
    };

    fn new(c: &Picture2Config, cx: &mut SetupCx<'_>) -> Self {
        Picture2 { image: load(c, cx) }
    }

    fn reconfigure(&mut self, c: &Picture2Config, _: &ParamPath, cx: &mut SetupCx<'_>) {
        self.image = load(c, cx);
    }

    fn prepare(&mut self, c: &Picture2Config, cx: &mut FrameCx<'_>) -> Prepared<P2Frame> {
        let Some(image) = &self.image else {
            return Prepared::Passthrough;
        };
        if cx.preinit {
            return Prepared::Passthrough;
        }
        let (blend, bilinear, adjust) = if cx.beat {
            (
                c.on_beat_blend_mode,
                c.on_beat_bilinear,
                c.on_beat_adjust_blend,
            )
        } else {
            (c.blend_mode, c.bilinear, c.adjust_blend)
        };
        let mode = match blend {
            P2Blend::Ignore => return Prepared::Passthrough,
            P2Blend::Replace => BlendMode::Replace,
            P2Blend::Additive => BlendMode::Additive,
            P2Blend::Maximum => BlendMode::Maximum,
            P2Blend::FiftyFifty => BlendMode::FiftyFifty,
            P2Blend::Sub1 => BlendMode::Subtractive1,
            P2Blend::Sub2 => BlendMode::Subtractive2,
            P2Blend::Multiply => BlendMode::Multiply,
            P2Blend::Adjustable => {
                BlendMode::Adjustable(u8::try_from(adjust.clamp(0, 255)).unwrap_or(128))
            }
            P2Blend::Xor => BlendMode::Xor,
            P2Blend::Minimum => BlendMode::Minimum,
        };
        Prepared::Render(P2Frame {
            image: Arc::clone(image),
            bilinear,
            mode,
        })
    }
}

/// `lut_u8_multiply[a][b]` = `a·b / 255`.
fn lut(a: u32, b: u32) -> u32 {
    a * b / 255
}

/// `refresh_image`: the image scaled to `w×h`, nearest and bilinear (on the
/// image padded with its duplicated edge rows and columns).
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "the reference's maths"
)]
fn scale(img: &Image, w: usize, h: usize) -> (Vec<Px>, Vec<Px>) {
    let (sw, sh) = (img.size.w as usize, img.size.h as usize);
    let (iw, ih) = (sw + 2, sh + 2);
    let padded: Vec<u32> = (0..iw * ih)
        .map(|i| {
            let (x, y) = (i % iw, i / iw);
            img.data[x.saturating_sub(1).min(sw - 1) + y.saturating_sub(1).min(sh - 1) * sw].0
        })
        .collect();
    let mut bilinear = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let px = 0.5 + x as f64 * sw as f64 / w as f64;
            let py = 0.5 + y as f64 * sh as f64 / h as f64;
            let (pxi, pyi) = (px as usize, py as usize);
            let fx = ((px - pxi as f64) * 256.0) as u32 & 0xff;
            let fy = ((py - pyi as f64) * 256.0) as u32 & 0xff;
            let (l1, l2, l3, l4) = (
                lut(255 - fx, 255 - fy),
                lut(fx, 255 - fy),
                lut(255 - fx, fy),
                lut(fx, fy),
            );
            let s = pxi + pyi * iw;
            let at = |k: usize| padded.get(k).copied().unwrap_or(0);
            let (a, b, c, d) = (at(s), at(s + 1), at(s + iw), at(s + iw + 1));
            let ch = |sh: u32| {
                let g = |p: u32| (p >> sh) & 0xff;
                (lut(g(a), l1) + lut(g(b), l2) + lut(g(c), l3) + lut(g(d), l4)) << sh
            };
            bilinear.push(Px(ch(0) | ch(8) | ch(16)));
        }
    }
    let nearest = (0..w * h)
        .map(|i| Px(padded[1 + (i % w) * sw / w + (1 + (i / w) * sh / h) * iw]))
        .collect();
    (nearest, bilinear)
}

/// Both scaled images for the last image and size.
#[derive(Debug, Default)]
pub struct Scaled {
    key: Option<(usize, Size)>,
    nearest: Vec<Px>,
    bilinear: Vec<Px>,
}

impl Pixels<Cpu> for Picture2 {
    type State = Scaled;

    fn create_state(_: &Picture2Config, _: &mut rvs_core::backend::CpuDevice) -> Scaled {
        Scaled::default()
    }

    fn render(st: &mut Scaled, f: &P2Frame, t: &mut CpuTarget<'_>) {
        let size = t.size;
        let key = (Arc::as_ptr(&f.image) as usize, size);
        if st.key != Some(key) {
            (st.nearest, st.bilinear) = scale(&f.image, size.w as usize, size.h as usize);
            st.key = Some(key);
        }
        let src = if f.bilinear {
            &st.bilinear
        } else {
            &st.nearest
        };
        for (d, &s) in t.front_mut().iter_mut().zip(src) {
            *d = line_blend(f.mode, *d, s);
        }
    }
}
