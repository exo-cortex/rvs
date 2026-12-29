//! Callable names and their parameter counts, as resolved at compile time.
//!
//! Sources: special forms in `nseel-compiler.c:1097` and `:1222` (EEL1
//! compat), the built-in table `fnTable1` (`nseel-compiler.c:565`), and the
//! AVS additions in `vis_avs/avs/vis_avs/avs_eelif.cpp:194`. Names compare
//! case-insensitively. `f()` counts as one (empty) parameter.

use crate::ast::Expr;
use crate::parser::CompileError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arity {
    Exactly(usize),
    AtLeast(usize),
}

/// `(name, arity)`. Order follows the sources above.
pub const FUNCTIONS: &[(&str, Arity)] = &[
    // special forms
    ("while", Arity::Exactly(1)),
    ("loop", Arity::Exactly(2)),
    ("assign", Arity::Exactly(2)),
    ("if", Arity::Exactly(3)),
    ("equal", Arity::Exactly(2)),
    ("below", Arity::Exactly(2)),
    ("above", Arity::Exactly(2)),
    ("bnot", Arity::Exactly(1)),
    ("megabuf", Arity::Exactly(1)),
    ("gmegabuf", Arity::Exactly(1)),
    ("pow", Arity::Exactly(2)),
    ("__denormal_likely", Arity::Exactly(1)),
    ("__denormal_unlikely", Arity::Exactly(1)),
    // fnTable1
    ("sin", Arity::Exactly(1)),
    ("cos", Arity::Exactly(1)),
    ("tan", Arity::Exactly(1)),
    ("sqrt", Arity::Exactly(1)),
    ("log", Arity::Exactly(1)),
    ("log10", Arity::Exactly(1)),
    ("asin", Arity::Exactly(1)),
    ("acos", Arity::Exactly(1)),
    ("atan", Arity::Exactly(1)),
    ("atan2", Arity::Exactly(2)),
    ("exp", Arity::Exactly(1)),
    ("abs", Arity::Exactly(1)),
    ("sqr", Arity::Exactly(1)),
    ("min", Arity::Exactly(2)),
    ("max", Arity::Exactly(2)),
    ("sign", Arity::Exactly(1)),
    ("rand", Arity::Exactly(1)),
    ("floor", Arity::Exactly(1)),
    ("ceil", Arity::Exactly(1)),
    ("invsqrt", Arity::Exactly(1)),
    ("__dbg_getstackptr", Arity::Exactly(1)),
    ("sigmoid", Arity::Exactly(2)),
    ("band", Arity::Exactly(2)),
    ("bor", Arity::Exactly(2)),
    ("exec2", Arity::Exactly(2)),
    ("exec3", Arity::Exactly(3)),
    ("freembuf", Arity::Exactly(1)),
    ("memcpy", Arity::Exactly(3)),
    ("memset", Arity::Exactly(3)),
    ("__memtop", Arity::Exactly(1)),
    ("mem_set_values", Arity::AtLeast(2)),
    ("mem_get_values", Arity::AtLeast(2)),
    ("mem_multiply_sum", Arity::Exactly(3)),
    ("mem_insert_shuffle", Arity::Exactly(3)),
    ("stack_push", Arity::Exactly(1)),
    ("stack_pop", Arity::Exactly(1)),
    ("stack_peek", Arity::Exactly(1)),
    ("stack_exch", Arity::Exactly(1)),
    // AVS
    ("getosc", Arity::Exactly(3)),
    ("getspec", Arity::Exactly(3)),
    ("gettime", Arity::Exactly(1)),
    ("getkbmouse", Arity::Exactly(1)),
];

/// Can `e` be assigned to? Variables, memory, and expressions that yield one
/// (`(c ? a : b)`, `(x; y)`, `assign(...)`, `exec2/3(...)`) **(verify)**.
fn is_place(e: &Expr) -> bool {
    match e {
        Expr::Var(_) | Expr::Index { .. } | Expr::Assign { .. } => true,
        Expr::Seq(es) => es.last().is_some_and(is_place),
        Expr::IfElse {
            then: Some(a),
            otherwise: Some(b),
            ..
        } => is_place(a) && is_place(b),
        Expr::Call { name, args, .. } => match name.to_ascii_lowercase().as_str() {
            "megabuf" | "gmegabuf" => true,
            "assign" => args.first().is_some_and(is_place),
            "if" => args.len() == 3 && is_place(&args[1]) && is_place(&args[2]),
            "exec2" | "exec3" => args.last().is_some_and(is_place),
            _ => false,
        },
        _ => false,
    }
}

pub fn lookup(name: &str) -> Option<Arity> {
    FUNCTIONS
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|&(_, a)| a)
}

/// Resolve every call and assignment target in a statement, as the EEL
/// compiler does before emitting code. The first failure drops the whole
/// statement.
pub fn check(expr: &Expr) -> Result<(), CompileError> {
    let mut result = Ok(());
    expr.walk(&mut |e| {
        if result.is_err() {
            return;
        }
        if let Expr::Call { name, args, body } = e {
            let got = args.len().max(1);
            result = match lookup(name) {
                None => Err(CompileError::UnknownFunction {
                    name: name.to_string(),
                }),
                Some(Arity::Exactly(n)) if n != got => Err(CompileError::Arity {
                    name: name.to_string(),
                    got,
                }),
                Some(Arity::AtLeast(n)) if got < n => Err(CompileError::Arity {
                    name: name.to_string(),
                    got,
                }),
                _ if body.is_some() && !name.eq_ignore_ascii_case("while") => {
                    Err(CompileError::PostCode)
                }
                _ => Ok(()),
            };
        }
    });
    // Assignment targets second, so unknown functions are reported as such.
    if result.is_ok() {
        expr.walk(&mut |e| {
            if let Expr::Assign { target, .. } = e
                && !is_place(target)
            {
                result = Err(CompileError::NotAssignable);
            }
        });
    }
    result
}
