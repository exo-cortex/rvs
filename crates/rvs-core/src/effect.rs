//! The `Effect` trait: identity, configuration and the CPU control step.

use crate::frame::{FrameCx, SetupCx};
use crate::params::{ParamError, ParamPath, Params};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Group {
    Render,
    Trans,
    Misc,
    /// Containers and preset-level nodes (Effect List, Root).
    Meta,
}

/// How a legacy `.avs` file identifies the effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LegacyId {
    /// Numeric id of a built-in effect (0..=45).
    Builtin(i32),
    /// The 32-byte id string of an APE plugin, e.g. `"Holden04: Video Delay"`.
    Ape(&'static str),
}

/// Static metadata, one per effect type.
/// What an effect's behaviour is ported from (`wiki/effects/provenance.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reference {
    /// Original AVS 2.81 source (vis_avs' first commit, `avs/vis_avs/<file>`):
    /// the pixel reference.
    Original(&'static str),
    /// A plug-in (APE) without 2.81 source: vis_avs' reimplementation
    /// (`avs/vis_avs/<file>` on vis_avs `main`).
    VisAvs(&'static str),
    /// rvs' own effect (no legacy counterpart).
    Rvs,
}

#[derive(Debug, Clone, Copy)]
pub struct EffectInfo {
    /// Stable key, `group/name` in kebab case: `"trans/dynamic-movement"`.
    pub key: &'static str,
    pub group: Group,
    pub name: &'static str,
    pub help: &'static str,
    pub legacy: Option<LegacyId>,
    pub reference: Reference,
    pub can_have_children: bool,
}

/// Owned form of [`EffectInfo::key`], used on the wire and in presets.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EffectKey(pub String);

/// What every effect configuration must be: plain, cloneable, serialisable,
/// introspectable data. Blanket-implemented — never implement by hand.
pub trait Config:
    Params + Clone + Default + Serialize + DeserializeOwned + Send + Sync + 'static
{
}
impl<T> Config for T where
    T: Params + Clone + Default + Serialize + DeserializeOwned + Send + Sync + 'static
{
}

/// Result of the control step for one frame.
#[derive(Debug, Clone, PartialEq)]
pub enum Prepared<F> {
    /// Run the pixel stage with this data.
    Render(F),
    /// Leave the framebuffer untouched this frame (e.g. On Beat Clear
    /// without a beat). Lets the planner drop the node from the frame plan.
    Passthrough,
}

/// One effect type.
///
/// An effect is split in two halves:
///
/// * **control** (this trait): runs on the CPU, owns EEL programs, beat
///   counters, random state, geometry. It *never* sees framebuffer pixels —
///   [`FrameCx`] simply has no access to them. Its output is the small,
///   backend-neutral [`Effect::Frame`].
/// * **pixels** ([`Pixels<B>`](crate::Pixels)): one impl per backend that
///   turns `Frame` into framebuffer writes.
///
/// Because control can't read pixels, no effect can force a GPU→CPU
/// readback. That is what makes "the whole preset runs on the GPU" a
/// property we can check per effect type instead of per preset.
///
/// Containers (Effect List) implement `Effect` for their own settings
/// (blend in/out, clear, eval override); the engine recurses into children.
pub trait Effect: Sized + Send + 'static {
    type Config: Config;
    /// CPU→pixel-stage handoff: uniforms, vertex lists, lookup tables.
    /// Must stay small (it is uploaded every frame on the GPU backend).
    type Frame: Send + 'static;

    const INFO: EffectInfo;

    fn new(config: &Self::Config, cx: &mut SetupCx<'_>) -> Self;

    /// Called after a parameter changed (recompile EEL, rebuild tables, …).
    fn reconfigure(&mut self, config: &Self::Config, changed: &ParamPath, cx: &mut SetupCx<'_>) {
        let _ = (config, changed, cx);
    }

    /// Run a [`ParamKind::Action`](crate::ParamKind::Action) ("Load Example",
    /// "Clear Buffer", …). May edit the config.
    fn run_action(
        &mut self,
        config: &mut Self::Config,
        action: &ParamPath,
        cx: &mut SetupCx<'_>,
    ) -> Result<(), ParamError> {
        let _ = (config, cx);
        Err(ParamError::NoSuchPath(action.to_string()))
    }

    /// The per-frame control step.
    fn prepare(&mut self, config: &Self::Config, cx: &mut FrameCx<'_>) -> Prepared<Self::Frame>;
}
