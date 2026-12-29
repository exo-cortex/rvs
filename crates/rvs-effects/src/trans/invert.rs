//! Invert (original `r_invert.cpp`): `pixel ^ 0xffffff`.

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::{Cpu, CpuTarget, Effect, EffectInfo, Group, LegacyId, Pixels, Prepared, Px};
use serde::{Deserialize, Serialize};

/// Invert has no settings besides the node's enabled flag.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct InvertConfig {}
rvs_core::impl_params_via_serde!(InvertConfig, &[]);

impl InvertConfig {
    /// The payload is just the enabled flag.
    pub fn from_legacy(data: &[u8]) -> (Self, bool) {
        (
            InvertConfig {},
            crate::codec::Payload::new(data)
                .i32()
                .is_none_or(|v| v != 0),
        )
    }
}

#[derive(Debug)]
pub struct Invert;

impl Effect for Invert {
    type Config = InvertConfig;
    type Frame = ();

    const INFO: EffectInfo = EffectInfo {
        key: "trans/invert",
        group: Group::Trans,
        name: "Invert",
        help: "Inverts the colours.",
        legacy: Some(LegacyId::Builtin(37)),
        reference: rvs_core::Reference::Original("r_invert.cpp"),
        can_have_children: false,
    };

    fn new(_: &InvertConfig, _: &mut SetupCx<'_>) -> Self {
        Invert
    }

    fn prepare(&mut self, _: &InvertConfig, cx: &mut FrameCx<'_>) -> Prepared<()> {
        if cx.preinit {
            Prepared::Passthrough
        } else {
            Prepared::Render(())
        }
    }
}

impl Pixels<Cpu> for Invert {
    type State = ();
    fn create_state(_: &InvertConfig, _: &mut rvs_core::backend::CpuDevice) {}
    fn render((): &mut (), (): &(), t: &mut CpuTarget<'_>) {
        for p in t.front_mut() {
            *p = Px(p.0 ^ 0x00ff_ffff);
        }
    }
}
