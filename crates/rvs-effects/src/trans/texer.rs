//! Texer (APE "Texer", no 2.81 source): every non-black pixel of the frame
//! (in scan order, up to `particles`) gets a copy of an image centred on
//! it, added (saturating) onto black or onto the frame; with "colorize"
//! the copy is first multiplied by that pixel's colour.
//!
//! Reference: vis_avs `e_texer.cpp` (`dev`), its SSE2 path (the C helper
//! multiplies into the image itself). An empty image name draws nothing; a
//! missing file gives the built-in texture (assets plan).

#![expect(clippy::many_single_char_names, reason = "frame and image coordinates")]

use std::sync::Arc;

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamPath, ParamSpec, ResourceKind};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, Image, LegacyId, Pixels, Prepared, Px};
use rvs_preset::text::decode_win1252;
use serde::{Deserialize, Serialize};

use crate::codec::Payload;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TexerConfig {
    pub image: String,
    /// Add the copies onto the frame (else onto black).
    pub add_to_input: bool,
    pub colorize: bool,
    pub particles: i64,
}

impl Default for TexerConfig {
    fn default() -> Self {
        TexerConfig {
            image: String::new(),
            add_to_input: false,
            colorize: false,
            particles: 100,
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
        key: "add_to_input",
        label: "Add To Input",
        help: None,
        kind: ParamKind::Bool,
        group: None,
    },
    ParamSpec {
        key: "colorize",
        label: "Colorize",
        help: None,
        kind: ParamKind::Bool,
        group: None,
    },
    ParamSpec {
        key: "particles",
        label: "Particles",
        help: None,
        kind: ParamKind::Int {
            min: 1,
            max: 1_000_000,
        },
        group: None,
    },
];
rvs_core::impl_params_via_serde!(TexerConfig, SCHEMA);

impl TexerConfig {
    /// `load_legacy`: 16 unused bytes, image (260 bytes, NUL-terminated),
    /// input/output flags (bits 0–1 == 2: add to input; bits 2–3 == 8:
    /// colorize), particle count.
    pub fn from_legacy(data: &[u8]) -> Self {
        let mut c = Self::default();
        if let Some(name) = data.get(16..276) {
            c.image = decode_win1252(
                name.iter()
                    .position(|&b| b == 0)
                    .map_or(name, |k| &name[..k]),
            );
        }
        let mut p = Payload::new(data.get(276..).unwrap_or_default());
        if let Some(v) = p.i32() {
            c.add_to_input = v & 0b11 == 2;
            c.colorize = v & 0b1100 == 8;
        }
        if let Some(v) = p.i32() {
            c.particles = i64::from(v);
        }
        c
    }
}

#[derive(Debug)]
pub struct Texer {
    image: Option<Arc<Image>>,
}

fn load(c: &TexerConfig, cx: &SetupCx<'_>) -> Option<Arc<Image>> {
    if c.image.is_empty() || c.image == "(default image)" {
        return None;
    }
    cx.resources
        .image(&c.image)
        .ok()
        .filter(|i| i.size.w > 0 && i.size.h > 0)
        .map(Arc::new)
}

#[derive(Debug, Clone)]
pub struct TexerFrame {
    image: Arc<Image>,
    add_to_input: bool,
    colorize: bool,
    particles: usize,
}

impl Effect for Texer {
    type Config = TexerConfig;
    type Frame = TexerFrame;

    const INFO: EffectInfo = EffectInfo {
        key: "trans/texer",
        group: Group::Trans,
        name: "Texer",
        help: "Puts an image on every lit pixel.",
        legacy: Some(LegacyId::Ape("Texer")),
        reference: rvs_core::Reference::VisAvs("e_texer.cpp"),
        can_have_children: false,
    };

    fn new(c: &TexerConfig, cx: &mut SetupCx<'_>) -> Self {
        Texer { image: load(c, cx) }
    }

    fn reconfigure(&mut self, c: &TexerConfig, _: &ParamPath, cx: &mut SetupCx<'_>) {
        self.image = load(c, cx);
    }

    fn prepare(&mut self, c: &TexerConfig, cx: &mut FrameCx<'_>) -> Prepared<TexerFrame> {
        match &self.image {
            Some(image) if !cx.preinit => Prepared::Render(TexerFrame {
                image: Arc::clone(image),
                add_to_input: c.add_to_input,
                colorize: c.colorize,
                particles: usize::try_from(c.particles).unwrap_or(0),
            }),
            _ => Prepared::Passthrough,
        }
    }
}

/// Per byte over four bytes.
fn bytes4(a: u32, b: u32, f: impl Fn(u32, u32) -> u32) -> u32 {
    [0, 8, 16, 24]
        .iter()
        .map(|&s| (f((a >> s) & 0xff, (b >> s) & 0xff).min(255)) << s)
        .fold(0, |x, y| x | y)
}

impl Pixels<Cpu> for Texer {
    type State = ();
    fn create_state(_: &TexerConfig, _: &mut rvs_core::backend::CpuDevice) {}

    #[expect(
        clippy::cast_possible_wrap,
        clippy::cast_sign_loss,
        reason = "frame and image offsets"
    )]
    fn render((): &mut (), f: &TexerFrame, t: &mut CpuTarget<'_>) {
        let (w, h) = (t.size.w as i32, t.size.h as i32);
        let img = &f.image;
        let (iw, ih) = (img.size.w as i32, img.size.h as i32);
        let (hw, hh) = (iw / 2, ih / 2);
        let (src, dst) = t.src_dst();
        if f.add_to_input {
            dst.copy_from_slice(src);
        } else {
            dst.fill(Px(0));
        }
        let mut count = 0;
        for (i, &p) in src.iter().enumerate() {
            if count >= f.particles {
                break;
            }
            if p.0.trailing_zeros() >= 24 {
                continue;
            }
            count += 1;
            let (x, y) = (i as i32 % w, i as i32 / w);
            for iy in 0..ih {
                let fy = y - hh + iy;
                if !(0..h).contains(&fy) {
                    continue;
                }
                for ix in 0..iw {
                    let fx = x - hw + ix;
                    if !(0..w).contains(&fx) {
                        continue;
                    }
                    let texel = img.data[(iy * iw + ix) as usize].0;
                    let add = if f.colorize {
                        bytes4(texel, p.0, |a, b| (a * b) >> 8)
                    } else {
                        texel
                    };
                    let o = &mut dst[(fy * w + fx) as usize];
                    o.0 = bytes4(o.0, add, |a, b| a + b);
                }
            }
        }
        t.swap();
    }
}
