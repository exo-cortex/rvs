//! Syntax tree. One node per grammar construct; no desugaring yet, so the
//! interpreter (and later the JIT / WGSL emitter) sees what the author wrote.

use rvs_core::types::EelNum;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Plus,
    Neg,
    Not,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    Pow,
    Mod,
    Shl,
    Shr,
    Div,
    Mul,
    Sub,
    Add,
    BitAnd,
    BitOr,
    BitXor,
    Lt,
    Gt,
    Le,
    Ge,
    /// `==`: equal within `NSEEL_CLOSEFACTOR`.
    Eq,
    /// `===`
    EqExact,
    Ne,
    NeExact,
    /// `&&`, short-circuit.
    And,
    /// `||`, short-circuit.
    Or,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Num(EelNum),
    /// Variable, as written (EEL resolves names case-insensitively).
    Var(Box<str>),
    /// `name(args)`; `body` is the `while (cond) (body)` form.
    Call {
        name: Box<str>,
        args: Vec<Expr>,
        body: Option<Box<Expr>>,
    },
    /// `base[index]`: memory at `base + index`; `base[]` has no index.
    Index {
        base: Box<Expr>,
        index: Option<Box<Expr>>,
    },
    Unary(UnaryOp, Box<Expr>),
    Binary(BinaryOp, Box<Expr>, Box<Expr>),
    /// `target = value`, or `target op= value` when `op` is set.
    Assign {
        op: Option<BinaryOp>,
        target: Box<Expr>,
        value: Box<Expr>,
    },
    /// `cond ? then : otherwise`; either branch may be missing.
    IfElse {
        cond: Box<Expr>,
        then: Option<Box<Expr>>,
        otherwise: Option<Box<Expr>>,
    },
    /// `a; b; c` — value of the last.
    Seq(Vec<Expr>),
}

impl Expr {
    /// Visit this node and all children, depth first.
    pub fn walk<'a>(&'a self, f: &mut impl FnMut(&'a Expr)) {
        f(self);
        match self {
            Expr::Num(_) | Expr::Var(_) => {}
            Expr::Call { args, body, .. } => {
                for a in args {
                    a.walk(f);
                }
                if let Some(b) = body {
                    b.walk(f);
                }
            }
            Expr::Index { base, index } => {
                base.walk(f);
                if let Some(i) = index {
                    i.walk(f);
                }
            }
            Expr::Unary(_, e) => e.walk(f),
            Expr::Binary(_, a, b) => {
                a.walk(f);
                b.walk(f);
            }
            Expr::Assign { target, value, .. } => {
                target.walk(f);
                value.walk(f);
            }
            Expr::IfElse {
                cond,
                then,
                otherwise,
            } => {
                cond.walk(f);
                for e in [then, otherwise].into_iter().flatten() {
                    e.walk(f);
                }
            }
            Expr::Seq(es) => {
                for e in es {
                    e.walk(f);
                }
            }
        }
    }
}
