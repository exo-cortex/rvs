//! Custom BPM (`vis_avs/avs/vis_avs/e_custombpm.cpp`): rewrites the beat
//! for the effects after it in the same Effect List.
//!
//! vis_avs returns `SET_BEAT` / `CLR_BEAT` and the enclosing list applies it
//! to its local `is_beat`; here the effect writes `FrameCx::beat` and the
//! engine restores it when the list ends (the root included, as in the
//! original AVS; vis_avs' root ignores these flags).

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared};
use serde::{Deserialize, Serialize};

use crate::codec::Payload;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BpmMode {
    #[default]
    Fixed,
    #[serde(rename = "Skip Beats")]
    Skip,
    Invert,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CustomBpmConfig {
    pub mode: BpmMode,
    pub fixed_bpm: i64,
    pub skip: i64,
    pub skip_first_beats: i64,
}

impl Default for CustomBpmConfig {
    fn default() -> Self {
        CustomBpmConfig {
            mode: BpmMode::Fixed,
            fixed_bpm: 120,
            skip: 1,
            skip_first_beats: 0,
        }
    }
}

const SCHEMA: &[ParamSpec] = &[
    ParamSpec {
        key: "mode",
        label: "Mode",
        help: None,
        kind: ParamKind::Select {
            options: &["Fixed", "Skip Beats", "Invert"],
        },
        group: None,
    },
    ParamSpec {
        key: "fixed_bpm",
        label: "Fixed BPM",
        help: None,
        kind: ParamKind::Int { min: 6, max: 300 },
        group: None,
    },
    ParamSpec {
        key: "skip",
        label: "Skip",
        help: None,
        kind: ParamKind::Int { min: 1, max: 16 },
        group: None,
    },
    ParamSpec {
        key: "skip_first_beats",
        label: "Skip First Beats",
        help: None,
        kind: ParamKind::Int { min: 0, max: 16 },
        group: None,
    },
];
rvs_core::impl_params_via_serde!(CustomBpmConfig, SCHEMA);

impl CustomBpmConfig {
    /// `E_CustomBPM::load_legacy`: enabled, then three mode flags (later
    /// ones win), milliseconds between beats, skip, skip first.
    pub fn from_legacy(data: &[u8]) -> (Self, bool) {
        let mut p = Payload::new(data);
        let mut c = Self::default();
        let enabled = p.i32().is_none_or(|v| v != 0);
        for mode in [BpmMode::Fixed, BpmMode::Skip, BpmMode::Invert] {
            if p.i32().is_some_and(|v| v != 0) {
                c.mode = mode;
            }
        }
        // 60'000 / ms; a 0 would crash vis_avs, keep the default instead.
        if let Some(ms) = p.i32().filter(|&ms| ms != 0) {
            c.fixed_bpm = 60_000 / i64::from(ms);
        }
        if let Some(v) = p.i32() {
            c.skip = i64::from(v);
        }
        if let Some(v) = p.i32() {
            c.skip_first_beats = i64::from(v);
        }
        (c, enabled)
    }
}

#[derive(Debug, Default)]
pub struct CustomBpm {
    beat_count_in: i64,
    beat_count_out: i64,
    skip_count: i64,
    fixed_last_ms: u64,
}

impl Effect for CustomBpm {
    type Config = CustomBpmConfig;
    type Frame = ();

    const INFO: EffectInfo = EffectInfo {
        key: "misc/custom-bpm",
        group: Group::Misc,
        name: "Custom BPM",
        help: "Replaces the detected beat for the following effects.",
        legacy: Some(LegacyId::Builtin(33)),
        reference: rvs_core::Reference::Original("r_bpm.cpp"),
        can_have_children: false,
    };

    fn new(_: &CustomBpmConfig, _: &mut SetupCx<'_>) -> Self {
        CustomBpm::default()
    }

    /// `E_CustomBPM::render`.
    fn prepare(&mut self, c: &CustomBpmConfig, cx: &mut FrameCx<'_>) -> Prepared<()> {
        if cx.preinit {
            return Prepared::Passthrough;
        }
        if cx.beat {
            self.beat_count_in += 1;
        }
        if c.skip_first_beats > 0 && self.beat_count_in <= c.skip_first_beats {
            cx.beat = false; // CLR_BEAT if it was a beat, else unchanged (false)
            return Prepared::Passthrough;
        }
        cx.beat = match c.mode {
            BpmMode::Fixed => {
                #[expect(clippy::cast_possible_truncation, reason = "ms since start fit u64")]
                let now = (cx.time.seconds * 1000.0) as u64;
                let freq = (60_000 / c.fixed_bpm.max(1)).cast_unsigned();
                if now > self.fixed_last_ms.wrapping_add(freq) {
                    // Fixed mode was off for a while: resync instead of catching up.
                    if self.fixed_last_ms < now.wrapping_sub(freq * 2) {
                        self.fixed_last_ms = now;
                    } else {
                        self.fixed_last_ms += freq;
                    }
                    self.beat_count_out += 1;
                    true
                } else {
                    false
                }
            }
            BpmMode::Skip => {
                let mut beat = false;
                if cx.beat {
                    self.skip_count += 1;
                    if self.skip_count > c.skip {
                        self.skip_count = 0;
                        self.beat_count_out += 1;
                        beat = true;
                    }
                }
                beat
            }
            BpmMode::Invert => {
                if !cx.beat {
                    self.beat_count_out += 1;
                }
                !cx.beat
            }
        };
        Prepared::Passthrough
    }
}

impl Pixels<Cpu> for CustomBpm {
    type State = ();
    fn create_state(_: &CustomBpmConfig, _: &mut rvs_core::backend::CpuDevice) {}
    fn render((): &mut (), (): &(), _: &mut CpuTarget<'_>) {}
}
