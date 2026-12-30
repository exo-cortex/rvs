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
pub mod avstrans;
pub mod functions;
mod interp;
pub mod lexer;
pub mod ops;
pub mod parser;
mod vm;

pub use ast::Expr;
pub use parser::{CompileError, Segment};
pub use vm::{Code, VarId, Vm};

use rvs_core::audio::LegacyVisData;
use rvs_core::types::EelNum;

/// What the AVS functions read from the outside world
/// (`vis_avs/avs/vis_avs/avs_eelif.cpp`).
pub trait Host {
    /// Audio for `getosc` / `getspec`.
    fn visdata(&self) -> &LegacyVisData;
    /// Milliseconds since the preset started, for `gettime(x)` = now − x.
    fn time_ms(&self) -> EelNum;
    /// `getkbmouse(which)` with `which` already rounded: 1/2 = mouse x/y in
    /// −1..1, 3/4/5 = buttons, other = key state.
    fn kbmouse(&mut self, which: i32) -> EelNum {
        let _ = which;
        0.0
    }
}

/// Silence, time 0, no input. For tests and tools.
#[derive(Debug, Default)]
pub struct NoHost(LegacyVisData);

impl Host for NoHost {
    fn visdata(&self) -> &LegacyVisData {
        &self.0
    }
    fn time_ms(&self) -> EelNum {
        0.0
    }
}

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

    use rvs_core::frame::Globals;

    /// Run `src` in a fresh VM and return the named variables.
    fn run(src: &str, vars: &[&str]) -> Vec<EelNum> {
        let mut vm = Vm::new();
        let code = vm.compile(src.as_bytes());
        vm.run(&code, &mut Globals::default(), &mut NoHost::default());
        vars.iter()
            .map(|v| {
                let id = vm.var(v);
                vm.get(id)
            })
            .collect()
    }

    #[test]
    fn eel_quirks_at_runtime() {
        // a + (b = 1 + 2); '-' before '+': 1 + (2 - 3)
        assert_eq!(
            run("a = 1; r = a + b = 1 + 2; s = 1 + 2 - 3", &["b", "r", "s"]),
            [3.0, 4.0, 0.0]
        );
        // Stores flush inf/NaN to 0; plain values do not.
        assert_eq!(
            run("x = 1/0; y = 5; y /= 0; z = (1/0 > 0)", &["x", "y", "z"]),
            [0.0, 0.0, 1.0]
        );
        // Case-insensitive names; `(c ? a : b) = v` assigns to the branch.
        assert_eq!(
            run("Foo = 2; c = 0; (c ? p : q) = 7", &["foo", "p", "q"]),
            [2.0, 0.0, 7.0]
        );
    }

    #[test]
    fn control_flow() {
        assert_eq!(
            run("loop(3.9, n += 1); loop(-1, m = 1)", &["n", "m"]),
            [3.0, 0.0]
        );
        assert_eq!(
            run(
                "while (i < 3) (i += 1); j = 0; while(j += 1; j < 5)",
                &["i", "j"]
            ),
            [3.0, 5.0]
        );
        // Short-circuit: the right side never runs.
        assert_eq!(
            run(
                "t = 0 && (u = 1); v = if(1, 2, w = 3)",
                &["t", "u", "v", "w"]
            ),
            [0.0, 0.0, 2.0, 0.0]
        );
    }

    #[test]
    fn memory_and_globals() {
        // b[2] is megabuf(b + 2) = megabuf(10): 4 + 1, read twice.
        assert_eq!(
            run(
                "megabuf(10) = 4; b = 8; b[2] += 1; r = megabuf(10) + x[10]",
                &["r"]
            ),
            [10.0]
        );
        let mut globals = Globals::default();
        let mut host = NoHost::default();
        let (mut a, mut b) = (Vm::new(), Vm::new());
        let ca = a.compile(b"reg05 = 3; gmem[7] = 2; megabuf(1) = 9; r = rand(100)");
        let cb = b.compile(b"x = REG05 + gmegabuf(7) + megabuf(1)");
        a.run(&ca, &mut globals, &mut host);
        b.run(&cb, &mut globals, &mut host);
        let (x, r) = (b.var("x"), a.var("r"));
        assert_eq!(b.get(x), 5.0, "regs and gmem are shared, megabuf is not");
        assert_eq!(
            a.get(r),
            f64::from(978_073_627u32 % 100),
            "first MT19937 output"
        );
        // Code from another VM is ignored.
        b.run(&ca, &mut globals, &mut host);
        assert_eq!(b.get(x), 5.0);
    }

    #[test]
    fn non_places_are_rejected() {
        let p = Program::compile(b"(1 + 2) = 3; sin(x) = 1; exec2(a, b) = 1; if(c, a, b) = 2");
        let ok: Vec<_> = p.segments.iter().map(|s| s.code.is_ok()).collect();
        assert_eq!(ok, [false, false, true, true]);
    }
}
