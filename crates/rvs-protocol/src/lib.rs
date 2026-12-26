//! # rvs-protocol
//!
//! Every change to a running rvs goes through one of these enums — from the
//! editor, a MIDI bridge, a script, a remote laptop, or an agent via MCP.
//!
//! ```text
//!   client ── Envelope<Command> ──►  Engine::apply  ──► Reply (revision, result)
//!   client ── Envelope<Query>   ──►  Engine::query  ──► Reply (data)
//!   client ◄─ Event ─────────────── broadcast to all subscribers
//! ```
//!
//! In-process callers use the same types without serialisation
//! (`engine.apply(Command::SetParam { … })`); over a socket they travel as
//! JSON lines. JSON shape: `{"cmd":"set_param","node":3,"path":"zoom","value":5}`.
//!
//! All enums are `#[non_exhaustive]` so the protocol can grow without
//! breaking clients; see `PROTOCOL_VERSION`.

use rvs_core::params::ListOp;
use rvs_core::types::ScreenCoordinate;
use rvs_core::{EffectKey, NodeId, ParamPath, ParamValue};
use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: u32 = 0;

/// Monotonic version of the preset document; bumped by every applied command.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Revision(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ClientId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RequestId(pub u64);

/// Where to put a node in the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Position {
    Before(NodeId),
    After(NodeId),
    FirstChildOf(NodeId),
    LastChildOf(NodeId),
    /// End of the top level.
    End,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Command {
    // ── preset ────────────────────────────────────────────────
    NewPreset,
    LoadPreset {
        path: String,
    },
    /// Inline document (JSON preset), e.g. written by an agent.
    LoadPresetDoc {
        doc: serde_json::Value,
    },
    SavePreset {
        path: String,
    },

    // ── tree ──────────────────────────────────────────────────
    AddEffect {
        effect: EffectKey,
        at: Position,
        /// Optional initial config; missing fields take defaults.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        config: Option<serde_json::Value>,
    },
    RemoveNode {
        node: NodeId,
    },
    MoveNode {
        node: NodeId,
        to: Position,
    },
    DuplicateNode {
        node: NodeId,
    },
    SetEnabled {
        node: NodeId,
        enabled: bool,
    },
    SetComment {
        node: NodeId,
        comment: String,
    },

    // ── parameters ────────────────────────────────────────────
    SetParam {
        node: NodeId,
        path: ParamPath,
        value: ParamValue,
    },
    EditList {
        node: NodeId,
        path: ParamPath,
        op: ListOp,
    },
    RunAction {
        node: NodeId,
        path: ParamPath,
    },

    // ── history ───────────────────────────────────────────────
    Undo,
    Redo,
    /// Applied atomically and undone as one step.
    Batch {
        commands: Vec<Command>,
    },

    // ── runtime (not part of the document, not undoable) ──────
    SetBackend {
        backend: BackendChoice,
    },
    Resize {
        w: ScreenCoordinate,
        h: ScreenCoordinate,
    },
    TriggerBeat,
    SetFpsLimit {
        fps: Option<u32>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackendChoice {
    /// GPU if every effect in the preset has a GPU implementation, else CPU.
    #[default]
    Auto,
    Cpu,
    GpuExact,
    GpuFast,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "query", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Query {
    /// Full preset document + node ids + revision.
    Snapshot,
    Node {
        node: NodeId,
    },
    /// All effect types with their parameter schemas.
    ListEffects,
    Schema {
        effect: EffectKey,
    },
    /// Per-node timings, active backend, fusion groups.
    Stats,
    /// Render `frames` frames with scripted input; returns the last as PNG.
    RenderStill {
        w: ScreenCoordinate,
        h: ScreenCoordinate,
        frames: u32,
    },
}

/// The envelope adds request id and optimistic concurrency.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Envelope<T> {
    pub id: RequestId,
    pub client: ClientId,
    /// If set, the command is rejected unless the document is still at this
    /// revision — lets two editors (or a human and an agent) edit safely.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect: Option<Revision>,
    #[serde(flatten)]
    pub body: T,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Reply {
    Ok {
        id: RequestId,
        revision: Revision,
        #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
        data: serde_json::Value,
    },
    Err {
        id: RequestId,
        error: ProtocolError,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, thiserror::Error)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[non_exhaustive]
pub enum ProtocolError {
    #[error("no node {node:?}")]
    NoSuchNode { node: NodeId },
    #[error("unknown effect `{effect:?}`")]
    UnknownEffect { effect: EffectKey },
    #[error("parameter error: {message}")]
    Param { message: String },
    #[error("document is at {actual:?}, command expected {expected:?}")]
    Conflict {
        expected: Revision,
        actual: Revision,
    },
    #[error("{message}")]
    Other { message: String },
}

/// Broadcast after state changes. Clients mirror the document from these.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Event {
    PresetLoaded {
        revision: Revision,
    },
    NodeAdded {
        revision: Revision,
        node: NodeId,
        effect: EffectKey,
        at: Position,
    },
    NodeRemoved {
        revision: Revision,
        node: NodeId,
    },
    NodeMoved {
        revision: Revision,
        node: NodeId,
        to: Position,
    },
    ParamChanged {
        revision: Revision,
        node: NodeId,
        path: ParamPath,
        value: ParamValue,
        by: ClientId,
    },
    /// EEL compile result for one code field (also sent on success to clear).
    CodeDiagnostics {
        node: NodeId,
        path: ParamPath,
        errors: Vec<Diagnostic>,
    },
    BackendChanged {
        active: BackendChoice,
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub line: u32,
    pub column: u32,
    pub message: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_param_json_shape() {
        let env = Envelope {
            id: RequestId(1),
            client: ClientId(7),
            expect: None,
            body: Command::SetParam {
                node: NodeId(3),
                path: "colors[0].color".parse().unwrap(),
                value: ParamValue::Int(5),
            },
        };
        let json = serde_json::to_string(&env).unwrap();
        assert_eq!(
            json,
            r#"{"id":1,"client":7,"cmd":"set_param","node":3,"path":"colors[0].color","value":5}"#
        );
        let back: Envelope<Command> = serde_json::from_str(&json).unwrap();
        assert_eq!(back, env);
    }
}
