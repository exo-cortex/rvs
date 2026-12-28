//! # rvs-eel
//!
//! ```text
//!  source ─► segments ─► lexer ─► parser ─► AST ─┬─► interpreter        (reference, portable)
//!            (EEL1 compat: one statement          ├─► Cranelift JIT      (fast CPU, phase 3)
//!             fails → only it is dropped)         └─► purity analysis ─► WGSL (per-point code
//!                                                                         without carried state)
//! ```
//!
//! Semantics follow vis_avs: WDL-EEL2 in EEL1 compat mode
//! (`vis_avs/avs/3rdparty/WDL-EEL2`), not the original AVS 2.81 evaluator.
//! All values are [`EelNum`](rvs_core::types::EelNum) (f64); maths is IEEE
//! f64 via `libm` rather than x87 (`wiki/decisions/0003`).
//!
//! **Carried state** is the key property for the GPU: in a SuperScope,
//! `fv = fv + …` in per-point code makes point *i* depend on point *i-1*, so
//! points must be evaluated in order on the CPU. Code where every variable is
//! written before it is read (per point) is *pure* and may be transpiled.

pub mod ast;
pub mod functions;
pub mod lexer;
pub mod parser;

pub use ast::Expr;
pub use parser::{CompileError, Segment};

/// A compiled code block (init / frame / beat / point): its statements,
/// each either usable or dropped with the reason.
#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    pub segments: Vec<Segment>,
}

impl Program {
    /// Compile `src` (raw Windows-1252 bytes, as stored in presets).
    pub fn compile(src: &[u8]) -> Self {
        let segments = parser::segments(src)
            .into_iter()
            .map(|(start, end)| Segment {
                start,
                end,
                code: parser::parse_segment(src, start, end)
                    .and_then(|e| functions::check(&e).map(|()| e)),
            })
            .collect();
        Self { segments }
    }

    /// Statements that will run.
    pub fn statements(&self) -> impl Iterator<Item = &Expr> {
        self.segments.iter().filter_map(|s| s.code.as_ref().ok())
    }
}

/// Result of analysing a per-point block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Purity {
    /// No variable is read before written within one point: parallelisable.
    Pure,
    /// These variables carry state from one point to the next.
    Carries(Vec<String>),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bad_statements_are_dropped_individually() {
        let p = Program::compile(b"x = 1; y = nosuch(2); z = sin(1, 2); w = 3 +; v = 4");
        let ok: Vec<_> = p.segments.iter().map(|s| s.code.is_ok()).collect();
        assert_eq!(ok, [true, false, false, false, true]);
        assert!(matches!(
            p.segments[1].code,
            Err(CompileError::UnknownFunction { .. })
        ));
        assert!(matches!(
            p.segments[2].code,
            Err(CompileError::Arity { got: 2, .. })
        ));
        assert_eq!(p.statements().count(), 2);
    }
}
