//! Interleave (original `r_interleave.cpp`): covers every other block of
//! `x` columns and `y` rows with a colour; the block size can jump on beats
//! and glide back.

#![expect(
    clippy::many_single_char_names,
    reason = "names as in the original (r, g, b, x, y, …)"
)]

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px, Rgb};
use serde::{Deserialize, Serialize};

use crate::codec::Payload;
use crate::render::clear_screen::rgb_from_legacy;
use crate::render::common::{SIMPLE_BLEND, SimpleBlend};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InterleaveConfig {
    pub x: i64,
    pub y: i64,
    pub color: Rgb,
    pub blend_mode: SimpleBlend,
    pub on_beat: bool,
    pub beat_x: i64,
    pub beat_y: i64,
    /// Glide back speed after a beat (higher = slower).
    pub beat_duration: i64,
}

impl Default for InterleaveConfig {
    fn default() -> Self {
        InterleaveConfig {
            x: 1,
            y: 1,
            color: Rgb { r: 0, g: 0, b: 0 },
            blend_mode: SimpleBlend::Replace,
            on_beat: false,
            beat_x: 1,
            beat_y: 1,
            beat_duration: 4,
        }
    }
}

const SIZE: ParamKind = ParamKind::Int { min: 0, max: 64 };
const SCHEMA: &[ParamSpec] = &[
    ParamSpec {
        key: "x",
        label: "X",
        help: None,
        kind: SIZE,
        group: None,
    },
    ParamSpec {
        key: "y",
        label: "Y",
        help: None,
        kind: SIZE,
        group: None,
    },
    ParamSpec {
        key: "color",
        label: "Color",
        help: None,
        kind: ParamKind::Color,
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
        key: "beat_x",
        label: "Beat X",
        help: None,
        kind: SIZE,
        group: None,
    },
    ParamSpec {
        key: "beat_y",
        label: "Beat Y",
        help: None,
        kind: SIZE,
        group: None,
    },
    ParamSpec {
        key: "beat_duration",
        label: "Beat Duration",
        help: None,
        kind: ParamKind::Int { min: 1, max: 64 },
        group: None,
    },
];
rvs_core::impl_params_via_serde!(InterleaveConfig, SCHEMA);

impl InterleaveConfig {
    /// `load_config`: enabled, x, y, color, blend, blendavg, onbeat, x2, y2,
    /// beatdur.
    pub fn from_legacy(data: &[u8]) -> (Self, bool) {
        let mut p = Payload::new(data);
        let d = Self::default();
        let enabled = p.i32().is_none_or(|v| v != 0);
        let mut int = |v: i64| p.i32().map_or(v, i64::from);
        let (x, y) = (int(d.x), int(d.y));
        let color = rgb_from_legacy(i32::try_from(int(0)).unwrap_or(0));
        let (additive, average) = (int(0) != 0, int(0) != 0);
        let on_beat = int(0) != 0;
        let (beat_x, beat_y) = (int(d.beat_x), int(d.beat_y));
        let beat_duration = int(d.beat_duration);
        let c = InterleaveConfig {
            x,
            y,
            color,
            blend_mode: SimpleBlend::from_flags(additive, average),
            on_beat,
            beat_x,
            beat_y,
            beat_duration,
        };
        (c, enabled)
    }
}

#[derive(Debug)]
pub struct Interleave {
    cur_x: f64,
    cur_y: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct InterleaveFrame {
    tx: i32,
    ty: i32,
    color: Px,
    blend: SimpleBlend,
}

impl Effect for Interleave {
    type Config = InterleaveConfig;
    type Frame = InterleaveFrame;

    const INFO: EffectInfo = EffectInfo {
        key: "trans/interleave",
        group: Group::Trans,
        name: "Interleave",
        help: "Covers alternate blocks of rows and columns with a colour.",
        legacy: Some(LegacyId::Builtin(23)),
        reference: rvs_core::Reference::Original("r_interleave.cpp"),
        can_have_children: false,
    };

    #[expect(clippy::cast_precision_loss, reason = "small ints")]
    fn new(c: &InterleaveConfig, _: &mut SetupCx<'_>) -> Self {
        Interleave {
            cur_x: c.x as f64,
            cur_y: c.y as f64,
        }
    }

    #[expect(clippy::cast_precision_loss, reason = "small ints")]
    fn prepare(&mut self, c: &InterleaveConfig, cx: &mut FrameCx<'_>) -> Prepared<InterleaveFrame> {
        if cx.preinit {
            return Prepared::Passthrough;
        }
        let sc1 = (c.beat_duration as f64 + 512.0 - 64.0) / 512.0;
        self.cur_x = self.cur_x * sc1 + c.x as f64 * (1.0 - sc1);
        self.cur_y = self.cur_y * sc1 + c.y as f64 * (1.0 - sc1);
        if cx.beat && c.on_beat {
            self.cur_x = c.beat_x as f64;
            self.cur_y = c.beat_y as f64;
        }
        let (tx, ty) = (
            crate::eel::x86_int(self.cur_x),
            crate::eel::x86_int(self.cur_y),
        );
        Prepared::Render(InterleaveFrame {
            tx,
            ty,
            color: Px::from(c.color),
            blend: c.blend_mode,
        })
    }
}

impl Pixels<Cpu> for Interleave {
    type State = ();
    fn create_state(_: &InterleaveConfig, _: &mut rvs_core::backend::CpuDevice) {}

    #[expect(
        clippy::cast_sign_loss,
        clippy::cast_possible_wrap,
        reason = "frame sizes"
    )]
    fn render((): &mut (), f: &InterleaveFrame, t: &mut CpuTarget<'_>) {
        let (w, h) = (t.size.w as i32, t.size.h as i32);
        let (tx, ty) = (f.tx, f.ty);
        if tx < 0 || ty < 0 {
            return;
        }
        let mut ystat = ty == 0;
        let xos = if tx > 0 { (w % tx) / 2 } else { 0 };
        let mut yp = if ty > 0 { (h % ty) / 2 } else { 0 };
        let paint = |p: &mut Px| *p = f.blend.apply(*p, f.color);
        for row in t.front_mut().chunks_mut(w as usize) {
            if ty != 0 {
                yp += 1;
                if yp >= ty {
                    ystat = !ystat;
                    yp = 0;
                }
            }
            if !ystat {
                row.iter_mut().for_each(paint);
            } else if tx != 0 {
                let (mut l, mut x, mut xo, mut xstat) = (w, 0usize, xos, false);
                while l > 0 {
                    let l2 = l.min(tx - xo);
                    xo = 0;
                    l -= l2;
                    if !xstat {
                        row[x..x + l2 as usize].iter_mut().for_each(paint);
                    }
                    x += l2 as usize;
                    xstat = !xstat;
                }
            }
        }
    }
}
