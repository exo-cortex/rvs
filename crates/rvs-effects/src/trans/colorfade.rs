//! Colorfade (original `r_colorfade.cpp`): each pixel is classed by which
//! channel dominates (4 classes) and its channels are shifted by three
//! fader values in a class-dependent order; on beats the faders can jump
//! (to set or random values) and step back by 1 per frame.

#![expect(
    clippy::many_single_char_names,
    reason = "names as in the original (r, g, b, …)"
)]

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px};
use serde::{Deserialize, Serialize};

use crate::codec::Payload;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColorfadeConfig {
    pub faders: [i64; 3],
    pub beat_faders: [i64; 3],
    /// Jump on beats and step back (bit 4 of the legacy `enabled`).
    pub on_beat: bool,
    /// The jump goes to random values (bit 2).
    pub on_beat_random: bool,
}

impl Default for ColorfadeConfig {
    fn default() -> Self {
        ColorfadeConfig {
            faders: [8, -8, -8],
            beat_faders: [8, -8, -8],
            on_beat: false,
            on_beat_random: false,
        }
    }
}

const FADER: ParamSpec = ParamSpec {
    key: "fader",
    label: "Fader",
    help: None,
    kind: ParamKind::Int { min: -32, max: 32 },
    group: None,
};
const SCHEMA: &[ParamSpec] = &[
    ParamSpec {
        key: "faders",
        label: "Faders",
        help: None,
        kind: ParamKind::List {
            item: &[FADER],
            min_len: 3,
            max_len: 3,
        },
        group: None,
    },
    ParamSpec {
        key: "beat_faders",
        label: "Beat Faders",
        help: None,
        kind: ParamKind::List {
            item: &[FADER],
            min_len: 3,
            max_len: 3,
        },
        group: None,
    },
    ParamSpec {
        key: "on_beat",
        label: "On Beat Change",
        help: None,
        kind: ParamKind::Bool,
        group: None,
    },
    ParamSpec {
        key: "on_beat_random",
        label: "Random On Beat",
        help: None,
        kind: ParamKind::Bool,
        group: None,
    },
];
rvs_core::impl_params_via_serde!(ColorfadeConfig, SCHEMA);

impl ColorfadeConfig {
    /// `load_config`: enabled (bits 1 on, 2 random, 4 on beat), 3 faders,
    /// 3 beat faders (missing → the faders).
    pub fn from_legacy(data: &[u8]) -> (Self, bool) {
        let mut p = Payload::new(data);
        let mut c = Self::default();
        let flags = p.i32().unwrap_or(1);
        for f in &mut c.faders {
            if let Some(v) = p.i32() {
                *f = i64::from(v);
            }
        }
        c.beat_faders = c.faders;
        for f in &mut c.beat_faders {
            if let Some(v) = p.i32() {
                *f = i64::from(v);
            }
        }
        c.on_beat = flags & 4 != 0;
        c.on_beat_random = flags & 2 != 0;
        (c, flags != 0)
    }
}

#[derive(Debug)]
pub struct Colorfade {
    pos: [i64; 3],
}

impl Effect for Colorfade {
    type Config = ColorfadeConfig;
    /// `ft[class][channel]`: the shift per class, channel bytes 0, 1, 2.
    type Frame = [[i32; 3]; 4];

    const INFO: EffectInfo = EffectInfo {
        key: "trans/colorfade",
        group: Group::Trans,
        name: "Colorfade",
        help: "Shifts colours depending on which channel dominates.",
        legacy: Some(LegacyId::Builtin(11)),
        reference: rvs_core::Reference::Original("r_colorfade.cpp"),
        can_have_children: false,
    };

    fn new(c: &ColorfadeConfig, _: &mut SetupCx<'_>) -> Self {
        Colorfade { pos: c.faders }
    }

    fn prepare(&mut self, c: &ColorfadeConfig, cx: &mut FrameCx<'_>) -> Prepared<Self::Frame> {
        if cx.preinit {
            return Prepared::Passthrough;
        }
        let (f, p) = (&c.faders, &mut self.pos);
        // Index 1 steps toward faders[2] and index 2 toward faders[1], as in
        // the original (only visible with "on beat").
        for (i, target) in [(0, f[0]), (1, f[2]), (2, f[1])] {
            if p[i] < target {
                p[i] += 1;
            }
        }
        for (i, target) in [(0, f[0]), (1, f[2]), (2, f[1])] {
            if p[i] > target {
                p[i] -= 1;
            }
        }
        if !c.on_beat {
            *p = *f;
        } else if cx.beat && c.on_beat_random {
            let mut rand = || i64::from(cx.rng.next_u15());
            p[0] = rand() % 32 - 6;
            p[1] = rand() % 64 - 32;
            if p[1] < 0 && p[1] > -16 {
                p[1] = -32;
            }
            if p[1] >= 0 && p[1] < 16 {
                p[1] = 32;
            }
            p[2] = rand() % 32 - 6;
        } else if cx.beat {
            *p = c.beat_faders;
        }
        let [fs1, fs2, fs3] = p.map(|v| i32::try_from(v).unwrap_or(0));
        Prepared::Render([
            [fs3, fs2, fs1],
            [fs2, fs1, fs3],
            [fs1, fs3, fs2],
            [fs3, fs3, fs3],
        ])
    }
}

/// `c_tab[g−b+255][b−r+255]` (r = byte 0, b = byte 2, as the original names them).
fn class(r: i32, g: i32, b: i32) -> usize {
    let (xp, yp) = (g - b, b - r);
    if xp > 0 && xp > -yp {
        0
    } else if yp < 0 && xp < -yp {
        1
    } else if xp < 0 && yp > 0 {
        2
    } else {
        3
    }
}

impl Pixels<Cpu> for Colorfade {
    type State = ();
    fn create_state(_: &ColorfadeConfig, _: &mut rvs_core::backend::CpuDevice) {}
    fn render((): &mut (), ft: &[[i32; 3]; 4], t: &mut CpuTarget<'_>) {
        for px in t.front_mut() {
            let ch = |s: u32| ((px.0 >> s) & 0xff).cast_signed();
            let (r, g, b) = (ch(0), ch(8), ch(16));
            let f = &ft[class(r, g, b)];
            // `clip_ptr[v]`: 0..255; the original's table covers −40..295.
            let clip = |v: i32| v.clamp(0, 255).cast_unsigned();
            *px = Px((px.0 & 0xff00_0000)
                | clip(r + f[0])
                | clip(g + f[1]) << 8
                | clip(b + f[2]) << 16);
        }
    }
}
