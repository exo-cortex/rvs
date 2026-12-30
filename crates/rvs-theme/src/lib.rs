//! rvs-theme — what things *are* (roles) mapped onto colours (a palette).
//!
//! ```text
//! theme.json
//! ├── palette   "accent": "#e0a040", "panel": "#1e2129", …    named colours
//! └── roles     "cursor": { "fg": "bg", "bg": "accent", "bold": true }
//!                          ^ palette name or "#rrggbb"
//! ```
//!
//! Front ends compose: a *surface* role gives the block background
//! (`item`, `cursor`, `code`), a *value* role on top gives the text colour
//! (`number`, `value_on`) — [`Style::patch`] keeps the background when the
//! overlay has none. A role missing from a theme falls back along
//! [`Role::fallback`] down to `base`. Built in: `dusk` (dark), `paper` (light).

use std::collections::HashMap;
use std::fmt;
use std::str::FromStr;

use serde::Deserialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl FromStr for Rgb {
    type Err = ThemeError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let bad = || ThemeError::Colour(s.to_string());
        let hex = s.strip_prefix('#').ok_or_else(bad)?;
        if hex.len() != 6 || !hex.is_ascii() {
            return Err(bad());
        }
        let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).map_err(|_| bad());
        Ok(Rgb(byte(0)?, byte(2)?, byte(4)?))
    }
}

impl fmt::Display for Rgb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:02x}{:02x}{:02x}", self.0, self.1, self.2)
    }
}

/// What a piece of the screen is. Themes style roles, never widgets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    // surfaces (backgrounds)
    Base,
    Item,
    /// Active item of an ancestor column (on the cursor's path).
    ItemPath,
    /// Active item of a preview column (where Right lands).
    ItemPreview,
    Cursor,
    /// The cursor while inside a widget (grid, text field).
    CursorInside,
    Code,
    StatusBar,
    // structure
    Connector,
    ConnectorPath,
    // state hints
    Disabled,
    /// Not ported: runs as a no-op.
    Missing,
    Modified,
    Error,
    // values
    ValueOn,
    ValueOff,
    Number,
    Text,
    Choice,
    Label,
    Group,
    // help
    Hint,
    Key,
}

impl Role {
    pub const ALL: [Role; 23] = [
        Role::Base,
        Role::Item,
        Role::ItemPath,
        Role::ItemPreview,
        Role::Cursor,
        Role::CursorInside,
        Role::Code,
        Role::StatusBar,
        Role::Connector,
        Role::ConnectorPath,
        Role::Disabled,
        Role::Missing,
        Role::Modified,
        Role::Error,
        Role::ValueOn,
        Role::ValueOff,
        Role::Number,
        Role::Text,
        Role::Choice,
        Role::Label,
        Role::Group,
        Role::Hint,
        Role::Key,
    ];

    /// Where a role the theme doesn't define takes its style from.
    pub fn fallback(self) -> Option<Role> {
        use Role::{
            Base, Choice, Code, Connector, ConnectorPath, Cursor, CursorInside, Disabled, Error,
            Group, Hint, Item, ItemPath, ItemPreview, Key, Label, Missing, Modified, Number,
            StatusBar, Text, ValueOff, ValueOn,
        };
        Some(match self {
            Base => return None,
            ItemPath | ItemPreview | Cursor | Code | StatusBar => Item,
            CursorInside => Cursor,
            ConnectorPath => Connector,
            ValueOff | Group | Hint => Disabled,
            Number | Choice | ValueOn | Label | Modified | Missing | Key => Text,
            Item | Connector | Disabled | Error | Text => Base,
        })
    }
}

/// Colours and attributes. `None` colours are transparent: they keep what
/// is underneath.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "text attributes, as terminals have them"
)]
pub struct Style {
    pub fg: Option<Rgb>,
    pub bg: Option<Rgb>,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
}

impl Style {
    /// `over` on top of `self`: its colours where set, attributes combined.
    #[must_use]
    pub fn patch(self, over: Style) -> Style {
        Style {
            fg: over.fg.or(self.fg),
            bg: over.bg.or(self.bg),
            bold: self.bold || over.bold,
            dim: self.dim || over.dim,
            italic: self.italic || over.italic,
            underline: self.underline || over.underline,
        }
    }

    /// Only the text colour and attributes of `self` (for value overlays).
    #[must_use]
    pub fn fg_only(self) -> Style {
        Style { bg: None, ..self }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ThemeError {
    #[error("theme JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("bad colour {0:?} (want #rrggbb or a palette name)")]
    Colour(String),
    #[error("theme defines no `base` role")]
    NoBase,
}

#[derive(Debug, Clone)]
pub struct Theme {
    pub name: String,
    styles: HashMap<Role, Style>,
}

#[derive(Deserialize)]
struct RawTheme {
    name: String,
    #[serde(default)]
    palette: HashMap<String, String>,
    roles: HashMap<Role, RawStyle>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(clippy::struct_excessive_bools, reason = "mirrors Style")]
struct RawStyle {
    fg: Option<String>,
    bg: Option<String>,
    #[serde(default)]
    bold: bool,
    #[serde(default)]
    dim: bool,
    #[serde(default)]
    italic: bool,
    #[serde(default)]
    underline: bool,
}

const BUILTIN: [(&str, &str); 2] = [
    ("dusk", include_str!("../themes/dusk.json")),
    ("paper", include_str!("../themes/paper.json")),
];

impl Theme {
    pub fn from_json(json: &str) -> Result<Theme, ThemeError> {
        let raw: RawTheme = serde_json::from_str(json)?;
        let colour = |name: &Option<String>| -> Result<Option<Rgb>, ThemeError> {
            name.as_deref()
                .map(|n| {
                    let n = raw.palette.get(n).map_or(n, String::as_str);
                    n.parse()
                })
                .transpose()
        };
        let mut defined = HashMap::new();
        for (role, s) in &raw.roles {
            defined.insert(
                *role,
                Style {
                    fg: colour(&s.fg)?,
                    bg: colour(&s.bg)?,
                    bold: s.bold,
                    dim: s.dim,
                    italic: s.italic,
                    underline: s.underline,
                },
            );
        }
        if !defined.contains_key(&Role::Base) {
            return Err(ThemeError::NoBase);
        }
        let styles = Role::ALL
            .iter()
            .map(|&role| {
                let mut r = role;
                let style = loop {
                    if let Some(s) = defined.get(&r) {
                        break *s;
                    }
                    r = r.fallback().unwrap_or(Role::Base);
                };
                (role, style)
            })
            .collect();
        Ok(Theme {
            name: raw.name,
            styles,
        })
    }

    pub fn builtin(name: &str) -> Option<Theme> {
        BUILTIN
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, json)| Theme::from_json(json).expect("built-in themes are valid"))
    }

    pub fn builtin_names() -> impl Iterator<Item = &'static str> {
        BUILTIN.iter().map(|(n, _)| *n)
    }

    pub fn style(&self, role: Role) -> Style {
        self.styles.get(&role).copied().unwrap_or_default()
    }
}

impl Default for Theme {
    fn default() -> Self {
        Theme::builtin("dusk").expect("dusk is built in")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtins_define_every_role() {
        for name in Theme::builtin_names() {
            let t = Theme::builtin(name).unwrap();
            let raw: serde_json::Value =
                serde_json::from_str(BUILTIN.iter().find(|b| b.0 == name).unwrap().1).unwrap();
            assert_eq!(
                raw["roles"].as_object().unwrap().len(),
                Role::ALL.len(),
                "{name}"
            );
            assert!(t.style(Role::Base).bg.is_some());
        }
    }

    #[test]
    fn palette_names_and_fallback() {
        let t = Theme::from_json(
            r##"{ "name": "t", "palette": { "a": "#102030" },
                  "roles": { "base": { "fg": "a", "bg": "#000000" },
                             "item": { "bg": "#ffffff", "bold": true } } }"##,
        )
        .unwrap();
        assert_eq!(t.style(Role::Base).fg, Some(Rgb(0x10, 0x20, 0x30)));
        // cursor_inside -> cursor -> item
        assert_eq!(t.style(Role::CursorInside).bg, Some(Rgb(255, 255, 255)));
        assert_eq!(t.style(Role::Number), t.style(Role::Base));
    }

    #[test]
    fn errors() {
        assert!(matches!(
            Theme::from_json(r#"{ "name": "t", "roles": {} }"#),
            Err(ThemeError::NoBase)
        ));
        assert!(matches!(
            Theme::from_json(r#"{ "name": "t", "roles": { "base": { "fg": "nope" } } }"#),
            Err(ThemeError::Colour(_))
        ));
    }

    #[test]
    fn patch_keeps_background() {
        let surface = Style {
            fg: Some(Rgb(1, 1, 1)),
            bg: Some(Rgb(2, 2, 2)),
            ..Style::default()
        };
        let value = Style {
            fg: Some(Rgb(3, 3, 3)),
            bold: true,
            ..Style::default()
        };
        let s = surface.patch(value);
        assert_eq!(
            (s.fg, s.bg, s.bold),
            (Some(Rgb(3, 3, 3)), Some(Rgb(2, 2, 2)), true)
        );
    }
}
