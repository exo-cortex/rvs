//! A deterministic stand-in for real audio, so presets move before capture
//! exists: a beat at a fixed BPM, a kick-like pulse after each beat, and two
//! tones in the waveform; the spectrum is a decaying slope that swells with
//! the pulse.

use std::f64::consts::TAU;

use rvs_core::audio::{AudioFrame, LEGACY_LEN, LegacyVisData};

#[derive(Debug, Clone)]
pub struct TestSignal {
    pub bpm: f64,
    last_beat: Option<u64>,
}

impl TestSignal {
    pub fn new(bpm: f64) -> Self {
        TestSignal {
            bpm,
            last_beat: None,
        }
    }

    /// The audio frame at `seconds`; `beat` is true on the first call
    /// after each beat time.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "samples are clamped to 8 bit; indices are small"
    )]
    pub fn frame(&mut self, seconds: f64) -> AudioFrame {
        let period = 60.0 / self.bpm.max(1.0);
        let beat_index = (seconds / period) as u64;
        let beat = self.last_beat != Some(beat_index);
        self.last_beat = Some(beat_index);
        let since = seconds - beat_index as f64 * period;
        let pulse = (-since * 8.0).exp();

        let mut legacy = LegacyVisData::default();
        for ch in 0..2 {
            for i in 0..LEGACY_LEN {
                let t = seconds + i as f64 / 44_100.0;
                let tone = (TAU * 110.0 * t).sin() * (0.3 + 0.6 * pulse)
                    + (TAU * (440.0 + ch as f64 * 3.0) * t).sin() * 0.25;
                legacy.waveform[ch][i] = (tone * 110.0).clamp(-127.0, 127.0) as i8;
                let slope = (-(i as f64) / 60.0).exp();
                legacy.spectrum[ch][i] =
                    (255.0 * slope * (0.35 + 0.65 * pulse)).clamp(0.0, 255.0) as u8;
            }
        }
        AudioFrame {
            legacy,
            beat,
            ..AudioFrame::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beats_at_the_bpm() {
        let mut s = TestSignal::new(120.0);
        let beats: Vec<bool> = (0..61).map(|f| s.frame(f64::from(f) / 60.0).beat).collect();
        // 120 BPM at 60 fps: frames 0, 30, 60.
        let at: Vec<usize> = beats
            .iter()
            .enumerate()
            .filter(|(_, b)| **b)
            .map(|(i, _)| i)
            .collect();
        assert_eq!(at, [0, 30, 60]);
    }
}
