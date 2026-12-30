//! Multi Filter (APE "Jheriko : MULTIFILTER", no 2.81 source): "chrome"
//! (each channel folded so mid values get brightest, once, twice or three
//! times) or "infinite root + small border convolution" (non-black turns
//! white, and so do the pixels above and left of it: a half convolution,
//! probably a mistake in the APE, kept). Optionally toggled on beats.
//!
//! Reference: vis_avs `e_multifilter.cpp` (`dev`).

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px};
use serde::{Deserialize, Serialize};

use crate::codec::Payload;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FilterKind {
    #[default]
    Chrome,
    #[serde(rename = "Double Chrome")]
    DoubleChrome,
    #[serde(rename = "Triple Chrome")]
    TripleChrome,
    #[serde(rename = "Infinite Root Multiplier + Small Border Convolution")]
    InfRootBorder,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MultiFilterConfig {
    pub effect: FilterKind,
    pub toggle_on_beat: bool,
}

const SCHEMA: &[ParamSpec] = &[
    ParamSpec {
        key: "effect",
        label: "Effect",
        help: None,
        kind: ParamKind::Select {
            options: &[
                "Chrome",
                "Double Chrome",
                "Triple Chrome",
                "Infinite Root Multiplier + Small Border Convolution",
            ],
        },
        group: None,
    },
    ParamSpec {
        key: "toggle_on_beat",
        label: "Toggle On Beat",
        help: None,
        kind: ParamKind::Bool,
        group: None,
    },
];
rvs_core::impl_params_via_serde!(MultiFilterConfig, SCHEMA);

impl MultiFilterConfig {
    /// `load_legacy`: enabled, effect (0..=3, else chrome), toggle on beat.
    pub fn from_legacy(data: &[u8]) -> (Self, bool) {
        let mut p = Payload::new(data);
        let enabled = p.i32().is_none_or(|v| v != 0);
        let effect = match p.i32() {
            Some(1) => FilterKind::DoubleChrome,
            Some(2) => FilterKind::TripleChrome,
            Some(3) => FilterKind::InfRootBorder,
            _ => FilterKind::Chrome,
        };
        (
            MultiFilterConfig {
                effect,
                toggle_on_beat: p.i32().is_some_and(|v| v != 0),
            },
            enabled,
        )
    }
}

#[derive(Debug, Default)]
pub struct MultiFilter {
    on: bool,
}

impl Effect for MultiFilter {
    type Config = MultiFilterConfig;
    type Frame = FilterKind;

    const INFO: EffectInfo = EffectInfo {
        key: "trans/multi-filter",
        group: Group::Trans,
        name: "Multi Filter",
        help: "Chrome filters and an edge mask.",
        legacy: Some(LegacyId::Ape("Jheriko : MULTIFILTER")),
        reference: rvs_core::Reference::VisAvs("e_multifilter.cpp"),
        can_have_children: false,
    };

    fn new(_: &MultiFilterConfig, _: &mut SetupCx<'_>) -> Self {
        MultiFilter::default()
    }

    fn prepare(&mut self, c: &MultiFilterConfig, cx: &mut FrameCx<'_>) -> Prepared<FilterKind> {
        if cx.preinit {
            return Prepared::Passthrough;
        }
        if c.toggle_on_beat {
            if cx.beat {
                self.on = !self.on;
            }
            if !self.on {
                return Prepared::Passthrough;
            }
        }
        Prepared::Render(c.effect)
    }
}

/// One chrome fold: `2c` below 128, `510 − 2c` above.
fn fold(c: u32) -> u32 {
    if c < 128 { c * 2 } else { 510 - c * 2 }
}

impl Pixels<Cpu> for MultiFilter {
    type State = ();
    fn create_state(_: &MultiFilterConfig, _: &mut rvs_core::backend::CpuDevice) {}
    fn render((): &mut (), kind: &FilterKind, t: &mut CpuTarget<'_>) {
        let w = t.size.w as usize;
        let fb = t.front_mut();
        let times = match kind {
            FilterKind::Chrome => 1,
            FilterKind::DoubleChrome => 2,
            FilterKind::TripleChrome => 3,
            FilterKind::InfRootBorder => {
                for p in 0..fb.len() {
                    if fb[p].0 & 0xff_ffff != 0 {
                        fb[p] = Px(0xff_ffff);
                        if p >= w {
                            fb[p - w] = Px(0xff_ffff);
                        }
                        if p % w > 0 {
                            fb[p - 1] = Px(0xff_ffff);
                        }
                    } else {
                        fb[p] = Px(0);
                    }
                }
                return;
            }
        };
        for p in fb {
            let mut v = p.0;
            for _ in 0..times {
                v = (v & 0xff00_0000)
                    | fold(v & 0xff)
                    | fold((v >> 8) & 0xff) << 8
                    | fold((v >> 16) & 0xff) << 16;
            }
            p.0 = v;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fold;

    #[test]
    fn chrome_folds() {
        assert_eq!(
            [fold(0), fold(64), fold(127), fold(128), fold(255)],
            [0, 128, 254, 254, 0]
        );
    }
}
