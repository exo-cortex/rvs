//! Water Bump (original `r_waterbump.cpp`): a height field simulates water;
//! beats drop a sine blob into it and the frame is displaced by the slope.
//!
//! As in the original, only the plain water step runs (the "sludge" method
//! is never called), and the frame's border keeps whatever the output
//! buffer held (the displacement walk skips it).

#![expect(clippy::cast_precision_loss, reason = "the original's (float)radius")]

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Size};
use serde::{Deserialize, Serialize};

use crate::codec::Payload;
use crate::eel::x86_int;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DropPosition {
    Start,
    #[default]
    Center,
    End,
}

impl DropPosition {
    fn from_legacy(v: i32) -> Self {
        match v {
            0 => DropPosition::Start,
            2 => DropPosition::End,
            _ => DropPosition::Center,
        }
    }

    fn at(self, n: i32) -> i32 {
        match self {
            DropPosition::Start => n / 4,
            DropPosition::Center => n / 2,
            DropPosition::End => n * 3 / 4,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WaterBumpConfig {
    /// Damping: higher = waves last longer (0..=10).
    pub density: i64,
    pub depth: i64,
    pub random_drop: bool,
    pub drop_x: DropPosition,
    pub drop_y: DropPosition,
    /// Pixels, or % of the larger side for random drops.
    pub drop_radius: i64,
    /// Saved but unused by the original ("sludge").
    pub method: i64,
}

impl Default for WaterBumpConfig {
    fn default() -> Self {
        WaterBumpConfig {
            density: 6,
            depth: 600,
            random_drop: false,
            drop_x: DropPosition::Center,
            drop_y: DropPosition::Center,
            drop_radius: 40,
            method: 0,
        }
    }
}

const POS: ParamKind = ParamKind::Select {
    options: &["Start", "Center", "End"],
};
const SCHEMA: &[ParamSpec] = &[
    ParamSpec {
        key: "density",
        label: "Density",
        help: None,
        kind: ParamKind::Int { min: 2, max: 10 },
        group: None,
    },
    ParamSpec {
        key: "depth",
        label: "Depth",
        help: None,
        kind: ParamKind::Int {
            min: 100,
            max: 2000,
        },
        group: None,
    },
    ParamSpec {
        key: "random_drop",
        label: "Random Drop",
        help: None,
        kind: ParamKind::Bool,
        group: None,
    },
    ParamSpec {
        key: "drop_x",
        label: "Drop X",
        help: None,
        kind: POS,
        group: None,
    },
    ParamSpec {
        key: "drop_y",
        label: "Drop Y",
        help: None,
        kind: POS,
        group: None,
    },
    ParamSpec {
        key: "drop_radius",
        label: "Drop Radius",
        help: None,
        kind: ParamKind::Int { min: 10, max: 100 },
        group: None,
    },
    ParamSpec {
        key: "method",
        label: "Method (unused)",
        help: None,
        kind: ParamKind::Int { min: 0, max: 1 },
        group: None,
    },
];
rvs_core::impl_params_via_serde!(WaterBumpConfig, SCHEMA);

impl WaterBumpConfig {
    /// `load_config`: enabled, density, depth, random_drop, drop_position_x,
    /// drop_position_y, drop_radius, method.
    pub fn from_legacy(data: &[u8]) -> (Self, bool) {
        let mut p = Payload::new(data);
        let d = Self::default();
        let enabled = p.i32().is_none_or(|v| v != 0);
        let mut int = |v: i64| p.i32().map_or(v, i64::from);
        let density = int(d.density);
        let depth = int(d.depth);
        let random_drop = int(0) != 0;
        let drop_x = DropPosition::from_legacy(i32::try_from(int(1)).unwrap_or(1));
        let drop_y = DropPosition::from_legacy(i32::try_from(int(1)).unwrap_or(1));
        let drop_radius = int(d.drop_radius);
        let method = int(0);
        (
            WaterBumpConfig {
                density,
                depth,
                random_drop,
                drop_x,
                drop_y,
                drop_radius,
                method,
            },
            enabled,
        )
    }
}

#[derive(Debug)]
pub struct WaterBump {
    size: Size,
    buffers: [Vec<i32>; 2],
    page: usize,
}

impl WaterBump {
    /// `SineBlob`: add a cosine bump; negative `x`/`y` pick a random spot.
    fn sine_blob(
        &mut self,
        mut x: i32,
        mut y: i32,
        radius: i32,
        height: i32,
        rand: &mut impl FnMut() -> i32,
    ) {
        let (bw, bh) = (self.size.w.cast_signed(), self.size.h.cast_signed());
        if radius <= 0 {
            return;
        }
        let length = (1024.0 / f64::from(radius as f32)) * (1024.0 / f64::from(radius as f32));
        // rand() % m with m ≤ 0 divides by zero in the original: no drop.
        if x < 0 {
            let m = bw - 2 * radius - 1;
            if m <= 0 {
                return;
            }
            x = 1 + radius + rand() % m;
        }
        if y < 0 {
            let m = bh - 2 * radius - 1;
            if m <= 0 {
                return;
            }
            y = 1 + radius + rand() % m;
        }
        let rsq = radius * radius;
        let (mut left, mut right, mut top, mut bottom) = (-radius, radius, -radius, radius);
        if x - radius < 1 {
            left -= x - radius - 1;
        }
        if y - radius < 1 {
            top -= y - radius - 1;
        }
        if x + radius > bw - 1 {
            right -= x + radius - bw + 1;
        }
        if y + radius > bh - 1 {
            bottom -= y + radius - bh + 1;
        }
        let buf = &mut self.buffers[self.page];
        for cy in top..bottom {
            for cx in left..right {
                let sq = cy * cy + cx * cx;
                if sq < rsq {
                    let dist = (f64::from(sq) * length).sqrt();
                    if let Ok(i) = usize::try_from(bw * (cy + y) + cx + x)
                        && let Some(v) = buf.get_mut(i)
                    {
                        *v = v.wrapping_add(
                            x86_int((dist.cos() + f64::from(0xffff)) * f64::from(height)) >> 19,
                        );
                    }
                }
            }
        }
    }

    /// `CalcWater(npage, density)`.
    fn calc_water(&mut self, npage: usize, density: u32) {
        let (bw, bh) = (self.size.w as usize, self.size.h as usize);
        let [b0, b1] = &mut self.buffers;
        let (new, old) = if npage == 0 { (b0, &*b1) } else { (b1, &*b0) };
        let mut count = bw + 1;
        let end = (bh - 1) * bw;
        while count < end {
            let x = count + bw - 2;
            while count < x {
                let s = old[count + bw]
                    .wrapping_add(old[count - bw])
                    .wrapping_add(old[count + 1])
                    .wrapping_add(old[count - 1])
                    .wrapping_add(old[count - bw - 1])
                    .wrapping_add(old[count - bw + 1])
                    .wrapping_add(old[count + bw - 1])
                    .wrapping_add(old[count + bw + 1]);
                let newh = (s >> 2).wrapping_sub(new[count]);
                new[count] = newh.wrapping_sub(newh >> density);
                count += 1;
            }
            count += 2;
        }
    }
}

impl Effect for WaterBump {
    type Config = WaterBumpConfig;
    /// The height field the frame is displaced by.
    type Frame = Vec<i32>;

    const INFO: EffectInfo = EffectInfo {
        key: "trans/water-bump",
        group: Group::Trans,
        name: "Water Bump",
        help: "Water ripples; beats drop blobs.",
        legacy: Some(LegacyId::Builtin(31)),
        reference: rvs_core::Reference::Original("r_waterbump.cpp"),
        can_have_children: false,
    };

    fn new(_: &WaterBumpConfig, _: &mut SetupCx<'_>) -> Self {
        WaterBump {
            size: Size { w: 0, h: 0 },
            buffers: [Vec::new(), Vec::new()],
            page: 0,
        }
    }

    fn prepare(&mut self, c: &WaterBumpConfig, cx: &mut FrameCx<'_>) -> Prepared<Vec<i32>> {
        if self.size != cx.size {
            self.size = cx.size;
            let n = cx.size.area();
            self.buffers = [vec![0; n], vec![0; n]];
        }
        let (w, h) = (cx.size.w.cast_signed(), cx.size.h.cast_signed());
        if cx.preinit || w < 3 || h < 3 {
            return Prepared::Passthrough;
        }
        if cx.beat {
            let mut rand = || cx.rng.next_u15().cast_signed();
            let depth = i32::try_from(-c.depth).unwrap_or(0);
            let r = i32::try_from(c.drop_radius).unwrap_or(0);
            if c.random_drop {
                self.sine_blob(-1, -1, r * w.max(h) / 100, depth, &mut rand);
            } else {
                self.sine_blob(c.drop_x.at(w), c.drop_y.at(h), r, depth, &mut rand);
            }
        }
        let heights = self.buffers[self.page].clone();
        self.calc_water(
            1 - self.page,
            u32::try_from(c.density.clamp(0, 31)).unwrap_or(6),
        );
        self.page = 1 - self.page;
        Prepared::Render(heights)
    }
}

impl Pixels<Cpu> for WaterBump {
    type State = ();
    fn create_state(_: &WaterBumpConfig, _: &mut rvs_core::backend::CpuDevice) {}

    #[expect(
        clippy::cast_sign_loss,
        clippy::cast_possible_wrap,
        reason = "frame offsets as in the original"
    )]
    fn render((): &mut (), ptr: &Vec<i32>, t: &mut CpuTarget<'_>) {
        let (bw, bh) = (t.size.w as i32, t.size.h as i32);
        let len = bw * bh;
        if ptr.len() != len as usize {
            return;
        }
        let (src, dst) = t.src_dst();
        let mut put = |offset: i32| {
            let o = offset as usize;
            let dx = ptr[o] - ptr[o + 1];
            let dy = ptr[o] - ptr[o + bw as usize];
            let ofs = offset + bw * (dy >> 3) + (dx >> 3);
            dst[o] = if ofs < len && ofs > -1 {
                src[ofs as usize]
            } else {
                src[o]
            };
        };
        // Two pixels per step; with odd `w − 2` the second overshoots by one
        // and the next row starts one later, as in the original.
        let mut offset = bw + 1;
        let end = (bh - 1) * bw;
        while offset < end {
            let x = offset + bw - 2;
            while offset < x {
                put(offset);
                offset += 1;
                put(offset);
                offset += 1;
            }
            offset += 2;
        }
        t.swap();
    }
}
