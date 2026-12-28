//! # rvs-preset
//!
//! ```text
//!   .avs (legacy binary) ──┐                      ┌──► .json (vis_avs-compatible)
//!                          ├──► PresetDoc (tree) ─┤
//!   .json ─────────────────┘                      └──► .avs (round-trip, lossless)
//! ```
//!
//! * The **document model** is backend- and effect-agnostic: each node holds
//!   its effect key and its config as JSON. Effects deserialize their typed
//!   config from it (`rvs-effects`).
//! * The **legacy container** (header, effect ids, nested effect lists, APE id
//!   strings) is parsed here. Per-effect binary payloads are decoded by a
//!   `LegacyCodec` registered by `rvs-effects`, since only the effect knows
//!   its layout.
//! * Unknown effects survive load→save byte-for-byte (`Unknown` node).
//!
//! JSON format: reuse vis_avs' schema (`preset_json_schema.cpp`) so both
//! projects read each other's files. Colours `"#rrggbb"`, selects by option
//! name, code as string or list of lines.

pub mod legacy;
pub mod legacy_ids;
pub mod text;

use rvs_core::{EffectKey, NodeId};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PresetDoc {
    #[serde(default)]
    pub meta: serde_json::Value,
    pub clear_every_frame: bool,
    pub nodes: Vec<NodeDoc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeDoc {
    /// Assigned at load time; not persisted.
    #[serde(skip)]
    pub id: Option<NodeId>,
    pub effect: EffectKey,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub comment: String,
    #[serde(default)]
    pub config: serde_json::Value,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<NodeDoc>,
}

fn yes() -> bool {
    true
}
