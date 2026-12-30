//! rvs-theme -> ratatui styles.

use ratatui::style::{Color, Modifier, Style};
use rvs_theme::{Role, Theme};

pub(crate) fn convert(s: rvs_theme::Style) -> Style {
    let mut out = Style::default();
    if let Some(c) = s.fg {
        out = out.fg(Color::Rgb(c.0, c.1, c.2));
    }
    if let Some(c) = s.bg {
        out = out.bg(Color::Rgb(c.0, c.1, c.2));
    }
    for (on, m) in [
        (s.bold, Modifier::BOLD),
        (s.dim, Modifier::DIM),
        (s.italic, Modifier::ITALIC),
        (s.underline, Modifier::UNDERLINED),
    ] {
        if on {
            out = out.add_modifier(m);
        }
    }
    out
}

/// A surface role with a value role's text colour on top.
pub(crate) fn on(theme: &Theme, surface: Role, value: Role) -> Style {
    convert(theme.style(surface).patch(theme.style(value).fg_only()))
}

pub(crate) fn role(theme: &Theme, r: Role) -> Style {
    convert(theme.style(r))
}
