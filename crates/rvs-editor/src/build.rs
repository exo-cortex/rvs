//! PresetDoc -> `Tree<Key, Item>` with sizes in character cells.

use rvs_core::params::{ParamKind, ParamSpec};
use rvs_preset::NodeDoc;
use rvs_tree_nav::{Ix, Tree};
use serde_json::Value;

use crate::{Editor, EffectItem, Item, Key, ParamItem, ParamView, text_of};

/// Most code lines a code item shows in the tree.
pub const CODE_LINES: usize = 8;
/// Cells per grid value (`-1234 `).
pub const GRID_CELL: u16 = 6;
/// Widest a single item may ask for.
const MAX_WIDTH: usize = 48;

impl Editor {
    /// The whole preset as a navigation tree. Cheap; rebuild after edits.
    pub fn tree(&self) -> Tree<Key, Item> {
        let mut t = Tree::new(Key::Root, Item::Root);
        let root = Tree::<Key, Item>::ROOT;
        let settings = add(
            &mut t,
            root,
            Key::Settings(Vec::new()),
            Item::Settings { preset: true },
            "preset settings",
        );
        self.add_params(&mut t, settings, &[]);
        for (i, n) in self.doc.nodes.iter().enumerate() {
            self.add_effect(&mut t, root, &[i], n);
        }
        t
    }

    fn add_effect(&self, t: &mut Tree<Key, Item>, parent: Ix, path: &[usize], n: &NodeDoc) {
        let (name, missing) = self.effect_name(n);
        let label = if n.comment.is_empty() {
            name.clone()
        } else {
            format!("{name}  {}", first_line(&n.comment))
        };
        let ix = add(
            t,
            parent,
            Key::Effect(path.to_vec()),
            Item::Effect(EffectItem {
                key: n.effect.0.clone(),
                name,
                enabled: n.enabled,
                missing,
                comment: n.comment.clone(),
            }),
            &label,
        );
        if n.effect.0 == "meta/effect-list" {
            let s = add(
                t,
                ix,
                Key::Settings(path.to_vec()),
                Item::Settings { preset: false },
                "list settings",
            );
            self.add_params(t, s, path);
            for (i, child) in n.children.iter().enumerate() {
                let mut p = path.to_vec();
                p.push(i);
                self.add_effect(t, ix, &p, child);
            }
        } else {
            self.add_params(t, ix, path);
        }
    }

    fn add_params(&self, t: &mut Tree<Key, Item>, parent: Ix, path: &[usize]) {
        let schema = self.schema(path);
        let mut tall = false;
        for spec in schema {
            if matches!(spec.kind, ParamKind::Action) {
                continue;
            }
            let view = view_of(spec, self.value(path, spec.key).as_ref());
            let (width, height) = size_of(spec, &view);
            tall |= height > 1;
            let ix = t.add(
                parent,
                Key::Param(path.to_vec(), spec.key),
                Item::Param(ParamItem { spec: *spec, view }),
            );
            let node = t.node_mut(ix);
            node.width = width;
            node.height = height;
            node.enterable = matches!(
                node.item,
                Item::Param(ParamItem {
                    view: ParamView::Grid { .. },
                    ..
                })
            );
        }
        if tall {
            t.node_mut(parent).child_gap = 1;
        }
    }
}

fn add(t: &mut Tree<Key, Item>, parent: Ix, key: Key, item: Item, label: &str) -> Ix {
    let ix = t.add(parent, key, item);
    t.node_mut(ix).width = cells(label.chars().count() + 4);
    ix
}

fn cells(n: usize) -> u16 {
    u16::try_from(n.min(MAX_WIDTH)).unwrap_or(u16::MAX)
}

fn first_line(s: &str) -> &str {
    s.lines().next().unwrap_or_default()
}

/// Decode a JSON config value for display.
pub(crate) fn view_of(spec: &ParamSpec, v: Option<&Value>) -> ParamView {
    let Some(v) = v.filter(|v| !v.is_null()) else {
        return ParamView::Unset;
    };
    match spec.kind {
        ParamKind::Bool => ParamView::Toggle(v.as_bool().unwrap_or(false)),
        ParamKind::Int { .. } => ParamView::Int(v.as_i64().unwrap_or(0)),
        ParamKind::Float { .. } => ParamView::Float(v.as_f64().unwrap_or(0.0)),
        ParamKind::Color => {
            let s = v.as_str().unwrap_or_default().to_owned();
            ParamView::Color(s.parse().ok(), s)
        }
        ParamKind::Select { options } => {
            let raw = v.as_str().map_or_else(|| v.to_string(), str::to_owned);
            let index = options.iter().position(|o| *o == raw);
            ParamView::Choice {
                options,
                index,
                raw,
            }
        }
        ParamKind::Text { code: Some(_) } => {
            ParamView::Code(text_of(Some(v)).lines().map(str::to_owned).collect())
        }
        ParamKind::Text { code: None } => ParamView::Text(text_of(Some(v))),
        ParamKind::Resource { .. } => ParamView::Resource(text_of(Some(v))),
        ParamKind::List {
            item,
            min_len,
            max_len,
        } => {
            let arr = v.as_array().map_or(&[][..], Vec::as_slice);
            let side = (f64::from(min_len)).sqrt() as usize;
            let square = min_len == max_len && side > 1 && side * side == min_len as usize;
            let ints = matches!(
                item,
                [ParamSpec {
                    kind: ParamKind::Int { .. },
                    ..
                }]
            );
            if square && ints && arr.len() == min_len as usize {
                ParamView::Grid {
                    cols: side,
                    values: arr.iter().map(|x| x.as_i64().unwrap_or(0)).collect(),
                }
            } else {
                ParamView::List(arr.len())
            }
        }
        ParamKind::Action => ParamView::Unset,
    }
}

/// Cells (width, height) an item wants: label, then the value.
fn size_of(spec: &ParamSpec, view: &ParamView) -> (u16, u16) {
    let label = spec.label.chars().count() + 2;
    let one = |value: usize| (cells(label + value + 2), 1);
    match view {
        ParamView::Toggle(_) => one(3),
        ParamView::Int(i) => one(i.to_string().len()),
        ParamView::Float(f) => one(format!("{f:.3}").len()),
        ParamView::Choice { options, raw, .. } => {
            let widest = options.iter().map(|o| o.chars().count()).max().unwrap_or(0);
            one(widest.max(raw.chars().count()).min(24))
        }
        ParamView::Text(s) | ParamView::Resource(s) => one(s.chars().count().clamp(2, 32)),
        ParamView::Color(..) | ParamView::List(_) => one(10),
        ParamView::Unset => one(1),
        ParamView::Code(lines) => {
            let widest = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0);
            let shown = lines.len().clamp(1, CODE_LINES);
            let width = cells(widest.max(label) + 2);
            (width, u16::try_from(shown + 1).unwrap_or(u16::MAX))
        }
        ParamView::Grid { cols, values } => {
            let rows = values.len().div_ceil(*cols);
            let width = usize::from(GRID_CELL) * cols + 2;
            (
                cells(width.max(label)),
                u16::try_from(rows + 1).unwrap_or(u16::MAX),
            )
        }
    }
}
