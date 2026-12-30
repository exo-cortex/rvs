//! Cursor movement with per-parent memory.

use std::collections::HashMap;
use std::hash::Hash;

use crate::tree::{Ix, Tree};

/// A navigation action. Front ends map their keys onto these.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nav {
    Up,
    Down,
    /// Into the children (the remembered one), or into an enterable widget.
    Right,
    Left,
    /// Leave a widget, or go to the parent (Shift+Left).
    Parent,
    First,
    Last,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Moved,
    /// Nothing to move to (edge, no children).
    Blocked,
    /// Now inside an enterable widget; the host handles keys until it
    /// calls [`NavState::leave`] or sends [`Nav::Parent`].
    Entered,
    /// Left a widget; the cursor is on the widget's item again.
    Left,
}

/// Cursor and memory, keyed by node keys so it survives tree rebuilds.
#[derive(Debug, Clone)]
pub struct NavState<K> {
    /// Keys below the root, last = cursor.
    pub(crate) path: Vec<K>,
    /// Parent key -> last cursored child key.
    pub(crate) remembered: HashMap<K, K>,
    /// Parent key -> screen row of its first child (column scroll).
    pub(crate) offsets: HashMap<K, i32>,
    inside: bool,
}

impl<K> Default for NavState<K> {
    fn default() -> Self {
        NavState {
            path: Vec::new(),
            remembered: HashMap::new(),
            offsets: HashMap::new(),
            inside: false,
        }
    }
}

impl<K: Clone + Eq + Hash> NavState<K> {
    /// Is the cursor inside an enterable widget?
    pub fn inside(&self) -> bool {
        self.inside
    }

    /// Leave the widget (the host decided, e.g. Left at its edge).
    pub fn leave(&mut self) {
        self.inside = false;
    }

    /// The cursor's node, after repairing the path against `tree`.
    pub fn cursor<T>(&mut self, tree: &Tree<K, T>) -> Option<Ix> {
        self.chain(tree).last().copied()
    }

    /// Put the cursor on `key` (if it exists), remembering the way there.
    pub fn select<T>(&mut self, tree: &Tree<K, T>, key: &K) -> bool {
        let Some(mut ix) = tree.find(key) else {
            return false;
        };
        let mut keys = Vec::new();
        while let Some(parent) = tree.node(ix).parent() {
            let k = tree.node(ix).key.clone();
            self.remembered
                .insert(tree.node(parent).key.clone(), k.clone());
            keys.push(k);
            ix = parent;
        }
        keys.reverse();
        self.path = keys;
        self.inside = false;
        true
    }

    /// The cursor path as node indices, repaired against `tree`: a key that
    /// vanished is replaced by the parent's remembered child, else its first
    /// (or the previous sibling position when the node was removed).
    pub fn chain<T>(&mut self, tree: &Tree<K, T>) -> Vec<Ix> {
        let mut chain = Vec::with_capacity(self.path.len());
        let mut parent = Tree::<K, T>::ROOT;
        let mut repaired = false;
        for key in &self.path {
            let kids = tree.children(parent);
            if let Some(c) = kids.iter().copied().find(|&c| tree.node(c).key == *key) {
                chain.push(c);
                parent = c;
            } else {
                if let Some(c) = self.default_child(tree, parent) {
                    chain.push(c);
                }
                repaired = true;
                break;
            }
        }
        if chain.is_empty()
            && let Some(c) = self.default_child(tree, Tree::<K, T>::ROOT)
        {
            chain.push(c);
            repaired = true;
        }
        if repaired {
            self.path = chain.iter().map(|&i| tree.node(i).key.clone()).collect();
            self.inside = false;
        }
        chain
    }

    /// The child Right would land on: the remembered one, else the first.
    pub fn default_child<T>(&self, tree: &Tree<K, T>, parent: Ix) -> Option<Ix> {
        let kids = tree.children(parent);
        self.remembered
            .get(&tree.node(parent).key)
            .and_then(|k| kids.iter().copied().find(|&c| tree.node(c).key == *k))
            .or_else(|| kids.first().copied())
    }

    pub fn apply<T>(&mut self, tree: &Tree<K, T>, nav: Nav) -> Outcome {
        let chain = self.chain(tree);
        let Some(&cursor) = chain.last() else {
            return Outcome::Blocked;
        };
        if self.inside {
            return if matches!(nav, Nav::Parent | Nav::Left) {
                self.inside = false;
                Outcome::Left
            } else {
                Outcome::Blocked
            };
        }
        let parent = tree.node(cursor).parent().unwrap_or(Tree::<K, T>::ROOT);
        let siblings = tree.children(parent);
        let pos = siblings.iter().position(|&s| s == cursor).unwrap_or(0);
        let sibling = |to: usize| (to != pos).then(|| siblings[to]);
        let target = match nav {
            Nav::Up => pos.checked_sub(1).and_then(sibling),
            Nav::Down => (pos + 1 < siblings.len()).then(|| siblings[pos + 1]),
            Nav::First => sibling(0),
            Nav::Last => sibling(siblings.len() - 1),
            Nav::Right => {
                return match self.default_child(tree, cursor) {
                    Some(child) => {
                        self.path.push(tree.node(child).key.clone());
                        self.remember(tree, cursor, child);
                        Outcome::Moved
                    }
                    None if tree.node(cursor).enterable => {
                        self.inside = true;
                        Outcome::Entered
                    }
                    None => Outcome::Blocked,
                };
            }
            Nav::Left | Nav::Parent => {
                return if self.path.len() > 1 {
                    self.path.pop();
                    Outcome::Moved
                } else {
                    Outcome::Blocked
                };
            }
        };
        match target {
            Some(t) => {
                if let Some(last) = self.path.last_mut() {
                    *last = tree.node(t).key.clone();
                }
                self.remember(tree, parent, t);
                Outcome::Moved
            }
            None => Outcome::Blocked,
        }
    }

    fn remember<T>(&mut self, tree: &Tree<K, T>, parent: Ix, child: Ix) {
        self.remembered
            .insert(tree.node(parent).key.clone(), tree.node(child).key.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// a(a1 a2 a3) b(b1) c
    fn tree() -> Tree<&'static str, ()> {
        let mut t = Tree::new("root", ());
        let a = t.add(Tree::<&str, ()>::ROOT, "a", ());
        let b = t.add(Tree::<&str, ()>::ROOT, "b", ());
        t.add(Tree::<&str, ()>::ROOT, "c", ());
        for k in ["a1", "a2", "a3"] {
            t.add(a, k, ());
        }
        t.add(b, "b1", ());
        t
    }

    fn at(s: &mut NavState<&'static str>, t: &Tree<&'static str, ()>) -> &'static str {
        let ix = s.cursor(t).unwrap();
        t.node(ix).key
    }

    #[test]
    fn starts_on_first_and_moves() {
        let t = tree();
        let mut s = NavState::default();
        assert_eq!(at(&mut s, &t), "a");
        assert_eq!(s.apply(&t, Nav::Up), Outcome::Blocked);
        assert_eq!(s.apply(&t, Nav::Down), Outcome::Moved);
        assert_eq!(at(&mut s, &t), "b");
        assert_eq!(s.apply(&t, Nav::Last), Outcome::Moved);
        assert_eq!(at(&mut s, &t), "c");
        assert_eq!(s.apply(&t, Nav::Right), Outcome::Blocked);
    }

    #[test]
    fn remembers_last_child() {
        let t = tree();
        let mut s = NavState::default();
        s.apply(&t, Nav::Right);
        s.apply(&t, Nav::Down);
        s.apply(&t, Nav::Down);
        assert_eq!(at(&mut s, &t), "a3");
        s.apply(&t, Nav::Left);
        s.apply(&t, Nav::Down);
        s.apply(&t, Nav::Up);
        s.apply(&t, Nav::Right);
        assert_eq!(at(&mut s, &t), "a3");
    }

    #[test]
    fn enters_and_leaves_widgets() {
        let mut t = tree();
        let c = t.find(&"c").unwrap();
        t.node_mut(c).enterable = true;
        let mut s = NavState::default();
        s.apply(&t, Nav::Last);
        assert_eq!(s.apply(&t, Nav::Right), Outcome::Entered);
        assert!(s.inside());
        assert_eq!(s.apply(&t, Nav::Down), Outcome::Blocked);
        assert_eq!(s.apply(&t, Nav::Parent), Outcome::Left);
        assert!(!s.inside());
        assert_eq!(at(&mut s, &t), "c");
    }

    #[test]
    fn repairs_after_removal() {
        let t = tree();
        let mut s = NavState::default();
        s.select(&t, &"a2");
        assert_eq!(at(&mut s, &t), "a2");
        // a2 gone: rebuilt tree without it
        let mut t2 = Tree::new("root", ());
        let a = t2.add(Tree::<&str, ()>::ROOT, "a", ());
        t2.add(a, "a1", ());
        t2.add(a, "a3", ());
        assert_eq!(at(&mut s, &t2), "a1");
    }
}
