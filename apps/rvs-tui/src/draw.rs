//! Draws a `rvs_tree_nav::Layout` into a ratatui buffer: items are blocks
//! with a background (no borders), connectors are ASCII lines.
//!
//! ```text
//!  Effect List  > -+- list settings  >
//!                  |
//!  Convolution  >  +- SuperScope     >
//! ```

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use rvs_editor::{EffectItem, GRID_CELL, Item, Key, ParamItem, ParamView};
use rvs_theme::{Role, Theme};
use rvs_tree_nav::{ColumnKind, Connector, Layout, Placed, Tree};

use crate::style::{convert, on, role};

pub(crate) struct View<'a> {
    pub tree: &'a Tree<Key, Item>,
    pub layout: &'a Layout,
    pub theme: &'a Theme,
    /// Cell under the cursor inside a grid widget.
    pub grid_cell: usize,
}

impl View<'_> {
    pub(crate) fn draw(&self, area: Rect, buf: &mut Buffer) {
        buf.set_style(area, role(self.theme, Role::Base));
        for c in &self.layout.connectors {
            self.connector(area, buf, c);
        }
        for col in &self.layout.columns {
            for p in &col.items {
                let surface = self.surface(col.kind, p);
                self.item(area, buf, col.x, col.width, p, surface);
            }
        }
    }

    fn surface(&self, kind: ColumnKind, p: &Placed) -> Role {
        match (kind, p.active) {
            (ColumnKind::Cursor, true) if self.layout.inside => Role::ItemPath,
            (ColumnKind::Cursor, true) => Role::Cursor,
            (ColumnKind::Ancestor, true) => Role::ItemPath,
            (ColumnKind::Preview, true) => Role::ItemPreview,
            _ => Role::Item,
        }
    }

    /// Text style for a value role on `surface`; the cursor keeps its own
    /// colours so everything on it stays readable.
    fn text(&self, surface: Role, value: Role) -> Style {
        if surface == Role::Cursor {
            role(self.theme, Role::Cursor)
        } else {
            on(self.theme, surface, value)
        }
    }

    fn item(&self, area: Rect, buf: &mut Buffer, x: u16, w: u16, p: &Placed, surface: Role) {
        let node = self.tree.node(p.ix);
        let rows = |r: u16| row(area, p.y + i32::from(r));
        let base = role(self.theme, surface);
        for r in 0..p.height {
            if let Some(y) = rows(r) {
                buf.set_style(Rect::new(area.x + x, y, w, 1), base);
            }
        }
        let has_children = !node.children().is_empty();
        let Some(y0) = rows(0) else {
            // first row off screen: still draw visible body rows below
            if let Item::Param(param) = &node.item {
                self.body(area, buf, x, w, p, param, surface);
            }
            return;
        };
        let put = |buf: &mut Buffer, dx: u16, s: &str, st: Style| {
            if dx < w {
                buf.set_stringn(area.x + x + dx, y0, s, usize::from(w - dx), st);
            }
        };
        let right = |buf: &mut Buffer, s: &str, st: Style| {
            let len = u16::try_from(s.chars().count()).unwrap_or(w);
            if len + 2 <= w {
                put(buf, w - len - 1, s, st);
            }
        };
        match &node.item {
            Item::Root => {}
            Item::Effect(e) => self.effect(buf, e, surface, put),
            Item::Settings { preset } => {
                let label = if *preset {
                    "preset settings"
                } else {
                    "list settings"
                };
                put(buf, 1, label, self.text(surface, Role::Group));
            }
            Item::Param(param) => {
                put(buf, 1, param.spec.label, self.text(surface, Role::Label));
                if let Some((value, r)) = inline_value(&param.view) {
                    right(buf, &value, self.text(surface, r));
                }
                if let ParamView::Color(Some(c), _) = &param.view {
                    let swatch = convert(rvs_theme::Style {
                        bg: Some(rvs_theme::Rgb(c.r, c.g, c.b)),
                        ..rvs_theme::Style::default()
                    });
                    right(buf, "  ", swatch);
                }
                self.body(area, buf, x, w, p, param, surface);
            }
        }
        if has_children {
            right(buf, ">", self.text(surface, Role::Hint));
        }
    }

    fn effect(
        &self,
        buf: &mut Buffer,
        e: &EffectItem,
        surface: Role,
        put: impl Fn(&mut Buffer, u16, &str, Style),
    ) {
        let name_role = if e.missing {
            Role::Missing
        } else if e.enabled {
            Role::Text
        } else {
            Role::Disabled
        };
        let mark = if e.enabled { " " } else { "-" };
        put(buf, 0, mark, self.text(surface, Role::Disabled));
        put(buf, 1, &e.name, self.text(surface, name_role));
        let used = u16::try_from(e.name.chars().count()).unwrap_or(u16::MAX);
        if e.missing {
            put(
                buf,
                used.saturating_add(2),
                "(no-op)",
                self.text(surface, Role::Missing),
            );
        } else if let Some(first) = e.comment.lines().next() {
            put(
                buf,
                used.saturating_add(3),
                first,
                self.text(surface, Role::Hint),
            );
        }
    }

    /// Rows below the label: code lines, grid cells.
    #[expect(
        clippy::too_many_arguments,
        clippy::many_single_char_names,
        reason = "drawing context, names as in `item`"
    )]
    fn body(
        &self,
        area: Rect,
        buf: &mut Buffer,
        x: u16,
        w: u16,
        p: &Placed,
        param: &ParamItem,
        surface: Role,
    ) {
        let inner = w.saturating_sub(2);
        match &param.view {
            ParamView::Code(lines) => {
                let code = role(self.theme, Role::Code);
                let shown = usize::from(p.height.saturating_sub(1));
                let empty = [String::from("(empty)")];
                let lines = if lines.is_empty() { &empty[..] } else { lines };
                for (i, line) in lines.iter().take(shown).enumerate() {
                    let r = u16::try_from(i + 1).unwrap_or(u16::MAX);
                    if let Some(y) = row(area, p.y + i32::from(r)) {
                        let rect = Rect::new(area.x + x + 1, y, inner, 1);
                        buf.set_style(rect, code);
                        let more = i + 1 == shown && lines.len() > shown;
                        let text = if more { "..." } else { line.as_str() };
                        buf.set_stringn(
                            rect.x + 1,
                            y,
                            text,
                            usize::from(inner.saturating_sub(1)),
                            code,
                        );
                    }
                }
            }
            ParamView::Grid { cols, values } => {
                let inside = self.layout.inside && surface == Role::ItemPath;
                for (i, v) in values.iter().enumerate() {
                    let (r, c) = (i / cols + 1, i % cols);
                    let Ok(r) = u16::try_from(r) else { continue };
                    let Some(y) = row(area, p.y + i32::from(r)) else {
                        continue;
                    };
                    let cx = 1 + u16::try_from(c).unwrap_or(0) * GRID_CELL;
                    if cx + GRID_CELL > w {
                        continue;
                    }
                    let st = if inside && i == self.grid_cell {
                        role(self.theme, Role::CursorInside)
                    } else if *v == 0 {
                        self.text(surface, Role::Hint)
                    } else {
                        self.text(surface, Role::Number)
                    };
                    let s = format!("{v:>w$}", w = usize::from(GRID_CELL - 1));
                    buf.set_string(area.x + x + cx, y, s, st);
                }
            }
            _ => {}
        }
    }

    fn connector(&self, area: Rect, buf: &mut Buffer, c: &Connector) {
        let plain = role(self.theme, Role::Connector);
        let path = role(self.theme, Role::ConnectorPath);
        let trunk = c.x + c.width / 2;
        let end = c.x + c.width.saturating_sub(1);
        let mut set = |x: u16, y: i32, ch: char, st: Style| {
            if let Some(y) = row(area, y)
                && x < area.width
                && let Some(cell) = buf.cell_mut((area.x + x, y))
            {
                cell.set_char(ch).set_style(st);
            }
        };
        let lo = c
            .to_ys
            .iter()
            .copied()
            .chain([c.from_y])
            .min()
            .unwrap_or(c.from_y);
        let hi = c
            .to_ys
            .iter()
            .copied()
            .chain([c.from_y])
            .max()
            .unwrap_or(c.from_y);
        for y in lo..=hi {
            set(trunk, y, '|', plain);
        }
        for &y in &c.to_ys {
            for x in trunk + 1..end {
                set(x, y, '-', plain);
            }
            set(trunk, y, '+', plain);
        }
        // the way from the parent to the active child, on top
        for x in c.x + 1..trunk {
            set(x, c.from_y, '-', path);
        }
        let (a, b) = (c.from_y.min(c.active_y), c.from_y.max(c.active_y));
        for y in a..=b {
            set(trunk, y, '|', path);
        }
        for x in trunk + 1..end {
            set(x, c.active_y, '-', path);
        }
        for &y in c.to_ys.iter().filter(|&&y| (a..=b).contains(&y)) {
            set(trunk, y, '+', path);
        }
        set(trunk, c.from_y, '+', path);
    }
}

/// Screen row for a layout row, if visible.
fn row(area: Rect, y: i32) -> Option<u16> {
    let y = u16::try_from(y).ok()?;
    (y < area.height).then(|| area.y + y)
}

/// The value shown on the label row, and its role.
fn inline_value(view: &ParamView) -> Option<(String, Role)> {
    Some(match view {
        ParamView::Toggle(true) => ("[x]".into(), Role::ValueOn),
        ParamView::Toggle(false) => ("[ ]".into(), Role::ValueOff),
        ParamView::Int(i) => (i.to_string(), Role::Number),
        ParamView::Float(f) => (format!("{f:.3}"), Role::Number),
        ParamView::Choice { raw, .. } => (raw.clone(), Role::Choice),
        ParamView::Color(_, s) => (format!("{s}   "), Role::Text),
        ParamView::Text(s) | ParamView::Resource(s) => (s.clone(), Role::Text),
        ParamView::List(n) => (format!("({n} items)"), Role::Hint),
        ParamView::Unset => ("-".into(), Role::Hint),
        ParamView::Code(_) | ParamView::Grid { .. } => return None,
    })
}
