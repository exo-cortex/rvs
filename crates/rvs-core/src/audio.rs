//! Audio *data* as effects see it. Capture and analysis live in `rvs-audio`.

/// Samples/bins per channel in the legacy Winamp vis interface.
pub const LEGACY_LEN: usize = 576;

/// Exactly what Winamp handed to vis plugins: `[spectrum|waveform][left|right][576]`.
///
/// Waveform is signed 8 bit, spectrum unsigned 8 bit (stored as `i8` in the C
/// API, kept as `u8` here). Legacy effects consume only this.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyVisData {
    pub spectrum: [[u8; LEGACY_LEN]; 2],
    pub waveform: [[i8; LEGACY_LEN]; 2],
}

impl Default for LegacyVisData {
    fn default() -> Self {
        LegacyVisData {
            spectrum: [[0; LEGACY_LEN]; 2],
            waveform: [[0; LEGACY_LEN]; 2],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Channel {
    Left,
    Right,
    Center,
}

/// One analysed audio frame for one input source.
///
/// `legacy` is always present. The modern views are optional and computed on
/// demand by `rvs-audio` (only if some effect in the preset asked for them).
#[derive(Debug, Clone, Default)]
pub struct AudioFrame {
    pub legacy: LegacyVisData,
    /// Float waveform, -1..1, at the source's native sample rate.
    pub waveform: Option<Vec<[f32; 2]>>,
    /// Magnitude spectrum with the FFT size chosen by the consumer.
    pub spectrum: Option<Spectrum>,
    /// Beat as decided by the beat detector (legacy semantics: one bool per frame).
    pub beat: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Spectrum {
    pub fft_size: usize,
    pub sample_rate: u32,
    /// `bins[channel][bin]`, linear magnitude.
    pub bins: [Vec<f32>; 2],
}
