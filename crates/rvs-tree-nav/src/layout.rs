//! Columns, rows and connectors in character cells.
//!
//! ```text
//!  x ->  col.x        col.x+width   connector     next col.x
//!        +-----------+-------+-------------------+-----------+
//!  row 3 | parent    | ------+------------------ | child 0   |
//!  row 4 |           |       |                   |           |
//!  row 5 |           |       +------------------ | child 1   |
//! ```
//!
//! Rows are `i32` relative to the viewport top and may lie outside it;
//! front ends clip.

use std::hash::Hash;

use crate::nav::NavState;
use crate::tree::{Ix, Tree};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Viewport {
    pub width: u16,
    pub height: u16,
}

#[derive(Debug, Clone, Copy)]
pub struct LayoutConfig {
    pub min_column: u16,
    pub max_column: u16,
    /// Cells between two columns, where the connector is drawn.
    pub connector: u16,
    /// How many columns to the right of the cursor may be previewed.
    pub max_preview: usize,
}

impl Default for LayoutConfig {
    fn default() -> Self {
        LayoutConfig {
            min_column: 8,
            max_column: 28,
            connector: 5,
            max_preview: 3,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnKind {
    /// Left of the cursor; its active item is on the cursor's path.
    Ancestor,
    Cursor,
    /// Right of the cursor; its active item is where Right would land.
    Preview,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placed {
    pub ix: Ix,
    /// First row of the item.
    pub y: i32,
    pub height: u16,
    /// On the cursor path (ancestor columns), the cursor itself, or the
    /// remembered child (preview columns).
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    /// Tree depth: 0 = the root's children.
    pub depth: usize,
    pub kind: ColumnKind,
    /// The node whose children this column shows.
    pub parent: Ix,
    pub x: u16,
    pub width: u16,
    pub items: Vec<Placed>,
}

/// Lines from a parent to its children: a bar from `(x, from_y)` to the
/// trunk at `x + width / 2`, the trunk spanning `from_y` and every `to_y`,
/// and a branch from the trunk to `x + width` on every `to_y`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connector {
    pub x: u16,
    pub width: u16,
    pub from_y: i32,
    pub to_ys: Vec<i32>,
    /// Row of the active child.
    pub active_y: i32,
    /// Kind of the child column.
    pub kind: ColumnKind,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Layout {
    pub columns: Vec<Column>,
    pub connectors: Vec<Connector>,
    pub cursor: Option<Ix>,
    pub inside: bool,
}

/// Lay out the visible part of `tree` around the cursor. Updates the
/// column scroll offsets in `state` (scrolls the cursor into view, freezes
/// preview alignment for the moment the cursor enters).
pub fn layout<K: Clone + Eq + Hash, T>(
    tree: &Tree<K, T>,
    state: &mut NavState<K>,
    view: Viewport,
    cfg: &LayoutConfig,
) -> Layout {
    let chain = state.chain(tree);
    let Some(&cursor) = chain.last() else {
        return Layout::default();
    };
    let d = chain.len() - 1;

    // parent and active item of every column, cursor path then previews
    let mut parents: Vec<Ix> = std::iter::once(Tree::<K, T>::ROOT)
        .chain(chain[..d].iter().copied())
        .collect();
    let mut actives = chain.clone();
    let mut p = cursor;
    for _ in 0..cfg.max_preview {
        let Some(c) = state.default_child(tree, p) else {
            break;
        };
        parents.push(p);
        actives.push(c);
        p = c;
    }

    // vertical: rows relative to the column top, then offsets
    let view_h = i32::from(view.height);
    let mut rel: Vec<Vec<i32>> = Vec::with_capacity(parents.len());
    let mut offsets = Vec::with_capacity(parents.len());
    let mut active_rows: Vec<i32> = Vec::with_capacity(parents.len());
    for (k, (&parent, &active)) in parents.iter().zip(&actives).enumerate() {
        let ColumnRows {
            rows,
            active_rel,
            active_h,
            height: col_h,
        } = column_rows(tree, parent, active);
        let aligned = clamp_column(
            k.checked_sub(1)
                .map_or(0, |prev| active_rows[prev] - active_rel),
            col_h,
            view_h,
            active_rel,
            active_h,
        );
        let key = &tree.node(parent).key;
        let mut off = if k <= d {
            state.offsets.get(key).copied().unwrap_or(aligned)
        } else {
            aligned
        };
        if k == d {
            let top = off + active_rel;
            if top < 0 {
                off -= top;
            } else if top + active_h > view_h {
                off -= (top + active_h - view_h).min(top);
            }
        }
        state.offsets.insert(key.clone(), off);
        active_rows.push(off + active_rel);
        offsets.push(off);
        rel.push(rows);
    }

    let widths: Vec<u16> = parents
        .iter()
        .map(|&p| column_width(tree, p, view, cfg))
        .collect();
    let (first, last) = visible_range(&widths, d, view, cfg);

    let mut columns = Vec::with_capacity(last - first + 1);
    let mut x: u16 = 0;
    for k in first..=last {
        let kind = match k.cmp(&d) {
            std::cmp::Ordering::Less => ColumnKind::Ancestor,
            std::cmp::Ordering::Equal => ColumnKind::Cursor,
            std::cmp::Ordering::Greater => ColumnKind::Preview,
        };
        let items = tree
            .children(parents[k])
            .iter()
            .zip(&rel[k])
            .map(|(&c, &r)| Placed {
                ix: c,
                y: offsets[k] + r,
                height: tree.node(c).height,
                active: c == actives[k],
            })
            .collect();
        columns.push(Column {
            depth: k,
            kind,
            parent: parents[k],
            x,
            width: widths[k],
            items,
        });
        x = x.saturating_add(widths[k]).saturating_add(cfg.connector);
    }

    let connectors = connect(&columns, &active_rows, cfg);
    Layout {
        columns,
        connectors,
        cursor: Some(cursor),
        inside: state.inside(),
    }
}

struct ColumnRows {
    /// First row of every child, relative to the column top.
    rows: Vec<i32>,
    active_rel: i32,
    active_h: i32,
    height: i32,
}

fn column_rows<K: Clone + Eq + Hash, T>(tree: &Tree<K, T>, parent: Ix, active: Ix) -> ColumnRows {
    let gap = i32::from(tree.node(parent).child_gap);
    let mut rows = Vec::new();
    let mut y = 0;
    let (mut active_rel, mut active_h) = (0, 1);
    for &c in tree.children(parent) {
        if c == active {
            active_rel = y;
            active_h = i32::from(tree.node(c).height);
        }
        rows.push(y);
        y += i32::from(tree.node(c).height) + gap;
    }
    ColumnRows {
        rows,
        active_rel,
        active_h,
        height: (y - gap).max(0),
    }
}

/// Connectors between neighbouring visible columns.
fn connect(columns: &[Column], active_rows: &[i32], cfg: &LayoutConfig) -> Vec<Connector> {
    columns
        .windows(2)
        .map(|pair| {
            let (from, to) = (&pair[0], &pair[1]);
            Connector {
                x: from.x + from.width,
                width: cfg.connector,
                from_y: active_rows[from.depth],
                to_ys: to.items.iter().map(|p| p.y).collect(),
                active_y: active_rows[to.depth],
                kind: to.kind,
            }
        })
        .collect()
}

/// Widest child, within the configured limits and the viewport.
fn column_width<K: Clone + Eq + Hash, T>(
    tree: &Tree<K, T>,
    parent: Ix,
    view: Viewport,
    cfg: &LayoutConfig,
) -> u16 {
    let w = tree
        .children(parent)
        .iter()
        .map(|&c| tree.node(c).width)
        .max()
        .unwrap_or(0);
    w.clamp(cfg.min_column, cfg.max_column).min(view.width)
}

/// Which columns fit: the cursor column `d` first, then one preview, then
/// ancestors leftwards, then further previews.
fn visible_range(widths: &[u16], d: usize, view: Viewport, cfg: &LayoutConfig) -> (usize, usize) {
    let fits = |a: usize, b: usize| {
        let cols: u32 = widths[a..=b].iter().map(|&w| u32::from(w)).sum();
        cols + u32::from(cfg.connector) * (b - a) as u32 <= u32::from(view.width)
    };
    let (mut first, mut last) = (d, d);
    if last + 1 < widths.len() && fits(first, last + 1) {
        last += 1;
    }
    while first > 0 && fits(first - 1, last) {
        first -= 1;
    }
    while last + 1 < widths.len() && fits(first, last + 1) {
        last += 1;
    }
    (first, last)
}

/// "If possible": a column that fits the screen stays entirely on it; a
/// taller column only keeps its active item (`rel`, `h`) visible, so the
/// alignment wins even if that leaves empty rows above.
fn clamp_column(off: i32, col_h: i32, view_h: i32, rel: i32, h: i32) -> i32 {
    if col_h <= view_h {
        off.clamp(0, view_h - col_h)
    } else {
        let (lo, hi) = (-rel, view_h - rel - h);
        off.clamp(lo.min(hi), hi.max(lo))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nav::Nav;

    /// 6 top items t0..t5; t3 has children c0..c2.
    fn tree() -> Tree<String, ()> {
        let mut t = Tree::new("root".to_string(), ());
        for i in 0..6 {
            let ix = t.add(Tree::<String, ()>::ROOT, format!("t{i}"), ());
            if i == 3 {
                for j in 0..3 {
                    t.add(ix, format!("c{j}"), ());
                }
            }
        }
        t
    }

    const VIEW: Viewport = Viewport {
        width: 80,
        height: 10,
    };

    fn row_of(l: &Layout, t: &Tree<String, ()>, key: &str) -> Option<(usize, i32)> {
        let ix = t.find(&key.to_string())?;
        l.columns
            .iter()
            .find_map(|c| c.items.iter().find(|p| p.ix == ix).map(|p| (c.depth, p.y)))
    }

    #[test]
    fn preview_aligns_with_cursor() {
        let t = tree();
        let mut s = NavState::default();
        s.select(&t, &"t3".to_string());
        let l = layout(&t, &mut s, VIEW, &LayoutConfig::default());
        assert_eq!(row_of(&l, &t, "t3"), Some((0, 3)));
        assert_eq!(row_of(&l, &t, "c0"), Some((1, 3)));
        assert_eq!(l.connectors.len(), 1);
        assert_eq!(l.connectors[0].from_y, 3);
        assert_eq!(l.connectors[0].to_ys, vec![3, 4, 5]);
        // entering needs no jump; moving down keeps the column
        s.apply(&t, Nav::Right);
        let l = layout(&t, &mut s, VIEW, &LayoutConfig::default());
        assert_eq!(row_of(&l, &t, "c0"), Some((1, 3)));
        s.apply(&t, Nav::Down);
        let l = layout(&t, &mut s, VIEW, &LayoutConfig::default());
        assert_eq!(row_of(&l, &t, "c1"), Some((1, 4)));
        assert_eq!(l.columns[1].kind, ColumnKind::Cursor);
        assert_eq!(l.columns[0].kind, ColumnKind::Ancestor);
    }

    #[test]
    fn remembered_child_aligns_and_clamps() {
        let t = tree();
        let mut s = NavState::default();
        s.select(&t, &"c2".to_string());
        s.apply(&t, Nav::Left);
        let l = layout(&t, &mut s, VIEW, &LayoutConfig::default());
        // c2 on t3's row (3): c0 at 1
        assert_eq!(row_of(&l, &t, "c2"), Some((1, 3)));
        assert_eq!(row_of(&l, &t, "c0"), Some((1, 1)));
        // t0 has no children: nothing previewed
        s.apply(&t, Nav::First);
        let l = layout(&t, &mut s, VIEW, &LayoutConfig::default());
        assert_eq!(l.columns.len(), 1);
        // short view: the column of 3 clamps to stay on screen
        s.select(&t, &"t5".to_string());
        let short = Viewport {
            width: 80,
            height: 4,
        };
        let l = layout(&t, &mut s, short, &LayoutConfig::default());
        assert_eq!(row_of(&l, &t, "t5"), Some((0, 3)));
    }

    #[test]
    fn tall_column_still_aligns() {
        let mut t = tree();
        let t3 = t.find(&"t3".to_string()).unwrap();
        for j in 3..20 {
            t.add(t3, format!("c{j}"), ());
        }
        let mut s = NavState::default();
        s.select(&t, &"t3".to_string());
        let l = layout(&t, &mut s, VIEW, &LayoutConfig::default());
        assert_eq!(row_of(&l, &t, "c0"), Some((1, 3)));
    }

    #[test]
    fn narrow_view_shows_cursor_and_preview() {
        let t = tree();
        let mut s = NavState::default();
        s.select(&t, &"c0".to_string());
        let narrow = Viewport {
            width: 12,
            height: 10,
        };
        let l = layout(&t, &mut s, narrow, &LayoutConfig::default());
        assert_eq!(l.columns.len(), 1);
        assert_eq!(l.columns[0].kind, ColumnKind::Cursor);
        assert_eq!(l.columns[0].x, 0);
    }
}
