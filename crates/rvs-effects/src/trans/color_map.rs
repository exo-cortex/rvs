//! Color Map (APE "Color Map", no 2.81 source): a key (a channel, the sum,
//! max or average) indexes one of 8 gradient maps; the map colour replaces
//! or blends with the pixel. On beats it can cycle between enabled maps,
//! fading over `256 / speed` frames.
//!
//! Reference: vis_avs `e_colormap.cpp` (reconstructed from the decompiled
//! colormap.ape v1.3), as on its `dev` branch: `main` blends each gradient
//! segment backwards (its `blend_adjustable` weights were swapped, fixed on
//! `dev`). The blends follow the SSSE3 path vis_avs runs (all four bytes,
//! 50/50 rounds up, the average key rounds); its C fallback differs.

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamPath, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px, Rgb};
use serde::{Deserialize, Serialize};

use crate::codec::Payload;
use crate::render::clear_screen::rgb_from_legacy;

const MAPS: usize = 8;
const STEPS: i64 = 256;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ColorKey {
    Red,
    Green,
    Blue,
    #[serde(rename = "(R+G+B)/2")]
    SumHalf,
    #[serde(rename = "Max(R,G,B)")]
    Max,
    #[default]
    #[serde(rename = "(R+G+B)/3")]
    Average,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MapBlend {
    #[default]
    Replace,
    Additive,
    Maximum,
    Minimum,
    #[serde(rename = "50/50")]
    FiftyFifty,
    #[serde(rename = "Subtractive 1")]
    Sub1,
    #[serde(rename = "Subtractive 2")]
    Sub2,
    Multiply,
    Xor,
    Adjustable,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MapCycle {
    #[default]
    None,
    #[serde(rename = "On Beat, Random")]
    BeatRandom,
    #[serde(rename = "On Beat, Sequential")]
    BeatSequential,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapColor {
    /// 0..=255 along the map.
    pub position: i64,
    pub color: Rgb,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Map {
    pub enabled: bool,
    pub colors: Vec<MapColor>,
}

impl Default for Map {
    fn default() -> Self {
        let c = |position, v| MapColor {
            position,
            color: Rgb { r: v, g: v, b: v },
        };
        Map {
            enabled: false,
            colors: vec![c(0, 0), c(255, 255)],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColorMapConfig {
    pub key: ColorKey,
    pub blend_mode: MapBlend,
    pub map_cycle: MapCycle,
    pub adjustable_alpha: i64,
    /// Ignore beats until the previous fade has finished.
    pub dont_skip_fast_beats: bool,
    pub cycle_speed: i64,
    pub maps: Vec<Map>,
}

impl Default for ColorMapConfig {
    fn default() -> Self {
        let mut maps = vec![Map::default(); MAPS];
        maps[0].enabled = true;
        ColorMapConfig {
            key: ColorKey::Red,
            blend_mode: MapBlend::Replace,
            map_cycle: MapCycle::None,
            adjustable_alpha: 0,
            dont_skip_fast_beats: false,
            cycle_speed: 11,
            maps,
        }
    }
}

const COLOR_ITEM: &[ParamSpec] = &[
    ParamSpec {
        key: "position",
        label: "Position",
        help: None,
        kind: ParamKind::Int { min: 0, max: 255 },
        group: None,
    },
    ParamSpec {
        key: "color",
        label: "Color",
        help: None,
        kind: ParamKind::Color,
        group: None,
    },
];
const MAP_ITEM: &[ParamSpec] = &[
    ParamSpec {
        key: "enabled",
        label: "Enabled",
        help: None,
        kind: ParamKind::Bool,
        group: None,
    },
    ParamSpec {
        key: "colors",
        label: "Colors",
        help: None,
        kind: ParamKind::List {
            item: COLOR_ITEM,
            min_len: 1,
            max_len: 256,
        },
        group: None,
    },
];
const SCHEMA: &[ParamSpec] = &[
    ParamSpec {
        key: "key",
        label: "Key",
        help: None,
        kind: ParamKind::Select {
            options: &[
                "Red",
                "Green",
                "Blue",
                "(R+G+B)/2",
                "Max(R,G,B)",
                "(R+G+B)/3",
            ],
        },
        group: None,
    },
    ParamSpec {
        key: "blend_mode",
        label: "Blend Mode",
        help: None,
        kind: ParamKind::Select {
            options: &[
                "Replace",
                "Additive",
                "Maximum",
                "Minimum",
                "50/50",
                "Subtractive 1",
                "Subtractive 2",
                "Multiply",
                "Xor",
                "Adjustable",
            ],
        },
        group: None,
    },
    ParamSpec {
        key: "map_cycle",
        label: "Map Cycling",
        help: None,
        kind: ParamKind::Select {
            options: &["None", "On Beat, Random", "On Beat, Sequential"],
        },
        group: None,
    },
    ParamSpec {
        key: "adjustable_alpha",
        label: "Adjustable Blend",
        help: None,
        kind: ParamKind::Int { min: 0, max: 255 },
        group: None,
    },
    ParamSpec {
        key: "dont_skip_fast_beats",
        label: "Don't Skip Fast Beats",
        help: None,
        kind: ParamKind::Bool,
        group: None,
    },
    ParamSpec {
        key: "cycle_speed",
        label: "Cycle Speed",
        help: None,
        kind: ParamKind::Int { min: 1, max: 64 },
        group: None,
    },
    ParamSpec {
        key: "maps",
        label: "Maps",
        help: None,
        kind: ParamKind::List {
            item: MAP_ITEM,
            min_len: 8,
            max_len: 8,
        },
        group: None,
    },
];
rvs_core::impl_params_via_serde!(ColorMapConfig, SCHEMA);

impl ColorMapConfig {
    /// `load_legacy`: key, blend mode, cycle mode (ints); alpha, unused,
    /// don't-skip, speed (bytes); 8 map headers (enabled, length, id,
    /// 48-byte file name); then each map's colours (position, colour, id),
    /// stopping at the first map that doesn't fit.
    pub fn from_legacy(data: &[u8]) -> Self {
        let mut c = Self::default();
        if data.len() < 16 {
            return c;
        }
        let mut p = Payload::new(data);
        c.key = match p.i32().unwrap_or(0) {
            0 => ColorKey::Red,
            1 => ColorKey::Green,
            2 => ColorKey::Blue,
            3 => ColorKey::SumHalf,
            4 => ColorKey::Max,
            _ => ColorKey::Average,
        };
        c.blend_mode = match p.i32().unwrap_or(0) {
            1 => MapBlend::Additive,
            2 => MapBlend::Maximum,
            3 => MapBlend::Minimum,
            4 => MapBlend::FiftyFifty,
            5 => MapBlend::Sub1,
            6 => MapBlend::Sub2,
            7 => MapBlend::Multiply,
            8 => MapBlend::Xor,
            9 => MapBlend::Adjustable,
            _ => MapBlend::Replace,
        };
        c.map_cycle = match p.i32().unwrap_or(0) {
            1 => MapCycle::BeatRandom,
            2 => MapCycle::BeatSequential,
            _ => MapCycle::None,
        };
        let bytes = p.bytes(4).unwrap_or(&[0; 4]);
        c.adjustable_alpha = i64::from(bytes[0]);
        c.dont_skip_fast_beats = bytes[2] != 0;
        c.cycle_speed = i64::from(bytes[3]);
        let mut lengths = [0usize; MAPS];
        for (map, len) in c.maps.iter_mut().zip(&mut lengths) {
            if let Some(h) = p.bytes(60) {
                let int = |o: usize| i32::from_le_bytes([h[o], h[o + 1], h[o + 2], h[o + 3]]);
                map.enabled = int(0) != 0;
                *len = usize::try_from(int(4)).unwrap_or(0);
            }
        }
        for (map, &len) in c.maps.iter_mut().zip(&lengths) {
            map.colors.clear();
            let mut complete = true;
            for _ in 0..len {
                if let (Some(position), Some(color), Some(_id)) = (p.i32(), p.i32(), p.i32()) {
                    map.colors.push(MapColor {
                        position: i64::from(position),
                        color: rgb_from_legacy(color),
                    });
                } else {
                    complete = false;
                    break;
                }
            }
            if !complete {
                break;
            }
        }
        c
    }
}

/// `lut_u8_multiply[a][b]` = `a·b / 255`.
fn lut(a: u32, b: u32) -> u32 {
    a * b / 255
}

/// `blend_adjustable_rgb0_8_c` (vis_avs `dev`): `src1·(255−v) + src2·v`
/// per channel through the table, top byte 0.
fn adjustable(src1: u32, src2: u32, v: u32) -> u32 {
    let (v, iv) = (v & 0xff, 0xff - (v & 0xff));
    [0, 8, 16]
        .iter()
        .map(|&s| (lut((src1 >> s) & 0xff, iv) + lut((src2 >> s) & 0xff, v)) << s)
        .fold(0, |a, b| a | b)
}

/// `bake_full_map`: the 256-entry gradient of one map.
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "the reference's float lerp"
)]
fn bake(map: &Map) -> [u32; 256] {
    let mut out = [0u32; 256];
    let mut colors: Vec<(i64, u32)> = map
        .colors
        .iter()
        .map(|c| (c.position, Px::from(c.color).0))
        .collect();
    if colors.is_empty() {
        return out;
    }
    colors.sort_unstable();
    let mut i: i64 = 0;
    let fill = |out: &mut [u32; 256], i: &mut i64, until: i64, f: &dyn Fn(i64) -> u32| {
        while *i < until.min(256) {
            out[*i as usize] = f(*i);
            *i += 1;
        }
    };
    let first = colors[0];
    fill(&mut out, &mut i, first.0, &|_| first.1);
    for pair in colors.windows(2) {
        let ((fp, fc), (tp, tc)) = (pair[0], pair[1]);
        fill(&mut out, &mut i, tp, &|k| {
            let lerp = (256.0 * (k - fp) as f32 / (tp - fp) as f32) as u32;
            adjustable(fc, tc, lerp)
        });
    }
    let last = colors[colors.len() - 1];
    fill(&mut out, &mut i, 256, &|_| last.1);
    out
}

#[derive(Debug)]
pub struct ColorMap {
    baked: Vec<[u32; 256]>,
    current: usize,
    next: usize,
    step: i64,
}

impl ColorMap {
    fn bake_all(&mut self, c: &ColorMapConfig) {
        self.baked = c.maps.iter().map(bake).collect();
        self.baked.resize(MAPS, [0; 256]);
    }
}

#[derive(Debug, Clone)]
pub struct MapFrame {
    map: Box<[u32; 256]>,
    key: ColorKey,
    blend: MapBlend,
    alpha: u32,
}

impl Effect for ColorMap {
    type Config = ColorMapConfig;
    type Frame = MapFrame;

    const INFO: EffectInfo = EffectInfo {
        key: "trans/color-map",
        group: Group::Trans,
        name: "Color Map",
        help: "Maps a key of each pixel through a colour gradient.",
        legacy: Some(LegacyId::Ape("Color Map")),
        reference: rvs_core::Reference::VisAvs("e_colormap.cpp"),
        can_have_children: false,
    };

    fn new(c: &ColorMapConfig, _: &mut SetupCx<'_>) -> Self {
        let first = c.maps.iter().position(|m| m.enabled).unwrap_or(0);
        let mut s = ColorMap {
            baked: Vec::new(),
            current: first,
            next: first,
            step: STEPS,
        };
        s.bake_all(c);
        s
    }

    fn reconfigure(&mut self, c: &ColorMapConfig, _: &ParamPath, _: &mut SetupCx<'_>) {
        self.bake_all(c);
        if c.map_cycle == MapCycle::None {
            self.next = self.current;
        }
    }

    /// `animate_map_frame`.
    fn prepare(&mut self, c: &ColorMapConfig, cx: &mut FrameCx<'_>) -> Prepared<MapFrame> {
        if cx.preinit {
            return Prepared::Passthrough;
        }
        let enabled = |i: usize| c.maps.get(i).is_some_and(|m| m.enabled);
        self.next %= MAPS;
        let map = if c.map_cycle == MapCycle::None {
            self.step = 0;
            self.baked[self.current]
        } else {
            self.step = (self.step + c.cycle_speed).min(STEPS);
            if cx.beat && (!c.dont_skip_fast_beats || self.step == STEPS) {
                if (0..MAPS).any(enabled) {
                    loop {
                        self.next = if c.map_cycle == MapCycle::BeatRandom {
                            cx.rng.next_u15() as usize % MAPS
                        } else {
                            (self.next + 1) % MAPS
                        };
                        if enabled(self.next) {
                            break;
                        }
                    }
                }
                self.step = 0;
            }
            if self.step == STEPS {
                self.current = self.next;
            }
            if self.step == 0 || self.step == STEPS || self.current == self.next {
                self.baked[self.current]
            } else {
                let (a, b) = (&self.baked[self.current], &self.baked[self.next]);
                let v = u32::try_from(self.step).unwrap_or(0);
                std::array::from_fn(|i| adjustable(a[i], b[i], v))
            }
        };
        Prepared::Render(MapFrame {
            map: Box::new(map),
            key: c.key,
            blend: c.blend_mode,
            alpha: u32::try_from(c.adjustable_alpha & 0xff).unwrap_or(0),
        })
    }
}

/// Per byte over all four bytes (the SSSE3 path).
fn bytes4(a: u32, b: u32, f: impl Fn(u32, u32) -> u32) -> u32 {
    [0, 8, 16, 24]
        .iter()
        .map(|&s| (f((a >> s) & 0xff, (b >> s) & 0xff) & 0xff) << s)
        .fold(0, |x, y| x | y)
}

fn key_of(key: ColorKey, c: u32) -> usize {
    let (r, g, b) = ((c >> 16) & 0xff, (c >> 8) & 0xff, c & 0xff);
    (match key {
        ColorKey::Red => r,
        ColorKey::Green => g,
        ColorKey::Blue => b,
        ColorKey::SumHalf => ((r + g + b) >> 1).min(255),
        ColorKey::Max => r.max(g).max(b),
        // SSSE3: float divide, rounded (never exactly .5): (sum + 1) / 3.
        ColorKey::Average => (r + g + b + 1) / 3,
    }) as usize
}

impl Pixels<Cpu> for ColorMap {
    type State = ();
    fn create_state(_: &ColorMapConfig, _: &mut rvs_core::backend::CpuDevice) {}
    fn render((): &mut (), f: &MapFrame, t: &mut CpuTarget<'_>) {
        let v = f.alpha;
        for p in t.front_mut() {
            let fb = p.0;
            let c = f.map[key_of(f.key, fb)];
            p.0 = match f.blend {
                MapBlend::Replace => c,
                MapBlend::Additive => bytes4(fb, c, |a, b| (a + b).min(255)),
                MapBlend::Maximum => bytes4(fb, c, u32::max),
                MapBlend::Minimum => bytes4(fb, c, u32::min),
                MapBlend::FiftyFifty => bytes4(fb, c, |a, b| (a + b + 1) >> 1),
                MapBlend::Sub1 => bytes4(fb, c, u32::saturating_sub),
                MapBlend::Sub2 => bytes4(c, fb, u32::saturating_sub),
                MapBlend::Multiply => bytes4(fb, c, |a, b| (a * b) >> 8),
                MapBlend::Xor => fb ^ c,
                MapBlend::Adjustable => bytes4(fb, c, |a, b| (a * (255 - v) + b * v) >> 8),
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gradient_runs_from_first_to_second_color() {
        let m = Map::default();
        let b = bake(&m);
        assert_eq!((b[0] & 0xff, b[128] & 0xff, b[255] & 0xff), (0, 128, 255));
        assert!(b[64] & 0xff < b[192] & 0xff);
    }

    #[test]
    fn average_key_rounds() {
        assert_eq!(
            [
                key_of(ColorKey::Average, 0x0000_0002),
                key_of(ColorKey::Average, 0x0000_0001)
            ],
            [1, 0]
        );
    }
}
