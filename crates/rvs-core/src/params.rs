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

/// [`Params`] for flat configs through serde, until `#[derive(Params)]`
/// exists: every schema key is a top-level field that serializes as its
/// kind says (`Bool` → bool, `Int` → integer, `Float` → number, `Color` →
/// `"#rrggbb"`, `Text` → string, `Select` → the option name).
///
/// ```ignore
/// impl_params_via_serde!(MyConfig, MY_SCHEMA);
/// ```
#[macro_export]
macro_rules! impl_params_via_serde {
    ($ty:ty, $schema:expr) => {
        impl $crate::params::Params for $ty {
            fn schema() -> &'static [$crate::params::ParamSpec] {
                $schema
            }
            fn get(
                &self,
                path: &$crate::params::ParamPath,
            ) -> Result<$crate::params::ParamValue, $crate::params::ParamError> {
                $crate::params::serde_get(self, $schema, path)
            }
            fn set(
                &mut self,
                path: &$crate::params::ParamPath,
                value: $crate::params::ParamValue,
            ) -> Result<(), $crate::params::ParamError> {
                $crate::params::serde_set(self, $schema, path, value)
            }
            fn list_op(
                &mut self,
                path: &$crate::params::ParamPath,
                _op: $crate::params::ListOp,
            ) -> Result<(), $crate::params::ParamError> {
                Err($crate::params::ParamError::NoSuchPath(path.to_string()))
            }
        }
    };
}

fn flat_spec<'s>(schema: &'s [ParamSpec], path: &ParamPath) -> Result<&'s ParamSpec, ParamError> {
    let missing = || ParamError::NoSuchPath(path.to_string());
    let [PathSeg::Key(key)] = path.0.as_slice() else {
        return Err(missing());
    };
    schema.iter().find(|s| s.key == key).ok_or_else(missing)
}

/// See [`impl_params_via_serde`].
pub fn serde_get<T: Serialize>(
    config: &T,
    schema: &[ParamSpec],
    path: &ParamPath,
) -> Result<ParamValue, ParamError> {
    let spec = flat_spec(schema, path)?;
    let json = serde_json::to_value(config).unwrap_or_default();
    let field = json.get(spec.key).cloned().unwrap_or_default();
    let wrong = |expected| ParamError::WrongType {
        path: path.to_string(),
        expected,
    };
    Ok(match spec.kind {
        ParamKind::Bool => ParamValue::Bool(field.as_bool().ok_or_else(|| wrong("bool"))?),
        ParamKind::Int { .. } => ParamValue::Int(field.as_i64().ok_or_else(|| wrong("integer"))?),
        ParamKind::Float { .. } => {
            ParamValue::Float(field.as_f64().ok_or_else(|| wrong("number"))?)
        }
        ParamKind::Color => {
            let s = field.as_str().ok_or_else(|| wrong("colour"))?;
            ParamValue::Color(s.parse().map_err(|_| wrong("colour"))?)
        }
        ParamKind::Text { .. } | ParamKind::Select { .. } | ParamKind::Resource { .. } => {
            ParamValue::Text(field.as_str().ok_or_else(|| wrong("string"))?.to_owned())
        }
        ParamKind::List { .. } | ParamKind::Action => return Err(wrong("a flat value")),
    })
}

/// See [`impl_params_via_serde`]. Validates first; never partially applies.
pub fn serde_set<T: Serialize + serde::de::DeserializeOwned>(
    config: &mut T,
    schema: &[ParamSpec],
    path: &ParamPath,
    value: ParamValue,
) -> Result<(), ParamError> {
    let spec = flat_spec(schema, path)?;
    let p = path.to_string();
    let wrong = |expected| ParamError::WrongType {
        path: p.clone(),
        expected,
    };
    let range = |v: f64, min: f64, max: f64| {
        if (min..=max).contains(&v) {
            Ok(())
        } else {
            Err(ParamError::OutOfRange {
                path: p.clone(),
                value: v,
                min,
                max,
            })
        }
    };
    let json = match (spec.kind, value) {
        (ParamKind::Bool, ParamValue::Bool(b)) => serde_json::Value::from(b),
        (ParamKind::Int { min, max }, ParamValue::Int(v)) => {
            #[expect(clippy::cast_precision_loss, reason = "range check only")]
            range(v as f64, min as f64, max as f64)?;
            serde_json::Value::from(v)
        }
        (ParamKind::Float { min, max }, ParamValue::Float(v)) => {
            range(v, min, max)?;
            serde_json::Value::from(v)
        }
        (ParamKind::Float { min, max }, ParamValue::Int(v)) => {
            #[expect(clippy::cast_precision_loss, reason = "ints are accepted for floats")]
            let v = v as f64;
            range(v, min, max)?;
            serde_json::Value::from(v)
        }
        (ParamKind::Color, ParamValue::Color(c)) => serde_json::Value::from(c.to_string()),
        (ParamKind::Color, ParamValue::Text(s)) => {
            let c: Rgb = s.parse().map_err(|_| wrong("colour"))?;
            serde_json::Value::from(c.to_string())
        }
        (ParamKind::Text { .. } | ParamKind::Resource { .. }, ParamValue::Text(s)) => {
            serde_json::Value::from(s)
        }
        (ParamKind::Select { options }, ParamValue::Int(i)) => {
            let name = usize::try_from(i)
                .ok()
                .and_then(|i| options.get(i))
                .ok_or_else(|| wrong("an option index"))?;
            serde_json::Value::from(*name)
        }
        (ParamKind::Select { options }, ParamValue::Text(s)) => {
            if !options.contains(&s.as_str()) {
                return Err(wrong("one of the options"));
            }
            serde_json::Value::from(s)
        }
        (ParamKind::Bool, _) => return Err(wrong("bool")),
        (ParamKind::Int { .. }, _) => return Err(wrong("integer")),
        (ParamKind::Float { .. }, _) => return Err(wrong("number")),
        (ParamKind::Color, _) => return Err(wrong("colour")),
        (ParamKind::Text { .. } | ParamKind::Resource { .. }, _) => return Err(wrong("string")),
        (ParamKind::Select { .. }, _) => return Err(wrong("option name or index")),
        (ParamKind::List { .. } | ParamKind::Action, _) => return Err(wrong("a flat value")),
    };
    let mut obj = serde_json::to_value(&*config).unwrap_or_default();
    if let Some(map) = obj.as_object_mut() {
        map.insert(spec.key.to_owned(), json);
    }
    *config = serde_json::from_value(obj).map_err(|_| wrong("a value the config accepts"))?;
    Ok(())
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

    #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    struct Demo {
        on: bool,
        n: i64,
        mode: String,
    }
    const DEMO: &[ParamSpec] = &[
        ParamSpec {
            key: "on",
            label: "On",
            help: None,
            kind: ParamKind::Bool,
            group: None,
        },
        ParamSpec {
            key: "n",
            label: "N",
            help: None,
            kind: ParamKind::Int { min: 0, max: 9 },
            group: None,
        },
        ParamSpec {
            key: "mode",
            label: "Mode",
            help: None,
            kind: ParamKind::Select {
                options: &["a", "b"],
            },
            group: None,
        },
    ];
    crate::impl_params_via_serde!(Demo, DEMO);

    #[test]
    fn params_via_serde() {
        let mut d = Demo::default();
        d.set(&ParamPath::key("n"), ParamValue::Int(4)).unwrap();
        d.set(&ParamPath::key("mode"), ParamValue::Int(1)).unwrap();
        assert_eq!(
            d.get(&ParamPath::key("mode")).unwrap(),
            ParamValue::Text("b".into())
        );
        assert!(matches!(
            d.set(&ParamPath::key("n"), ParamValue::Int(10)),
            Err(ParamError::OutOfRange { .. })
        ));
        assert!(matches!(
            d.set(&ParamPath::key("on"), ParamValue::Int(1)),
            Err(ParamError::WrongType { .. })
        ));
        assert_eq!(
            d,
            Demo {
                on: false,
                n: 4,
                mode: "b".into()
            },
            "failed sets change nothing"
        );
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
