//! Per-frame and setup contexts handed to the control step.

use crate::audio::AudioFrame;
use crate::blend::BlendMode;
use crate::memory::{GMEGABUF_BLOCKS, PagedMemory};
use crate::pixel::{Image, Size};
use crate::types::EelNum;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FrameTime {
    pub index: u64,
    pub seconds: f64,
    pub dt: f64,
}

/// Preset-global drawing state that effects mutate *in chain order*.
///
/// Legacy AVS keeps this in the global `g_line_blend_mode`, written by
/// "Set Render Mode" and read by every later line-drawing effect. Here it is
/// explicit state threaded through `prepare`; effects copy what they need
/// into their `Frame`, so the pixel stage needs no global state at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderState {
    pub line_blend: BlendMode,
    pub line_width: u8,
}

impl RenderState {
    /// `g_line_blend_mode = 0`: the value at preset start and what every
    /// Effect List sets for its children (`vis_avs/avs/vis_avs/e_effectlist.cpp:367`).
    /// Line width 0 is kept as is; line drawers treat it like 1 **(verify)**.
    pub const ZERO: RenderState = RenderState {
        line_blend: BlendMode::Replace,
        line_width: 0,
    };
}

impl Default for RenderState {
    fn default() -> Self {
        RenderState::ZERO
    }
}

/// EEL state shared across all effects of a running preset
/// (`reg00`..`reg99`, `gmegabuf`, the `rand()` generator). Data only; the VM
/// lives in `rvs-eel`. In vis_avs the registers and the generator are
/// process-wide; here they are per engine.
#[derive(Debug, Clone)]
pub struct Globals {
    pub reg: [EelNum; 100],
    pub gmegabuf: PagedMemory,
    pub eel_rng: EelRng,
}

impl Default for Globals {
    fn default() -> Self {
        Globals {
            reg: [0.0; 100],
            gmegabuf: PagedMemory::new(GMEGABUF_BLOCKS),
            eel_rng: EelRng::default(),
        }
    }
}

/// EEL's `rand()` source: MT19937 seeded with `0x4141f00d`
/// (`genrand_int32`, `vis_avs/avs/3rdparty/WDL-EEL2/eel2/nseel-cfunc.c:42`).
#[derive(Debug, Clone)]
pub struct EelRng {
    mt: Box<[u32; 624]>,
    index: usize,
}

impl Default for EelRng {
    fn default() -> Self {
        let mut mt = Box::new([0u32; 624]);
        mt[0] = 0x4141_f00d;
        for i in 1..624 {
            mt[i] = 1_812_433_253u32
                .wrapping_mul(mt[i - 1] ^ (mt[i - 1] >> 30))
                .wrapping_add(i as u32);
        }
        EelRng { mt, index: 624 }
    }
}

impl EelRng {
    pub fn next_u32(&mut self) -> u32 {
        const UPPER: u32 = 0x8000_0000;
        const LOWER: u32 = 0x7fff_ffff;
        const MAG: [u32; 2] = [0, 0x9908_b0df];
        let mt = &mut self.mt;
        if self.index >= 624 {
            for k in 0..624 {
                let y = (mt[k] & UPPER) | (mt[(k + 1) % 624] & LOWER);
                mt[k] = mt[(k + 397) % 624] ^ (y >> 1) ^ MAG[(y & 1) as usize];
            }
            self.index = 0;
        }
        let mut y = mt[self.index];
        self.index += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^ (y >> 18)
    }
}

/// The C runtime `rand()` of MSVC, which legacy effects (not EEL, see
/// [`EelRng`]) were built against. Needed for bit-exact golden-frame tests; modern
/// effects should use a proper RNG.
#[derive(Debug, Clone)]
pub struct LegacyRng(u32);

impl LegacyRng {
    pub const fn new(seed: u32) -> LegacyRng {
        LegacyRng(seed)
    }
    /// 0..=0x7fff, exactly like MSVC.
    pub fn next_u15(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(214_013).wrapping_add(2_531_011);
        (self.0 >> 16) & 0x7fff
    }
}

/// Everything `Effect::prepare` may look at. Note what's missing: pixels.
#[derive(Debug)]
pub struct FrameCx<'a> {
    pub size: Size,
    pub audio: &'a AudioFrame,
    /// Mutable: Custom BPM rewrites the beat for the effects after it.
    pub beat: bool,
    /// Legacy "pre-init" frame (`is_beat & 0x80000000` in AVS): run control
    /// logic, skip pixel work.
    pub preinit: bool,
    pub time: FrameTime,
    /// The current node's enabled flag. The engine skips disabled effects
    /// (original AVS: each effect returns early), so this matters only to
    /// Effect Lists, which run anyway because on-beat frames can enable them.
    pub enabled: bool,
    pub render: &'a mut RenderState,
    pub globals: &'a mut Globals,
    pub rng: &'a mut LegacyRng,
}

/// Loads external resources (images, videos, kernels) by preset-relative name.
pub trait Resources: std::fmt::Debug {
    fn image(&self, name: &str) -> Result<Image, ResourceError>;

    /// Any other file next to the preset, as bytes (AVS Trans `#include`).
    fn file(&self, name: &str) -> Result<Vec<u8>, ResourceError> {
        Err(ResourceError {
            name: name.into(),
            reason: "no files".into(),
        })
    }

    /// A font file (TrueType/OpenType bytes) for a font name such as `"Arial"`.
    fn font(&self, name: &str) -> Result<std::sync::Arc<[u8]>, ResourceError> {
        Err(ResourceError {
            name: name.into(),
            reason: "no fonts".into(),
        })
    }
}

#[derive(Debug, thiserror::Error)]
#[error("cannot load resource `{name}`: {reason}")]
pub struct ResourceError {
    pub name: String,
    pub reason: String,
}

/// Context for construction and reconfiguration.
#[derive(Debug)]
pub struct SetupCx<'a> {
    pub size: Size,
    pub globals: &'a mut Globals,
    pub resources: &'a dyn Resources,
}

#[cfg(test)]
mod tests {
    use super::{EelRng, LegacyRng};

    #[test]
    fn legacy_rng_matches_msvc() {
        // srand(1); rand() x3 on MSVC = 41, 18467, 6334
        let mut r = LegacyRng::new(1);
        assert_eq!(
            [r.next_u15(), r.next_u15(), r.next_u15()],
            [41, 18467, 6334]
        );
    }

    #[test]
    fn eel_rng_matches_wdl_eel2() {
        // Reference: vis_avs' genrand_int32 compiled with gcc.
        let mut r = EelRng::default();
        let first: Vec<u32> = (0..5).map(|_| r.next_u32()).collect();
        assert_eq!(
            first,
            [
                978_073_627,
                1_463_485_156,
                3_838_205_119,
                4_078_471_044,
                2_933_071_772
            ]
        );
        for _ in 5..1000 {
            r.next_u32();
        }
        assert_eq!(r.next_u32(), 969_314_684);
    }
}
