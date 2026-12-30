//! rvs-tree-nav — navigate a tree in columns, laid out in character cells.
//!
//! ```text
//!  col 0          col 1 (cursor)     col 2 (preview)
//!  Effect List -+- SuperScope ---+-- Init
//!               |                +-- Frame        <- remembered child, on the cursor's row
//!               +- [Movement]    +-- Beat
//!               +- Fadeout
//! ```
//!
//! * [`Tree`]: an arena of items with stable keys, sizes and per-parent gaps.
//! * [`NavState`]: the cursor path, each parent's remembered child, column
//!   scroll offsets, "inside a widget". Survives rebuilding the tree as long
//!   as keys stay stable.
//! * [`layout`]: columns, item rows and connector segments for a viewport.
//!
//! No UI framework and no key bindings: front ends map keys to [`Nav`] and
//! draw the [`Layout`]. Design and rules: `wiki/modern/tui-editor.md`.

mod layout;
mod nav;
mod tree;

pub use layout::{Column, ColumnKind, Connector, Layout, LayoutConfig, Placed, Viewport, layout};
pub use nav::{Nav, NavState, Outcome};
pub use tree::{Ix, Node, Tree};
