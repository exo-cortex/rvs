//! Brightness (original `r_bright.cpp`): per-channel gain through lookup
//! tables, optionally skipping pixels near a colour, with a blend mode.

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
pub struct BrightnessConfig {
    pub blend_mode: SimpleBlend,
    /// −4096..=4096: −4096 = black, 0 = unchanged, 4096 = ×17.
    pub red: i64,
    pub green: i64,
    pub blue: i64,
    /// Editor only: move the three sliders separately.
    pub separate: bool,
    pub exclude: bool,
    pub exclude_color: Rgb,
    pub distance: i64,
}

impl Default for BrightnessConfig {
    fn default() -> Self {
        BrightnessConfig {
            blend_mode: SimpleBlend::FiftyFifty,
            red: 0,
            green: 0,
            blue: 0,
            separate: false,
            exclude: false,
            exclude_color: Rgb { r: 0, g: 0, b: 0 },
            distance: 16,
        }
    }
}

const GAIN: ParamKind = ParamKind::Int {
    min: -4096,
    max: 4096,
};
const SCHEMA: &[ParamSpec] = &[
    SIMPLE_BLEND,
    ParamSpec {
        key: "red",
        label: "Red",
        help: None,
        kind: GAIN,
        group: None,
    },
    ParamSpec {
        key: "green",
        label: "Green",
        help: None,
        kind: GAIN,
        group: None,
    },
    ParamSpec {
        key: "blue",
        label: "Blue",
        help: None,
        kind: GAIN,
        group: None,
    },
    ParamSpec {
        key: "separate",
        label: "Dissociate",
        help: None,
        kind: ParamKind::Bool,
        group: None,
    },
    ParamSpec {
        key: "exclude",
        label: "Exclude Color Range",
        help: None,
        kind: ParamKind::Bool,
        group: None,
    },
    ParamSpec {
        key: "exclude_color",
        label: "Exclude Color",
        help: None,
        kind: ParamKind::Color,
        group: None,
    },
    ParamSpec {
        key: "distance",
        label: "Distance",
        help: None,
        kind: ParamKind::Int { min: 0, max: 255 },
        group: None,
    },
];
rvs_core::impl_params_via_serde!(BrightnessConfig, SCHEMA);

impl BrightnessConfig {
    /// `load_config`: enabled, blend, blendavg, red, green, blue, dissoc,
    /// color, exclude, distance.
    pub fn from_legacy(data: &[u8]) -> (Self, bool) {
        let mut p = Payload::new(data);
        let d = Self::default();
        let enabled = p.i32().is_none_or(|v| v != 0);
        let additive = p.i32().is_some_and(|v| v != 0);
        let average = p.i32().is_none_or(|v| v != 0);
        let mut int = |v: i64| p.i32().map_or(v, i64::from);
        let (red, green, blue) = (int(0), int(0), int(0));
        let separate = int(0) != 0;
        let color = int(0);
        let exclude = int(0) != 0;
        let distance = int(d.distance);
        let c = BrightnessConfig {
            blend_mode: SimpleBlend::from_flags(additive, average),
            red,
            green,
            blue,
            separate,
            exclude,
            exclude_color: rgb_from_legacy(i32::try_from(color).unwrap_or(0)),
            distance,
        };
        (c, enabled)
    }
}

#[derive(Debug, Default)]
pub struct Brightness;

/// The three tables (`red_tab` etc., already shifted into place).
#[derive(Debug, Clone)]
pub struct BrightnessFrame {
    tabs: Box<[[u32; 256]; 3]>,
    blend: SimpleBlend,
    exclude: Option<(Px, i32)>,
}

/// `(int)((1 + (p < 0 ? 1 : 16)·((float)p/4096))·65536.0)`.
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "the original's float maths"
)]
fn gain(p: i64) -> i64 {
    let f = 1.0f32 + (if p < 0 { 1.0 } else { 16.0 }) * (p as f32 / 4096.0);
    (f64::from(f) * 65536.0) as i64
}

impl Effect for Brightness {
    type Config = BrightnessConfig;
    type Frame = BrightnessFrame;

    const INFO: EffectInfo = EffectInfo {
        key: "trans/brightness",
        group: Group::Trans,
        name: "Brightness",
        help: "Per-channel brightness.",
        legacy: Some(LegacyId::Builtin(22)),
        reference: rvs_core::Reference::Original("r_bright.cpp"),
        can_have_children: false,
    };

    fn new(_: &BrightnessConfig, _: &mut SetupCx<'_>) -> Self {
        Brightness
    }

    fn prepare(&mut self, c: &BrightnessConfig, cx: &mut FrameCx<'_>) -> Prepared<BrightnessFrame> {
        if cx.preinit {
            return Prepared::Passthrough;
        }
        let (rm, gm, bm) = (gain(c.red), gain(c.green), gain(c.blue));
        let mut tabs = Box::new([[0u32; 256]; 3]);
        for n in 0..256i64 {
            // The C int arithmetic, masks and clamps of the original.
            let i = n as usize;
            tabs[0][i] = ((n * rm) & 0xffff_0000).clamp(0, 0xff_0000) as u32;
            tabs[1][i] = (((n * gm) >> 8) & 0xff_ff00).clamp(0, 0xff00) as u32;
            tabs[2][i] = (((n * bm) >> 16) & 0xffff).clamp(0, 0xff) as u32;
        }
        let exclude = c.exclude.then(|| {
            (
                Px::from(c.exclude_color),
                i32::try_from(c.distance).unwrap_or(0),
            )
        });
        Prepared::Render(BrightnessFrame {
            tabs,
            blend: c.blend_mode,
            exclude,
        })
    }
}

/// `inRange`: every channel within `distance`.
fn in_range(a: Px, b: Px, distance: i32) -> bool {
    [0, 8, 16].iter().all(|&s| {
        let (x, y) = (
            ((a.0 >> s) & 0xff).cast_signed(),
            ((b.0 >> s) & 0xff).cast_signed(),
        );
        (x - y).abs() <= distance
    })
}

impl Pixels<Cpu> for Brightness {
    type State = ();
    fn create_state(_: &BrightnessConfig, _: &mut rvs_core::backend::CpuDevice) {}
    fn render((): &mut (), f: &BrightnessFrame, t: &mut CpuTarget<'_>) {
        let [r, g, b] = &*f.tabs;
        for p in t.front_mut() {
            if let Some((c, d)) = f.exclude
                && in_range(*p, c, d)
            {
                continue;
            }
            let v = p.0 as usize;
            let bright = Px(r[(v >> 16) & 0xff] | g[(v >> 8) & 0xff] | b[v & 0xff]);
            *p = f.blend.apply(*p, bright);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gains() {
        assert_eq!([gain(0), gain(-4096), gain(4096)], [65536, 0, 17 * 65536]);
    }
}
