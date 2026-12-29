//! Mirror (original `r_mirror.cpp`): copies one half of the frame onto the
//! other, flipped. Four independent directions, any combination:
//!
//! ```text
//!  top → bottom, bottom → top, left → right, right → left
//!  (applied in the order left→right, right→left, top→bottom, bottom→top)
//! ```
//!
//! * **On beat random**: on each beat a random subset of the enabled
//!   directions becomes active (`rand() % 16 & enabled`, MSVC `rand`).
//! * **Smooth**: a direction that turns on or off fades over 16 steps
//!   (`old·(16−k) + mirrored·k`, colours at 4-bit precision during the fade);
//!   each step lasts "transition duration" frames.
//!
//! Differs from the original on purpose (listed in `wiki/legacy/deviations.md`):
//! the fade state is per effect (the original shares it between all Mirrors
//! via C statics), and with an odd width or height the middle column/row
//! stays while the pixels beside it are mirrored (the original's row pointer
//! drifts one pixel per row).

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px};
use serde::{Deserialize, Serialize};

use crate::codec::Payload;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "one switch per direction, as in the original"
)]
pub struct MirrorConfig {
    pub top_to_bottom: bool,
    pub bottom_to_top: bool,
    pub left_to_right: bool,
    pub right_to_left: bool,
    pub on_beat_random: bool,
    pub smooth: bool,
    /// Frames per fade step (`slower`).
    pub transition_duration: i64,
}

impl Default for MirrorConfig {
    fn default() -> Self {
        MirrorConfig {
            top_to_bottom: true,
            bottom_to_top: false,
            left_to_right: false,
            right_to_left: false,
            on_beat_random: false,
            smooth: false,
            transition_duration: 4,
        }
    }
}

const fn flag(key: &'static str, label: &'static str) -> ParamSpec {
    ParamSpec {
        key,
        label,
        help: None,
        kind: ParamKind::Bool,
        group: None,
    }
}

const SCHEMA: &[ParamSpec] = &[
    flag("top_to_bottom", "Top to Bottom"),
    flag("bottom_to_top", "Bottom to Top"),
    flag("left_to_right", "Left to Right"),
    flag("right_to_left", "Right to Left"),
    flag("on_beat_random", "On Beat Random"),
    flag("smooth", "Smooth Transitions"),
    ParamSpec {
        key: "transition_duration",
        label: "Transition Duration",
        help: Some("Frames per fade step (of 16)."),
        kind: ParamKind::Int { min: 0, max: 16 },
        group: None,
    },
];
rvs_core::impl_params_via_serde!(MirrorConfig, SCHEMA);

/// Bit order of the original's `mode`, and the index used for fade state.
const TOP_TO_BOTTOM: u8 = 1;
const BOTTOM_TO_TOP: u8 = 2;
const LEFT_TO_RIGHT: u8 = 4;
const RIGHT_TO_LEFT: u8 = 8;

impl MirrorConfig {
    /// `load_config`: enabled, mode bits, onbeat, smooth, slower.
    pub fn from_legacy(data: &[u8]) -> (Self, bool) {
        let mut p = Payload::new(data);
        let enabled = p.i32().is_none_or(|v| v != 0);
        let mut c = Self::default();
        if let Some(m) = p.i32() {
            c.top_to_bottom = m & 1 != 0;
            c.bottom_to_top = m & 2 != 0;
            c.left_to_right = m & 4 != 0;
            c.right_to_left = m & 8 != 0;
        }
        c.on_beat_random = p.i32().is_some_and(|v| v != 0);
        c.smooth = p.i32().is_some_and(|v| v != 0);
        if let Some(v) = p.i32() {
            c.transition_duration = i64::from(v);
        }
        (c, enabled)
    }

    fn mode(&self) -> u8 {
        [
            (self.top_to_bottom, TOP_TO_BOTTOM),
            (self.bottom_to_top, BOTTOM_TO_TOP),
            (self.left_to_right, LEFT_TO_RIGHT),
            (self.right_to_left, RIGHT_TO_LEFT),
        ]
        .into_iter()
        .filter(|&(on, _)| on)
        .fold(0, |m, (_, bit)| m | bit)
    }
}

#[derive(Debug, Default)]
pub struct Mirror {
    random_mode: u8,
    last_mode: u8,
    /// Fade step per direction (0 = not fading), index = bit position.
    divisors: [u8; 4],
    /// +1 fading in, −1 fading out (stored as 255, like the original).
    inc: [u8; 4],
    frames: u64,
}

#[derive(Debug, Clone, Copy)]
pub struct MirrorFrame {
    mode: u8,
    smooth: bool,
    divisors: [u8; 4],
}

impl Effect for Mirror {
    type Config = MirrorConfig;
    type Frame = MirrorFrame;

    const INFO: EffectInfo = EffectInfo {
        key: "trans/mirror",
        group: Group::Trans,
        name: "Mirror",
        help: "Mirrors one half of the frame onto the other.",
        legacy: Some(LegacyId::Builtin(26)),
        reference: rvs_core::Reference::Original("r_mirror.cpp"),
        can_have_children: false,
    };

    fn new(_: &MirrorConfig, _: &mut SetupCx<'_>) -> Self {
        Mirror::default()
    }

    /// The control part of `C_THISCLASS::render`; the fade advances after the
    /// frame's pixels are computed, so the frame carries the divisors as they
    /// were before the step.
    fn prepare(&mut self, c: &MirrorConfig, cx: &mut FrameCx<'_>) -> Prepared<MirrorFrame> {
        if cx.preinit {
            return Prepared::Passthrough;
        }
        let mut mode = c.mode();
        if c.on_beat_random {
            if cx.beat {
                self.random_mode = u8::try_from(cx.rng.next_u15() % 16).unwrap_or(0) & mode;
            }
            mode = self.random_mode;
        }
        if mode != self.last_mode {
            let changed = mode ^ self.last_mode;
            for i in 0..4 {
                if changed & (1 << i) != 0 {
                    let was_on = self.last_mode & (1 << i) != 0;
                    self.inc[i] = if was_on { 0xff } else { 1 };
                    if self.divisors[i] == 0 {
                        self.divisors[i] = if was_on { 16 } else { 1 };
                    }
                }
            }
            self.last_mode = mode;
        }
        let frame = MirrorFrame {
            mode,
            smooth: c.smooth,
            divisors: self.divisors,
        };
        let slower = u64::try_from(c.transition_duration.max(1)).unwrap_or(1);
        self.frames += 1;
        if c.smooth && self.frames.is_multiple_of(slower) {
            for (d, inc) in self.divisors.iter_mut().zip(self.inc) {
                if *d != 0 {
                    *d = u8::try_from((u32::from(*d) + u32::from(inc)) % 16).unwrap_or(0);
                }
            }
        }
        Prepared::Render(frame)
    }
}

/// `BLEND_ADAPT`: 4-bit precision lerp, `d` of 16 from `b`.
fn adapt(a: Px, b: Px, d: u8) -> Px {
    let d = u32::from(d);
    Px(((a.0 >> 4) & 0x000f_0f0f) * (16 - d) + ((b.0 >> 4) & 0x000f_0f0f) * d)
}

impl Pixels<Cpu> for Mirror {
    type State = ();
    fn create_state(_: &MirrorConfig, _: &mut rvs_core::backend::CpuDevice) {}

    fn render((): &mut (), f: &MirrorFrame, target: &mut CpuTarget<'_>) {
        let (w, h) = (target.size.w as usize, target.size.h as usize);
        let fb = target.front_mut();
        // Active if switched on, or still fading (smooth).
        let active = |bit: u8, i: usize| f.mode & bit != 0 || (f.smooth && f.divisors[i] != 0);
        let blend = |i: usize| (f.smooth && f.divisors[i] != 0).then_some(f.divisors[i]);
        let put =
            |dst: &mut Px, src: Px, d: Option<u8>| *dst = d.map_or(src, |d| adapt(*dst, src, d));
        let (hw, hh) = (w / 2, h / 2);
        if active(LEFT_TO_RIGHT, 2) {
            for row in fb.chunks_mut(w) {
                for x in 0..hw {
                    let src = row[x];
                    put(&mut row[w - 1 - x], src, blend(2));
                }
            }
        }
        if active(RIGHT_TO_LEFT, 3) {
            for row in fb.chunks_mut(w) {
                for x in 0..hw {
                    let src = row[w - 1 - x];
                    put(&mut row[x], src, blend(3));
                }
            }
        }
        if active(TOP_TO_BOTTOM, 0) {
            for y in 0..hh {
                for x in 0..w {
                    let src = fb[y * w + x];
                    put(&mut fb[(h - 1 - y) * w + x], src, blend(0));
                }
            }
        }
        if active(BOTTOM_TO_TOP, 1) {
            for y in 0..hh {
                for x in 0..w {
                    let src = fb[(h - 1 - y) * w + x];
                    put(&mut fb[y * w + x], src, blend(1));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(mode: u8) -> MirrorFrame {
        MirrorFrame {
            mode,
            smooth: false,
            divisors: [0; 4],
        }
    }

    fn apply(f: MirrorFrame, img: &mut [Px], w: u32, h: u32) {
        let size = rvs_core::Size { w, h };
        let mut back = vec![Px(0); img.len()];
        let mut buffers: [Option<rvs_core::Image>; 8] = Default::default();
        Mirror::render(
            &mut (),
            &f,
            &mut CpuTarget::new(size, img, &mut back, &mut buffers),
        );
    }

    #[test]
    fn directions() {
        // 3×2:  1 2 3 / 4 5 6
        let base: Vec<Px> = (1..=6).map(Px).collect();
        let mut img = base.clone();
        apply(frame(LEFT_TO_RIGHT), &mut img, 3, 2);
        assert_eq!(
            img.iter().map(|p| p.0).collect::<Vec<_>>(),
            [1, 2, 1, 4, 5, 4]
        );
        let mut img = base.clone();
        apply(frame(BOTTOM_TO_TOP), &mut img, 3, 2);
        assert_eq!(
            img.iter().map(|p| p.0).collect::<Vec<_>>(),
            [4, 5, 6, 4, 5, 6]
        );
        let mut img = base;
        apply(frame(LEFT_TO_RIGHT | TOP_TO_BOTTOM), &mut img, 3, 2);
        assert_eq!(
            img.iter().map(|p| p.0).collect::<Vec<_>>(),
            [1, 2, 1, 1, 2, 1]
        );
    }

    #[test]
    fn fade_steps_through_sixteenths() {
        // Halfway through a fade (8/16): 4-bit average of black and white.
        assert_eq!(adapt(Px(0), Px(0x00ff_ffff), 8).0, 0x0078_7878);
        let mut m = Mirror::default();
        let c = MirrorConfig {
            smooth: true,
            transition_duration: 1,
            ..MirrorConfig::default()
        };
        let mut rng = rvs_core::frame::LegacyRng::new(1);
        let mut render = rvs_core::RenderState::ZERO;
        let mut globals = rvs_core::frame::Globals::default();
        let audio = rvs_core::audio::AudioFrame::default();
        let mut divs = Vec::new();
        for _ in 0..17 {
            let mut cx = FrameCx {
                size: rvs_core::Size { w: 2, h: 2 },
                audio: &audio,
                beat: false,
                preinit: false,
                time: rvs_core::FrameTime::default(),
                enabled: true,
                render: &mut render,
                globals: &mut globals,
                rng: &mut rng,
            };
            let Prepared::Render(f) = m.prepare(&c, &mut cx) else {
                panic!()
            };
            divs.push(f.divisors[0]);
        }
        // Top→bottom switches on: fades in 1..15, then plain copy (0).
        assert_eq!(
            divs,
            [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 0, 0]
        );
    }
}
