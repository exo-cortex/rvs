//! The tree: an arena with stable keys.

use std::collections::HashMap;
use std::hash::Hash;

/// Index of a node in its [`Tree`]. Only valid for that tree; keep keys
/// (not indices) across rebuilds.
pub type Ix = usize;

#[derive(Debug, Clone)]
pub struct Node<K, T> {
    pub key: K,
    pub item: T,
    /// Cells the item wants; columns are as wide as their widest item
    /// (within [`LayoutConfig`](crate::LayoutConfig) limits).
    pub width: u16,
    /// Rows the item occupies (a code field shows several lines).
    pub height: u16,
    /// Empty rows between this node's children.
    pub child_gap: u16,
    /// Can be entered without children: the host handles the keys inside
    /// (a grid, a text field). See [`NavState::inside`](crate::NavState::inside).
    pub enterable: bool,
    parent: Option<Ix>,
    children: Vec<Ix>,
}

impl<K, T> Node<K, T> {
    pub fn parent(&self) -> Option<Ix> {
        self.parent
    }

    pub fn children(&self) -> &[Ix] {
        &self.children
    }
}

/// Node 0 is the root. It is not drawn; its children form column 0.
#[derive(Debug, Clone)]
pub struct Tree<K, T> {
    nodes: Vec<Node<K, T>>,
    index: HashMap<K, Ix>,
}

impl<K: Clone + Eq + Hash, T> Tree<K, T> {
    pub const ROOT: Ix = 0;

    pub fn new(root_key: K, root_item: T) -> Self {
        let mut index = HashMap::new();
        index.insert(root_key.clone(), Self::ROOT);
        Tree {
            nodes: vec![Node {
                key: root_key,
                item: root_item,
                width: 1,
                height: 1,
                child_gap: 0,
                enterable: false,
                parent: None,
                children: Vec::new(),
            }],
            index,
        }
    }

    /// Append a child (width 1, height 1; adjust through [`Tree::node_mut`]).
    /// Keys must be unique in the tree; a duplicate key replaces the index
    /// entry, so the older node can no longer be found by key.
    pub fn add(&mut self, parent: Ix, key: K, item: T) -> Ix {
        let ix = self.nodes.len();
        self.index.insert(key.clone(), ix);
        self.nodes.push(Node {
            key,
            item,
            width: 1,
            height: 1,
            child_gap: 0,
            enterable: false,
            parent: Some(parent),
            children: Vec::new(),
        });
        self.nodes[parent].children.push(ix);
        ix
    }

    pub fn node(&self, ix: Ix) -> &Node<K, T> {
        &self.nodes[ix]
    }

    pub fn node_mut(&mut self, ix: Ix) -> &mut Node<K, T> {
        &mut self.nodes[ix]
    }

    pub fn children(&self, ix: Ix) -> &[Ix] {
        &self.nodes[ix].children
    }

    pub fn find(&self, key: &K) -> Option<Ix> {
        self.index.get(key).copied()
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.len() <= 1
    }
}
