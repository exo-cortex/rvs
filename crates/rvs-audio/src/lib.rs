//! # rvs-audio
//!
//! ```text
//!  AudioSource ─┐                ┌─► LegacyVisData  (2×2×576, Winamp semantics)
//!  (cpal, pw,   ├─► Ring buffer ─┼─► Spectrum(fft_size = 512 … 16384, window)
//!   file, test) ┘   per input    ├─► bands / RMS / onsets
//!                                └─► BeatDetector (legacy AVS + modern)
//! ```
//!
//! Several inputs can run at once (`InputId`); every effect picks one,
//! default = the first. Only views that some effect requested are computed.

pub mod test_signal;

pub use test_signal::TestSignal;

use rvs_core::audio::AudioFrame;

/// Identifies one input (a capture device, a file, a network stream, …).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct InputId(pub u16);

/// Something that produces interleaved stereo f32 samples.
pub trait AudioSource: Send {
    fn sample_rate(&self) -> u32;
    /// Append available samples; returns how many frames were written.
    fn read(&mut self, out: &mut Vec<[f32; 2]>) -> usize;
}

/// What a consumer wants computed from an input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct AnalysisRequest {
    pub legacy: bool,
    pub fft_size: Option<usize>,
}

/// Turns raw samples into [`AudioFrame`]s.
pub trait Analyzer: Send {
    fn analyze(&mut self, samples: &[[f32; 2]], request: AnalysisRequest) -> AudioFrame;
}
