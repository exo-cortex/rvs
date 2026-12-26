//! # rvs-eel
//!
//! ```text
//!  source ─► lexer ─► parser ─► AST ─┬─► interpreter        (reference, portable)
//!                                    ├─► Cranelift JIT      (fast CPU, phase 3)
//!                                    └─► purity analysis ─► WGSL (per-point code
//!                                                               without carried state)
//! ```
//!
//! Semantics follow vis_avs' EEL2 (not the original AVS 2.81 evaluator):
//! all values are [`EelNum`](rvs_core::types::EelNum) (f64), variables are
//! per-effect, `reg00..reg99` and `gmegabuf` are preset-global
//! ([`Globals`](rvs_core::frame::Globals)).
//!
//! **Carried state** is the key property for the GPU: in a Superscope,
//! `fv = fv + …` in per-point code makes point *i* depend on point *i-1*, so
//! points must be evaluated in order on the CPU. Code where every variable is
//! written before it is read (per point) is *pure* and may be transpiled.

/// A compiled code block (init / frame / beat / point).
#[derive(Debug)]
pub struct Program {
    _private: (),
}

/// Result of analysing a per-point block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Purity {
    /// No variable is read before written within one point: parallelisable.
    Pure,
    /// These variables carry state from one point to the next.
    Carries(Vec<String>),
}
