//! Parameters: the self-describing settings of an effect.
//!
//! One schema drives four things, so they can never drift apart:
//!
//! ```text
//!                   ┌──► editor UI       (widget per ParamKind)
//!   ParamSpec[] ────┼──► protocol        (SetParam validated against it)
//!   (static)        ├──► MCP tools       (JSON schema for agents)
//!                   └──► preset JSON     (field names = keys)
//! ```
//!
//! This is the Rust counterpart of vis_avs' `Parameter` / `Effect_Info`
//! tables, minus `offsetof`: a `#[derive(Params)]` macro (planned crate
//! `rvs-params-derive`) generates [`Params`] from a plain config struct.

use crate::pixel::Rgb;
use crate::types::{AvsFloat, AvsInt, ListIndex};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// Static description of one parameter.
#[derive(Debug, Clone, Copy)]
pub struct ParamSpec {
    /// Stable machine key, `snake_case`. Used in paths, protocol, JSON.
    pub key: &'static str,
    /// Human label, as the legacy dialog showed it.
    pub label: &'static str,
    pub help: Option<&'static str>,
    pub kind: ParamKind,
    /// Visual grouping in the editor ("On Beat", "Blending", …), mirroring
    /// the group boxes of the original Win32 dialogs.
    pub group: Option<&'static str>,
}

#[derive(Debug, Clone, Copy)]
pub enum ParamKind {
    Bool,
    Int {
        min: AvsInt,
        max: AvsInt,
    },
    Float {
        min: AvsFloat,
        max: AvsFloat,
    },
    Color,
    Text {
        code: Option<CodeLang>,
    },
    Select {
        options: &'static [&'static str],
    },
    List {
        item: &'static [ParamSpec],
        min_len: u32,
        max_len: u32,
    },
    /// A button. Has no value; triggered with `RunAction`.
    Action,
    Resource {
        kind: ResourceKind,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeLang {
    Eel2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResourceKind {
    Image,
    Video,
    Kernel,
    Other,
}

/// A parameter value on the wire.
///
/// Untagged on purpose: agents and humans write `"value": 3` or
/// `"value": "#ff0000"`, not `{"int": 3}`. The engine coerces against the
/// [`ParamSpec`] (e.g. a select accepts the option index *or* its name).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ParamValue {
    Bool(bool),
    Int(AvsInt),
    Float(AvsFloat),
    Color(Rgb),
    Text(String),
    List(Vec<ParamValue>),
}

/// Address of a (possibly nested) parameter: `zoom`, `colors[2].color`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct ParamPath(pub Vec<PathSeg>);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PathSeg {
    Key(String),
    Index(ListIndex),
}

impl ParamPath {
    pub fn key(key: &str) -> ParamPath {
        ParamPath(vec![PathSeg::Key(key.to_owned())])
    }
}

impl fmt::Display for ParamPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, seg) in self.0.iter().enumerate() {
            match seg {
                PathSeg::Key(k) if i == 0 => write!(f, "{k}")?,
                PathSeg::Key(k) => write!(f, ".{k}")?,
                PathSeg::Index(n) => write!(f, "[{n}]")?,
            }
        }
        Ok(())
    }
}

impl FromStr for ParamPath {
    type Err = ParamError;
    fn from_str(s: &str) -> Result<ParamPath, ParamError> {
        let bad = || ParamError::BadPath(s.to_owned());
        let mut segs = Vec::new();
        for part in s.split('.') {
            let (key, mut rest) = part.split_once('[').map_or((part, ""), |(k, r)| (k, r));
            if key.is_empty() {
                return Err(bad());
            }
            segs.push(PathSeg::Key(key.to_owned()));
            while !rest.is_empty() {
                let (num, tail) = rest.split_once(']').ok_or_else(bad)?;
                segs.push(PathSeg::Index(num.parse().map_err(|_| bad())?));
                rest = tail.strip_prefix('[').unwrap_or(tail);
            }
        }
        Ok(ParamPath(segs))
    }
}

impl Serialize for ParamPath {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for ParamPath {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<ParamPath, D::Error> {
        let s = <std::borrow::Cow<'de, str>>::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

/// Structural edits of list parameters (colour lists, colormap stops, …).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum ListOp {
    Insert {
        before: ListIndex,
        values: Vec<ParamValue>,
    },
    Remove {
        index: ListIndex,
    },
    Move {
        from: ListIndex,
        to: ListIndex,
    },
    Clear,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ParamError {
    #[error("no parameter at path `{0}`")]
    NoSuchPath(String),
    #[error("malformed parameter path `{0}`")]
    BadPath(String),
    #[error("`{path}` expects {expected}")]
    WrongType {
        path: String,
        expected: &'static str,
    },
    #[error("`{path}`: {value} is outside {min}..={max}")]
    OutOfRange {
        path: String,
        value: f64,
        min: f64,
        max: f64,
    },
    #[error("`{path}`: list length must stay within {min}..={max}")]
    ListBounds { path: String, min: u32, max: u32 },
}

/// Introspective access to a config struct. Implemented by
/// `#[derive(Params)]`; hand-written only in tests.
pub trait Params {
    fn schema() -> &'static [ParamSpec];
    fn get(&self, path: &ParamPath) -> Result<ParamValue, ParamError>;
    /// Validates against the schema, then writes. Never partially applies.
    fn set(&mut self, path: &ParamPath, value: ParamValue) -> Result<(), ParamError>;
    fn list_op(&mut self, path: &ParamPath, op: ListOp) -> Result<(), ParamError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_roundtrip() {
        for s in ["zoom", "colors[2].color", "maps[0].colors[-1].position"] {
            assert_eq!(s.parse::<ParamPath>().unwrap().to_string(), s);
        }
        assert!("colors[x]".parse::<ParamPath>().is_err());
        assert!(".a".parse::<ParamPath>().is_err());
    }

    #[test]
    fn values_are_untagged() {
        let v: Vec<ParamValue> =
            serde_json::from_str(r##"[true, 3, 0.5, "#ff0000", "x=1"]"##).unwrap();
        assert!(matches!(
            v[..],
            [
                ParamValue::Bool(true),
                ParamValue::Int(3),
                ParamValue::Float(_),
                ParamValue::Color(_),
                ParamValue::Text(_),
            ]
        ));
    }
}
