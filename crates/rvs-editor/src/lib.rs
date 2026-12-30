//! rvs-editor — a preset as a navigable tree, plus edit operations.
//!
//! ```text
//! PresetDoc ──tree()──► Tree<Key, Item>      (rvs-tree-nav; front ends lay it out)
//!     ▲
//!     └── toggle / cycle / step / set_text / step_cell (by Key)
//! ```
//!
//! ```text
//! (root, not drawn)
//! ├── preset settings ── clear every frame
//! ├── Effect List ────── list settings ── input/output blend, …, init, frame
//! │                      ├── SuperScope ── params (schema order), code as tall items
//! │                      └── Blur
//! └── Convolution ────── wrap, …, kernel (7x7 grid, enterable)
//! ```
//!
//! No UI framework: sizes are in character cells, values are described by
//! [`ParamView`], styling is the front end's business. Plan:
//! `wiki/modern/tui-editor.md`.

mod build;

use std::path::{Path, PathBuf};

use rvs_core::params::{ParamKind, ParamSpec};
use rvs_core::{Cpu, Rgb};
use rvs_engine::Registry;
use rvs_preset::{NodeDoc, PresetDoc};
use serde_json::Value;

pub use build::{CODE_LINES, GRID_CELL};

/// Stable address of a tree item. Index paths into `PresetDoc::nodes`
/// (stable while effects aren't added or removed — alpha).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Key {
    Root,
    /// Effect node at this index path.
    Effect(Vec<usize>),
    /// Settings branch: of the preset (empty path) or of an Effect List.
    Settings(Vec<usize>),
    /// Parameter `key` of the effect at the path (empty path: the preset).
    Param(Vec<usize>, &'static str),
}

#[derive(Debug, Clone)]
pub enum Item {
    Root,
    Effect(EffectItem),
    Settings { preset: bool },
    Param(ParamItem),
}

#[derive(Debug, Clone)]
pub struct EffectItem {
    pub key: String,
    pub name: String,
    pub enabled: bool,
    /// Not ported: the renderer runs it as a no-op.
    pub missing: bool,
    pub comment: String,
}

#[derive(Debug, Clone)]
pub struct ParamItem {
    pub spec: ParamSpec,
    pub view: ParamView,
}

/// A parameter value, decoded for display.
#[derive(Debug, Clone, PartialEq)]
pub enum ParamView {
    Toggle(bool),
    Int(i64),
    Float(f64),
    Choice {
        options: &'static [&'static str],
        index: Option<usize>,
        raw: String,
    },
    Color(Option<Rgb>, String),
    Code(Vec<String>),
    Text(String),
    /// A fixed square of integers (the convolution kernel), row by row.
    Grid {
        cols: usize,
        values: Vec<i64>,
    },
    List(usize),
    Resource(String),
    /// Key missing from the config (the effect uses its default).
    Unset,
}

#[derive(Debug, thiserror::Error)]
pub enum EditorError {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Json(#[from] serde_json::Error),
    #[error("legacy preset: {0}")]
    Legacy(String),
    #[error("not editable here")]
    NotEditable,
}

/// Preset-level parameters (not part of any effect schema).
static PRESET_SCHEMA: &[ParamSpec] = &[ParamSpec {
    key: "clear_every_frame",
    label: "Clear every frame",
    help: None,
    kind: ParamKind::Bool,
    group: None,
}];

pub struct Editor {
    pub doc: PresetDoc,
    /// Where the preset came from (assets are looked up next to it).
    pub path: Option<PathBuf>,
    /// Changed since loading or saving.
    pub dirty: bool,
    registry: Registry<Cpu>,
}

impl std::fmt::Debug for Editor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Editor")
            .field("path", &self.path)
            .field("dirty", &self.dirty)
            .finish_non_exhaustive()
    }
}

impl Editor {
    /// `.json` (a `PresetDoc`) or a legacy `.avs`.
    pub fn open(path: &Path) -> Result<Editor, EditorError> {
        let bytes = std::fs::read(path)?;
        let doc = if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        {
            serde_json::from_slice(&bytes)?
        } else {
            let preset = rvs_preset::legacy::parse(&bytes)
                .map_err(|e| EditorError::Legacy(e.to_string()))?;
            rvs_effects::legacy::preset_doc(&preset)
        };
        Ok(Editor::from_doc(doc, Some(path.to_path_buf())))
    }

    pub fn from_doc(doc: PresetDoc, path: Option<PathBuf>) -> Editor {
        Editor {
            doc,
            path,
            dirty: false,
            registry: rvs_engine::cpu::registry(),
        }
    }

    pub fn node(&self, path: &[usize]) -> Option<&NodeDoc> {
        let (&first, rest) = path.split_first()?;
        let mut n = self.doc.nodes.get(first)?;
        for &i in rest {
            n = n.children.get(i)?;
        }
        Some(n)
    }

    fn node_mut(&mut self, path: &[usize]) -> Option<&mut NodeDoc> {
        let (&first, rest) = path.split_first()?;
        let mut n = self.doc.nodes.get_mut(first)?;
        for &i in rest {
            n = n.children.get_mut(i)?;
        }
        Some(n)
    }

    /// Schema of the effect at `path` (empty path: preset settings).
    pub fn schema(&self, path: &[usize]) -> &'static [ParamSpec] {
        if path.is_empty() {
            return PRESET_SCHEMA;
        }
        self.node(path)
            .and_then(|n| self.registry.schema(&n.effect.0))
            .unwrap_or(&[])
    }

    fn spec(&self, path: &[usize], key: &str) -> Option<ParamSpec> {
        self.schema(path).iter().find(|s| s.key == key).copied()
    }

    /// Current JSON value of a parameter (`None` when unset).
    pub fn value(&self, path: &[usize], key: &str) -> Option<Value> {
        if path.is_empty() {
            return (key == "clear_every_frame").then_some(Value::Bool(self.doc.clear_every_frame));
        }
        self.node(path)?.config.get(key).cloned()
    }

    fn set_value(&mut self, path: &[usize], key: &str, v: Value) -> Result<(), EditorError> {
        if path.is_empty() {
            self.doc.clear_every_frame = v.as_bool().ok_or(EditorError::NotEditable)?;
        } else {
            let node = self.node_mut(path).ok_or(EditorError::NotEditable)?;
            if !node.config.is_object() {
                node.config = Value::Object(serde_json::Map::new());
            }
            node.config[key] = v;
        }
        self.dirty = true;
        Ok(())
    }

    /// Space: effect on/off, or a Bool parameter.
    pub fn toggle(&mut self, key: &Key) -> Result<(), EditorError> {
        match key {
            Key::Effect(path) => {
                let node = self.node_mut(path).ok_or(EditorError::NotEditable)?;
                node.enabled = !node.enabled;
                self.dirty = true;
                Ok(())
            }
            Key::Param(path, k) => match self.spec(path, k).map(|s| s.kind) {
                Some(ParamKind::Bool) => {
                    let on = self
                        .value(path, k)
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    self.set_value(path, k, Value::Bool(!on))
                }
                Some(ParamKind::Select { .. }) => self.cycle(key, true),
                _ => Err(EditorError::NotEditable),
            },
            _ => Err(EditorError::NotEditable),
        }
    }

    /// Next / previous option of a Select.
    pub fn cycle(&mut self, key: &Key, forward: bool) -> Result<(), EditorError> {
        let Key::Param(path, k) = key else {
            return Err(EditorError::NotEditable);
        };
        let Some(ParamKind::Select { options }) = self.spec(path, k).map(|s| s.kind) else {
            return Err(EditorError::NotEditable);
        };
        if options.is_empty() {
            return Err(EditorError::NotEditable);
        }
        let current = self.value(path, k);
        let index = current
            .as_ref()
            .and_then(Value::as_str)
            .and_then(|s| options.iter().position(|o| o == &s));
        let n = options.len();
        let next = match (index, forward) {
            (None, _) => 0,
            (Some(i), true) => (i + 1) % n,
            (Some(i), false) => (i + n - 1) % n,
        };
        self.set_value(path, k, Value::String(options[next].to_owned()))
    }

    /// `+`/`-`: change an Int or Float by `steps` (clamped to its range).
    pub fn step(&mut self, key: &Key, steps: i32) -> Result<(), EditorError> {
        let Key::Param(path, k) = key else {
            return Err(EditorError::NotEditable);
        };
        match self.spec(path, k).map(|s| s.kind) {
            Some(ParamKind::Int { min, max }) => {
                let v = self.value(path, k).and_then(|v| v.as_i64()).unwrap_or(0);
                let next = v.saturating_add(i64::from(steps)).clamp(min, max);
                self.set_value(path, k, Value::from(next))
            }
            Some(ParamKind::Float { min, max }) => {
                let v = self.value(path, k).and_then(|v| v.as_f64()).unwrap_or(0.0);
                let step = float_step(min, max);
                let next = (v + step * f64::from(steps)).clamp(min, max);
                self.set_value(path, k, Value::from(next))
            }
            _ => Err(EditorError::NotEditable),
        }
    }

    /// Change one cell of a grid (kernel) by `steps`.
    pub fn step_cell(&mut self, key: &Key, cell: usize, steps: i32) -> Result<(), EditorError> {
        let Key::Param(path, k) = key else {
            return Err(EditorError::NotEditable);
        };
        let Some(ParamKind::List { item, .. }) = self.spec(path, k).map(|s| s.kind) else {
            return Err(EditorError::NotEditable);
        };
        let Some(ParamKind::Int { min, max }) = item.first().map(|s| s.kind) else {
            return Err(EditorError::NotEditable);
        };
        let mut list = self
            .value(path, k)
            .and_then(|v| v.as_array().cloned())
            .ok_or(EditorError::NotEditable)?;
        let cur = list
            .get(cell)
            .and_then(Value::as_i64)
            .ok_or(EditorError::NotEditable)?;
        list[cell] = Value::from(cur.saturating_add(i64::from(steps)).clamp(min, max));
        self.set_value(path, k, Value::Array(list))
    }

    /// Text or code of a parameter, for editing.
    pub fn text(&self, key: &Key) -> Option<String> {
        let Key::Param(path, k) = key else {
            return None;
        };
        match self.spec(path, k)?.kind {
            ParamKind::Text { .. } | ParamKind::Resource { .. } => {
                Some(text_of(self.value(path, k).as_ref()))
            }
            _ => None,
        }
    }

    pub fn set_text(&mut self, key: &Key, text: String) -> Result<(), EditorError> {
        if self.text(key).is_none() {
            return Err(EditorError::NotEditable);
        }
        let Key::Param(path, k) = key else {
            return Err(EditorError::NotEditable);
        };
        self.set_value(path, k, Value::String(text))
    }

    /// The doc as JSON (what the viewer gets).
    pub fn doc_json(&self) -> Value {
        serde_json::to_value(&self.doc).unwrap_or(Value::Null)
    }

    /// Save as JSON: `<name>.json` next to the preset (or `preset.json`).
    pub fn save_json(&mut self) -> Result<PathBuf, EditorError> {
        let out = self.path.as_deref().map_or_else(
            || PathBuf::from("preset.json"),
            |p| p.with_extension("json"),
        );
        let json = serde_json::to_string_pretty(&self.doc)?;
        std::fs::write(&out, json + "\n")?;
        self.dirty = false;
        Ok(out)
    }

    /// The registry's name for an effect key, or a known legacy name.
    fn effect_name(&self, node: &NodeDoc) -> (String, bool) {
        let key = node.effect.0.as_str();
        // registered, or run by the executor itself (Effect List)
        if let Some(info) = self.registry.info(key) {
            return (info.name.to_owned(), false);
        }
        if key == rvs_effects::legacy::UNKNOWN {
            let id = node.config.get("legacy_id").map_or_else(String::new, |v| {
                v.as_str().map_or_else(|| v.to_string(), str::to_owned)
            });
            return (format!("? {}", id.trim_end_matches('\0').trim()), true);
        }
        let name = rvs_preset::legacy_ids::known()
            .find(|(_, k, _)| *k == key)
            .map_or_else(|| key.to_owned(), |(_, _, name)| name.to_owned());
        (name, true)
    }
}

fn float_step(min: f64, max: f64) -> f64 {
    let range = max - min;
    if range.is_finite() && range > 0.0 {
        (range / 100.0).min(1.0)
    } else {
        0.01
    }
}

/// Code fields are strings, or lists of lines in some JSON presets.
fn text_of(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(lines)) => lines
            .iter()
            .map(|l| l.as_str().unwrap_or_default())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests;
