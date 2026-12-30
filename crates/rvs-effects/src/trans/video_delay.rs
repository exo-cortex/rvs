//! Video Delay (APE "Holden04: Video Delay", no 2.81 source): shows the
//! frame from `delay` frames ago, or from `delay` beats ago (measured in
//! frames between the last two beats, at most 400).
//!
//! Reference: vis_avs `e_videodelay.cpp` (`dev`): a ring of frames whose
//! length follows the delay. Growing within the allocated capacity repeats
//! the oldest frame; growing beyond it (and any resize) starts over with
//! black frames; shrinking keeps the newest frames. Differs on purpose
//! (`wiki/legacy/deviations.md`): the saved delay is used from the start
//! (vis_avs keeps its constructor's 10 frames until the delay is edited).

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamPath, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px};
use serde::{Deserialize, Serialize};

use crate::codec::Payload;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VideoDelayConfig {
    pub use_beats: bool,
    /// Frames (≤ 200) or beats (≤ 16).
    pub delay: i64,
}

impl Default for VideoDelayConfig {
    fn default() -> Self {
        VideoDelayConfig {
            use_beats: false,
            delay: 10,
        }
    }
}

const SCHEMA: &[ParamSpec] = &[
    ParamSpec {
        key: "use_beats",
        label: "Use Beats",
        help: None,
        kind: ParamKind::Bool,
        group: None,
    },
    ParamSpec {
        key: "delay",
        label: "Delay",
        help: None,
        kind: ParamKind::Int { min: 0, max: 200 },
        group: None,
    },
];
rvs_core::impl_params_via_serde!(VideoDelayConfig, SCHEMA);

impl VideoDelayConfig {
    /// `load_legacy`: enabled (only 1), use beats (only 1), delay (clamped
    /// to 16 beats / 200 frames).
    pub fn from_legacy(data: &[u8]) -> (Self, bool) {
        let mut p = Payload::new(data);
        let mut c = Self::default();
        let enabled = p.i32().is_none_or(|v| v == 1);
        c.use_beats = p.i32() == Some(1);
        if let Some(v) = p.i32() {
            c.delay = i64::from(v).min(if c.use_beats { 16 } else { 200 });
        }
        (c, enabled)
    }
}

#[derive(Debug)]
pub struct VideoDelay {
    frame_delay: usize,
    frames_since_beat: usize,
}

impl VideoDelay {
    fn reset(&mut self, c: &VideoDelayConfig) {
        self.frames_since_beat = 0;
        self.frame_delay = if c.use_beats {
            0
        } else {
            usize::try_from(c.delay).unwrap_or(0)
        };
    }
}

impl Effect for VideoDelay {
    type Config = VideoDelayConfig;
    /// Delay in frames and whether it follows beats (for the capacity).
    type Frame = (usize, bool);

    const INFO: EffectInfo = EffectInfo {
        key: "trans/video-delay",
        group: Group::Trans,
        name: "Video Delay",
        help: "Shows an older frame.",
        legacy: Some(LegacyId::Ape("Holden04: Video Delay")),
        reference: rvs_core::Reference::VisAvs("e_videodelay.cpp"),
        can_have_children: false,
    };

    fn new(c: &VideoDelayConfig, _: &mut SetupCx<'_>) -> Self {
        let mut v = VideoDelay {
            frame_delay: 0,
            frames_since_beat: 0,
        };
        v.reset(c);
        v
    }

    fn reconfigure(&mut self, c: &VideoDelayConfig, _: &ParamPath, _: &mut SetupCx<'_>) {
        self.reset(c);
    }

    fn prepare(&mut self, c: &VideoDelayConfig, cx: &mut FrameCx<'_>) -> Prepared<(usize, bool)> {
        if cx.preinit {
            return Prepared::Passthrough;
        }
        if c.use_beats {
            if cx.beat {
                let d = usize::try_from(c.delay).unwrap_or(0);
                self.frame_delay = (self.frames_since_beat * d).min(400);
                self.frames_since_beat = 0;
            }
            self.frames_since_beat += 1;
        }
        if self.frame_delay == 0 {
            Prepared::Passthrough
        } else {
            Prepared::Render((self.frame_delay, c.use_beats))
        }
    }
}

/// The ring: `frames.len()` is the capacity, `len` the current delay.
#[derive(Debug, Default)]
pub struct Ring {
    frames: Vec<Vec<Px>>,
    len: usize,
    pos: usize,
    frame_size: usize,
}

impl Ring {
    fn allocate(&mut self, delay: usize, use_beats: bool, frame: usize, cap_400: bool) {
        let cap = if use_beats {
            if cap_400 {
                (2 * delay).min(400).max(delay)
            } else {
                2 * delay
            }
        } else {
            delay
        };
        self.frames = vec![vec![Px(0); frame]; cap];
        self.pos = 0;
    }

    /// The resizing in `E_VideoDelay::render`, in whole frames.
    fn resize(&mut self, delay: usize, use_beats: bool, frame: usize) {
        if frame != self.frame_size {
            self.allocate(delay, use_beats, frame, false);
            self.frame_size = frame;
            self.len = delay;
            return;
        }
        let old = self.len;
        if delay > old {
            if delay > self.frames.len() {
                self.allocate(delay, use_beats, frame, true);
            } else {
                // Move the tail (pos..old) to the end, fill the gap with its first frame.
                let tail = old - self.pos;
                let d = delay - tail;
                for k in (0..tail).rev() {
                    self.frames[d + k] = self.frames[self.pos + k].clone();
                }
                for l in self.pos..d {
                    self.frames[l] = self.frames[d].clone();
                }
            }
        } else if delay < old {
            let preseg = self.pos + 1;
            if preseg > delay {
                for k in 0..delay {
                    self.frames[k] = self.frames[preseg - delay + k].clone();
                }
                self.pos = delay - 1;
            } else if preseg < delay {
                let n = delay - preseg;
                for k in 0..n {
                    self.frames[self.pos + 1 + k] = self.frames[old + preseg - delay + k].clone();
                }
            }
        }
        self.len = delay;
    }
}

impl Pixels<Cpu> for VideoDelay {
    type State = Ring;

    fn create_state(_: &VideoDelayConfig, _: &mut rvs_core::backend::CpuDevice) -> Ring {
        Ring::default()
    }

    fn render(ring: &mut Ring, &(delay, use_beats): &(usize, bool), t: &mut CpuTarget<'_>) {
        let frame = t.size.area();
        if ring.len != delay || ring.frame_size != frame {
            ring.resize(delay, use_beats, frame);
        }
        let (src, dst) = t.src_dst();
        dst.copy_from_slice(&ring.frames[ring.pos]);
        ring.frames[ring.pos].copy_from_slice(src);
        ring.pos += 1;
        if ring.pos >= ring.len {
            ring.pos = 0;
        }
        t.swap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delays_by_n_frames() {
        let mut ring = Ring::default();
        ring.resize(2, false, 1);
        let mut out = Vec::new();
        for i in 1..=5u32 {
            out.push(ring.frames[ring.pos][0].0);
            ring.frames[ring.pos][0] = Px(i);
            ring.pos = (ring.pos + 1) % ring.len;
        }
        assert_eq!(out, [0, 0, 1, 2, 3]);
    }
}
