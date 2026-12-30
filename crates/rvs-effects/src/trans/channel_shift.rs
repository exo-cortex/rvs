//! Channel Shift (APE "Channel Shift", no 2.81 source): swaps the colour
//! channels, optionally to a random order on every beat.
//!
//! Reference: vis_avs `e_channelshift.cpp` (`dev`). It writes the random
//! order into its own setting; here it is runtime state (like Movement's
//! beat toggle, `wiki/legacy/deviations.md`).

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::params::{ParamKind, ParamPath, ParamSpec};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px};
use serde::{Deserialize, Serialize};

use crate::codec::Payload;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChannelOrder {
    #[serde(rename = "RGB")]
    Rgb,
    #[serde(rename = "GBR")]
    Gbr,
    #[serde(rename = "BRG")]
    Brg,
    #[default]
    #[serde(rename = "RBG")]
    Rbg,
    #[serde(rename = "BGR")]
    Bgr,
    #[serde(rename = "GRB")]
    Grb,
}

const ORDERS: [ChannelOrder; 6] = [
    ChannelOrder::Rgb,
    ChannelOrder::Gbr,
    ChannelOrder::Brg,
    ChannelOrder::Rbg,
    ChannelOrder::Bgr,
    ChannelOrder::Grb,
];

impl ChannelOrder {
    /// Source byte for output bytes 0, 1, 2 (blue, green, red).
    fn sources(self) -> [u32; 3] {
        match self {
            ChannelOrder::Rgb => [0, 1, 2],
            ChannelOrder::Gbr => [2, 0, 1],
            ChannelOrder::Brg => [1, 2, 0],
            ChannelOrder::Rbg => [1, 0, 2],
            ChannelOrder::Bgr => [2, 1, 0],
            ChannelOrder::Grb => [0, 2, 1],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChannelShiftConfig {
    pub order: ChannelOrder,
    pub on_beat_random: bool,
}

impl Default for ChannelShiftConfig {
    fn default() -> Self {
        ChannelShiftConfig {
            order: ChannelOrder::Rbg,
            on_beat_random: true,
        }
    }
}

const SCHEMA: &[ParamSpec] = &[
    ParamSpec {
        key: "order",
        label: "Mode",
        help: None,
        kind: ParamKind::Select {
            options: &["RGB", "GBR", "BRG", "RBG", "BGR", "GRB"],
        },
        group: None,
    },
    ParamSpec {
        key: "on_beat_random",
        label: "On-Beat Random",
        help: None,
        kind: ParamKind::Bool,
        group: None,
    },
];
rvs_core::impl_params_via_serde!(ChannelShiftConfig, SCHEMA);

impl ChannelShiftConfig {
    /// `load_legacy`: the mode as the APE's dialog control id (1018 GBR,
    /// 1019 BRG, 1020 RBG, 1021 BGR, 1022 GRB, else RGB), on-beat random.
    pub fn from_legacy(data: &[u8]) -> Self {
        let mut p = Payload::new(data);
        let mut c = Self::default();
        if let Some(v) = p.i32() {
            c.order = match v {
                1018 => ChannelOrder::Gbr,
                1019 => ChannelOrder::Brg,
                1020 => ChannelOrder::Rbg,
                1021 => ChannelOrder::Bgr,
                1022 => ChannelOrder::Grb,
                _ => ChannelOrder::Rgb,
            };
        }
        if let Some(v) = p.i32() {
            c.on_beat_random = v != 0;
        }
        c
    }
}

#[derive(Debug)]
pub struct ChannelShift {
    order: ChannelOrder,
}

impl Effect for ChannelShift {
    type Config = ChannelShiftConfig;
    type Frame = ChannelOrder;

    const INFO: EffectInfo = EffectInfo {
        key: "trans/channel-shift",
        group: Group::Trans,
        name: "Channel Shift",
        help: "Swaps the colour channels.",
        legacy: Some(LegacyId::Ape("Channel Shift")),
        reference: rvs_core::Reference::VisAvs("e_channelshift.cpp"),
        can_have_children: false,
    };

    fn new(c: &ChannelShiftConfig, _: &mut SetupCx<'_>) -> Self {
        ChannelShift { order: c.order }
    }

    fn reconfigure(&mut self, c: &ChannelShiftConfig, _: &ParamPath, _: &mut SetupCx<'_>) {
        self.order = c.order;
    }

    fn prepare(&mut self, c: &ChannelShiftConfig, cx: &mut FrameCx<'_>) -> Prepared<ChannelOrder> {
        if cx.preinit {
            return Prepared::Passthrough;
        }
        if cx.beat && c.on_beat_random {
            self.order = ORDERS[cx.rng.next_u15() as usize % 6];
        }
        if self.order == ChannelOrder::Rgb {
            Prepared::Passthrough
        } else {
            Prepared::Render(self.order)
        }
    }
}

impl Pixels<Cpu> for ChannelShift {
    type State = ();
    fn create_state(_: &ChannelShiftConfig, _: &mut rvs_core::backend::CpuDevice) {}
    fn render((): &mut (), order: &ChannelOrder, t: &mut CpuTarget<'_>) {
        let src = order.sources();
        for p in t.front_mut() {
            let byte = |i: u32| (p.0 >> (8 * i)) & 0xff;
            *p = Px((p.0 & 0xff00_0000) | byte(src[0]) | byte(src[1]) << 8 | byte(src[2]) << 16);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orders_match_the_reference_bytes() {
        // Pixel bytes 0x44_33_22_11 (top, red, green, blue).
        let shift = |o: ChannelOrder| {
            let s = o.sources();
            let b = |i: u32| (0x4433_2211u32 >> (8 * i)) & 0xff;
            0x4400_0000 | b(s[0]) | b(s[1]) << 8 | b(s[2]) << 16
        };
        // GBR: pxl[2] = src[1], pxl[1] = src[0], pxl[0] = src[2].
        assert_eq!(shift(ChannelOrder::Gbr), 0x4422_1133);
        assert_eq!(shift(ChannelOrder::Bgr), 0x4411_2233);
    }
}
