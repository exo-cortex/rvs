//! # rvs-engine
//!
//! ```text
//!            commands (any thread)                 render thread
//!  Handle ──────────────────────────► queue ──► ┌───────────────────────┐
//!  Handle ──┘                                    │ Engine                │
//!                                                │  1. drain + apply cmds│──► Events
//!                                                │  2. prepare (CPU)     │
//!                                                │  3. plan  (FramePlan) │
//!                                                │  4. render (backend)  │──► frame
//!                                                └───────────────────────┘
//! ```
//!
//! Commands are applied *between* frames on the render thread, so effect
//! state needs no locks. `Engine::apply` is also the direct-call API for
//! in-process users (tests, the windowed app).

use rvs_core::frame::{FrameCx, SetupCx};
use rvs_core::{
    Backend, Effect, EffectInfo, ParamError, ParamPath, ParamValue, Params, Pixels, Prepared,
};
use rvs_preset::{NodeDoc, PresetDoc};
use rvs_protocol::{Command, Envelope, Event, ProtocolError, Query, Reply, Revision};
use std::collections::HashMap;
use std::marker::PhantomData;
use std::sync::mpsc;

pub mod assets;
pub mod cpu;

/// A type-erased effect instance (config + control state + pixel state) on backend `B`.
pub trait Node<B: Backend>: Send {
    fn key(&self) -> &'static str;
    fn get_param(&self, path: &ParamPath) -> Result<ParamValue, ParamError>;
    fn set_param(
        &mut self,
        path: &ParamPath,
        value: ParamValue,
        cx: &mut SetupCx<'_>,
        dev: &mut B::Device,
    ) -> Result<(), ParamError>;
    fn config_json(&self) -> serde_json::Value;
    /// Control step; returns whether the pixel stage has work this frame.
    fn prepare(&mut self, cx: &mut FrameCx<'_>) -> bool;
    fn render(&mut self, target: &mut B::Target<'_>);
}

/// The one generic impl of [`Node`]: glues an `Effect` to its `Pixels<B>`.
struct Slot<E: Pixels<B>, B: Backend> {
    config: E::Config,
    effect: E,
    state: E::State,
    frame: Option<E::Frame>,
    _backend: PhantomData<fn() -> B>,
}

impl<E: Pixels<B>, B: Backend> Node<B> for Slot<E, B> {
    fn key(&self) -> &'static str {
        E::INFO.key
    }

    fn get_param(&self, path: &ParamPath) -> Result<ParamValue, ParamError> {
        self.config.get(path)
    }

    fn set_param(
        &mut self,
        path: &ParamPath,
        value: ParamValue,
        cx: &mut SetupCx<'_>,
        dev: &mut B::Device,
    ) -> Result<(), ParamError> {
        self.config.set(path, value)?;
        self.effect.reconfigure(&self.config, path, cx);
        E::reconfigure_state(&mut self.state, &self.config, dev);
        Ok(())
    }

    fn config_json(&self) -> serde_json::Value {
        serde_json::to_value(&self.config).unwrap_or_default()
    }

    fn prepare(&mut self, cx: &mut FrameCx<'_>) -> bool {
        self.frame = match self.effect.prepare(&self.config, cx) {
            Prepared::Render(f) => Some(f),
            Prepared::Passthrough => None,
        };
        self.frame.is_some()
    }

    fn render(&mut self, target: &mut B::Target<'_>) {
        if let Some(frame) = &self.frame {
            E::render(&mut self.state, frame, target);
        }
    }
}

type Factory<B> = fn(
    &serde_json::Value,
    &mut SetupCx<'_>,
    &mut <B as Backend>::Device,
) -> Result<Box<dyn Node<B>>, serde_json::Error>;

/// All effect types available on backend `B`.
///
/// The GPU registry simply lacks entries for effects without a GPU impl.
/// [`Registry::supports`] therefore answers "can this whole preset run on
/// `B`?" at load time — the all-or-nothing rule, enforced structurally.
pub struct Registry<B: Backend> {
    factories: HashMap<&'static str, Factory<B>>,
    infos: HashMap<&'static str, EffectInfo>,
    schemas: HashMap<&'static str, &'static [rvs_core::ParamSpec]>,
    code_keys: HashMap<&'static str, Vec<&'static str>>,
}

impl<B: Backend> std::fmt::Debug for Registry<B> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Registry")
            .field("backend", &B::NAME)
            .field("effects", &self.factories.len())
            .finish_non_exhaustive()
    }
}

impl<B: Backend> Default for Registry<B> {
    fn default() -> Self {
        Registry {
            factories: HashMap::new(),
            infos: HashMap::new(),
            schemas: HashMap::new(),
            code_keys: HashMap::new(),
        }
    }
}

/// The keys of `Text { code: Some(_) }` parameters in a schema.
pub fn code_keys(schema: &[rvs_core::ParamSpec]) -> Vec<&'static str> {
    schema
        .iter()
        .filter(|p| matches!(p.kind, rvs_core::ParamKind::Text { code: Some(_) }))
        .map(|p| p.key)
        .collect()
}

impl<B: Backend> Registry<B> {
    pub fn register<E>(&mut self)
    where
        E: Pixels<B>,
    {
        fn make<E: Pixels<B>, B: Backend>(
            json: &serde_json::Value,
            cx: &mut SetupCx<'_>,
            dev: &mut B::Device,
        ) -> Result<Box<dyn Node<B>>, serde_json::Error> {
            let config: E::Config = serde_json::from_value(json.clone())?;
            let effect = E::new(&config, cx);
            let state = E::create_state(&config, dev);
            Ok(Box::new(Slot::<E, B> {
                config,
                effect,
                state,
                frame: None,
                _backend: PhantomData,
            }))
        }
        self.factories.insert(E::INFO.key, make::<E, B>);
        self.describe(E::INFO, <E::Config as Params>::schema());
    }

    /// Info and schema without a factory, for effects the executor runs
    /// itself (Effect List), so editors can still show their params.
    pub fn describe(&mut self, info: EffectInfo, schema: &'static [rvs_core::ParamSpec]) {
        self.infos.insert(info.key, info);
        self.schemas.insert(info.key, schema);
        self.code_keys.insert(info.key, code_keys(schema));
    }

    /// Parameter schema of a registered or described effect.
    pub fn schema(&self, key: &str) -> Option<&'static [rvs_core::ParamSpec]> {
        self.schemas.get(key).copied()
    }

    /// Keys of the EEL code parameters of a registered effect.
    pub fn code_keys(&self, key: &str) -> &[&'static str] {
        self.code_keys.get(key).map_or(&[], Vec::as_slice)
    }

    /// Name, group, reference etc. of a registered effect.
    pub fn info(&self, key: &str) -> Option<&EffectInfo> {
        self.infos.get(key)
    }

    /// Effect keys in `doc` that this backend cannot run. Empty = supported.
    pub fn missing<'d>(&self, doc: &'d PresetDoc) -> Vec<&'d str> {
        fn walk<'d, B: Backend>(r: &Registry<B>, nodes: &'d [NodeDoc], out: &mut Vec<&'d str>) {
            for n in nodes {
                if !r.factories.contains_key(n.effect.0.as_str()) {
                    out.push(&n.effect.0);
                }
                walk(r, &n.children, out);
            }
        }
        let mut out = Vec::new();
        walk(self, &doc.nodes, &mut out);
        out
    }

    /// Instantiate effect `key` from its JSON config; `None` if this
    /// backend has no such effect.
    pub fn create(
        &self,
        key: &str,
        config: &serde_json::Value,
        cx: &mut SetupCx<'_>,
        dev: &mut B::Device,
    ) -> Option<Result<Box<dyn Node<B>>, serde_json::Error>> {
        self.factories.get(key).map(|make| make(config, cx, dev))
    }

    pub fn supports(&self, doc: &PresetDoc) -> bool {
        self.missing(doc).is_empty()
    }
}

/// The running visualizer. Generic over nothing: it holds one active
/// backend behind `ActiveBackend` (CPU or GPU) chosen per preset.
#[derive(Debug, Default)]
pub struct Engine {
    revision: Revision,
    undo: Vec<Vec<Command>>,
    redo: Vec<Vec<Command>>,
    events: Vec<Event>,
}

impl Engine {
    /// Apply one command. On success returns the new revision; every
    /// document change also records its *inverse* for undo.
    #[allow(clippy::needless_pass_by_value)] // consumed once dispatch is implemented
    pub fn apply(&mut self, envelope: Envelope<Command>) -> Reply {
        if let Some(expected) = envelope.expect
            && expected != self.revision
        {
            return Reply::Err {
                id: envelope.id,
                error: ProtocolError::Conflict {
                    expected,
                    actual: self.revision,
                },
            };
        }
        todo!("dispatch {:?}", envelope.body)
    }

    pub fn query(&self, query: &Query) -> Reply {
        todo!("answer {query:?}")
    }

    pub fn revision(&self) -> Revision {
        self.revision
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Events produced since the last call (to be broadcast to subscribers).
    pub fn drain_events(&mut self) -> std::vec::Drain<'_, Event> {
        self.events.drain(..)
    }
}

/// Cloneable, `Send` handle for talking to an engine on another thread.
#[derive(Debug, Clone)]
pub struct Handle {
    tx: mpsc::Sender<(Envelope<Command>, mpsc::Sender<Reply>)>,
}

impl Handle {
    pub fn new(tx: mpsc::Sender<(Envelope<Command>, mpsc::Sender<Reply>)>) -> Handle {
        Handle { tx }
    }

    /// Send and wait for the reply (applied at the next frame boundary).
    pub fn call(&self, envelope: Envelope<Command>) -> Result<Reply, EngineGone> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx.send((envelope, reply_tx)).map_err(|_| EngineGone)?;
        reply_rx.recv().map_err(|_| EngineGone)
    }
}

#[derive(Debug, thiserror::Error)]
#[error("the engine has shut down")]
pub struct EngineGone;

/// Compile-time check that the erased slot type is usable for any effect.
#[allow(dead_code)]
fn _assert_object_safe<B: Backend>(_: &dyn Node<B>) {}

#[allow(dead_code)]
fn _effect_bound<E: Effect>() {}
