//! Segments and the grammar.
//!
//! **Segments.** EEL1 compat mode compiles each top-level statement (split at
//! `;` outside brackets) on its own and silently drops the ones that fail
//! (`vis_avs/avs/3rdparty/WDL-EEL2/eel2/nseel-compiler.c:4651`, `:4985`). That
//! is why sloppy old presets still run.
//!
//! **Grammar** (`y.tab.c`, rebuilt from the bison tables), loosest first:
//!
//! ```text
//!  expression  = if_else (';' if_else?)*
//!  if_else     = lor ['?' (':' if_else | if_else [':' if_else])]
//!  lor         = cmp   (('&&' | '||') cmp)*        ← && and || share a level
//!  cmp         = andor (('<' '>' '<=' '>=' '==' '===' '!=' '!==') andor)*
//!  andor       = add   (('&' | '|' | '~') add)*    ← ~ is xor
//!  add         = sub   ('+' sub)*                  ← '-' binds tighter than '+'
//!  sub         = mul   ('-' mul)*
//!  mul         = div   ('*' div)*                  ← '/' binds tighter than '*'
//!  div         = mod   ('/' mod)*
//!  mod         = pow   (('%' | '<<' | '>>') pow)*
//!  pow         = unary ('^' unary)*                ← left-associative
//!  unary       = ('+' | '-' | '!') unary | assign
//!  assign      = place ('=' | '+=' | …) if_else | value
//!  value       = NUMBER postfix* | place
//!  place       = IDENT | IDENT '(' args ')' ['(' expression ')'] | '(' expression ')'
//!              | value '[' [expression] ']'
//! ```
//!
//! Order matters for bit-exactness: `a + b - c` is `a + (b - c)` in EEL.

use crate::ast::{BinaryOp, Expr, UnaryOp};
use crate::lexer::{self, Tok, Token};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CompileError {
    #[error("syntax error at byte {at}")]
    Syntax { at: usize },
    #[error("unknown function `{name}`")]
    UnknownFunction { name: String },
    #[error("`{name}` does not take {got} parameter(s)")]
    Arity { name: String, got: usize },
    #[error("`(…)` after a call is only allowed for `while`")]
    PostCode,
    #[error("user-defined functions are not supported yet")]
    FunctionDefinition,
    #[error("assignment to something that is not a variable or memory")]
    NotAssignable,
}

/// One top-level statement of a code block.
#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    /// Byte range in the source, including the trailing `;`.
    pub start: usize,
    pub end: usize,
    /// The statement, or why EEL drops it.
    pub code: Result<Expr, CompileError>,
}

/// Split into top-level statements (`nseel-compiler.c:4651`).
pub fn segments(src: &[u8]) -> Vec<(usize, usize)> {
    // EEL sees a C string: stop at NUL.
    let end = src.iter().position(|&b| b == 0).unwrap_or(src.len());
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < end {
        let (mut parens, mut brackets) = (0usize, 0usize);
        let mut start = None;
        let mut in_comment = false;
        while let Some((s, e)) = lexer::raw_token(src, &mut pos, end, Some(&mut in_comment)) {
            let t = &src[s..e];
            match t[0] {
                b';' if start.is_some() && parens == 0 && brackets == 0 => break,
                b';' => {}
                b'/' if t.len() > 1 && (t[1] == b'/' || t[1] == b'*') => {}
                b => {
                    start.get_or_insert(s);
                    match b {
                        b'(' => parens += 1,
                        b')' => parens = parens.saturating_sub(1),
                        b'[' => brackets += 1,
                        b']' => brackets = brackets.saturating_sub(1),
                        _ => {}
                    }
                }
            }
        }
        match start {
            Some(s) => out.push((s, pos)),
            None => break,
        }
    }
    out
}

/// Parse one segment `src[start..end]`.
pub fn parse_segment(src: &[u8], start: usize, end: usize) -> Result<Expr, CompileError> {
    let toks = lexer::tokens(src, start, end);
    if let Some(first) = toks.first()
        && first.tok == Tok::Ident
        && src[first.start..first.end].eq_ignore_ascii_case(b"function")
    {
        return Err(CompileError::FunctionDefinition);
    }
    let mut p = Parser {
        src,
        toks: &toks,
        i: 0,
        end,
    };
    let e = p.expression()?;
    match p.peek() {
        None => Ok(e),
        Some(t) => Err(CompileError::Syntax { at: t.start }),
    }
}

struct Parser<'a> {
    src: &'a [u8],
    toks: &'a [Token],
    i: usize,
    end: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Token> {
        self.toks.get(self.i)
    }

    fn peek_tok(&self) -> Option<Tok> {
        self.peek().map(|t| t.tok)
    }

    fn at_char(&self, c: u8) -> bool {
        self.peek_tok() == Some(Tok::Char(c))
    }

    fn error(&self) -> CompileError {
        CompileError::Syntax {
            at: self.peek().map_or(self.end, |t| t.start),
        }
    }

    fn expect_char(&mut self, c: u8) -> Result<(), CompileError> {
        if self.at_char(c) {
            self.i += 1;
            Ok(())
        } else {
            Err(self.error())
        }
    }

    fn expression(&mut self) -> Result<Expr, CompileError> {
        let mut items = vec![self.if_else()?];
        while self.at_char(b';') {
            self.i += 1;
            // `expression ';'` may end here; only these tokens can follow it.
            if matches!(self.peek_tok(), None | Some(Tok::Char(b')' | b']' | b','))) {
                break;
            }
            items.push(self.if_else()?);
        }
        Ok(if items.len() == 1 {
            items.swap_remove(0)
        } else {
            Expr::Seq(items)
        })
    }

    fn if_else(&mut self) -> Result<Expr, CompileError> {
        let cond = self.binary_level(0)?;
        if !self.at_char(b'?') {
            return Ok(cond);
        }
        self.i += 1;
        let (then, otherwise) = if self.at_char(b':') {
            self.i += 1;
            (None, Some(self.if_else()?))
        } else {
            let then = self.if_else()?;
            let otherwise = if self.at_char(b':') {
                self.i += 1;
                Some(self.if_else()?)
            } else {
                None
            };
            (Some(then), otherwise)
        };
        Ok(Expr::IfElse {
            cond: Box::new(cond),
            then: then.map(Box::new),
            otherwise: otherwise.map(Box::new),
        })
    }

    /// Left-associative binary levels, loosest (0) to tightest; below the
    /// last level comes `unary`.
    fn binary_level(&mut self, level: usize) -> Result<Expr, CompileError> {
        if level == LEVELS.len() {
            return self.unary();
        }
        let mut lhs = self.binary_level(level + 1)?;
        while let Some(op) = self.peek_tok().and_then(|t| op_at(level, t)) {
            self.i += 1;
            let rhs = self.binary_level(level + 1)?;
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> Result<Expr, CompileError> {
        let op = match self.peek_tok() {
            Some(Tok::Char(b'+')) => UnaryOp::Plus,
            Some(Tok::Char(b'-')) => UnaryOp::Neg,
            Some(Tok::Char(b'!')) => UnaryOp::Not,
            _ => return self.assign(),
        };
        self.i += 1;
        Ok(Expr::Unary(op, Box::new(self.unary()?)))
    }

    fn assign(&mut self) -> Result<Expr, CompileError> {
        let (target, is_place) = self.value()?;
        let op = match self.peek_tok() {
            Some(Tok::Char(b'=')) => None,
            Some(Tok::CompoundAssign(c)) => Some(compound_op(c)),
            _ => return Ok(target),
        };
        if !is_place {
            return Err(self.error());
        }
        self.i += 1;
        Ok(Expr::Assign {
            op,
            target: Box::new(target),
            value: Box::new(self.if_else()?),
        })
    }

    /// A primary with `[…]` postfixes; the flag says whether it can be
    /// assigned to.
    fn value(&mut self) -> Result<(Expr, bool), CompileError> {
        let Some(t) = self.peek().cloned() else {
            return Err(self.error());
        };
        self.i += 1;
        let (mut e, mut is_place) = match t.tok {
            Tok::Num(v) => (Expr::Num(v), false),
            Tok::Ident => {
                let name: Box<str> = String::from_utf8_lossy(&self.src[t.start..t.end]).into();
                if self.at_char(b'(') {
                    (self.call(name)?, true)
                } else {
                    (Expr::Var(name), true)
                }
            }
            Tok::Char(b'(') => {
                let e = self.expression()?;
                self.expect_char(b')')?;
                (e, true)
            }
            _ => {
                self.i -= 1;
                return Err(self.error());
            }
        };
        while self.at_char(b'[') {
            self.i += 1;
            let index = if self.at_char(b']') {
                None
            } else {
                Some(Box::new(self.expression()?))
            };
            self.expect_char(b']')?;
            e = Expr::Index {
                base: Box::new(e),
                index,
            };
            is_place = true;
        }
        Ok((e, is_place))
    }

    fn call(&mut self, name: Box<str>) -> Result<Expr, CompileError> {
        self.expect_char(b'(')?;
        let mut args = Vec::new();
        if !self.at_char(b')') {
            args.push(self.expression()?);
            while self.at_char(b',') {
                self.i += 1;
                args.push(self.expression()?);
            }
        }
        self.expect_char(b')')?;
        // `f(x) (body)`: grammar rule 8, only with exactly one argument.
        let body = if args.len() == 1 && self.at_char(b'(') {
            self.i += 1;
            let b = self.expression()?;
            self.expect_char(b')')?;
            Some(Box::new(b))
        } else {
            None
        };
        Ok(Expr::Call { name, args, body })
    }
}

const LEVELS: [&[(Tok, BinaryOp)]; 9] = [
    &[(Tok::AndAnd, BinaryOp::And), (Tok::OrOr, BinaryOp::Or)],
    &[
        (Tok::Char(b'<'), BinaryOp::Lt),
        (Tok::Char(b'>'), BinaryOp::Gt),
        (Tok::Le, BinaryOp::Le),
        (Tok::Ge, BinaryOp::Ge),
        (Tok::Eq, BinaryOp::Eq),
        (Tok::EqExact, BinaryOp::EqExact),
        (Tok::Ne, BinaryOp::Ne),
        (Tok::NeExact, BinaryOp::NeExact),
    ],
    &[
        (Tok::Char(b'&'), BinaryOp::BitAnd),
        (Tok::Char(b'|'), BinaryOp::BitOr),
        (Tok::Char(b'~'), BinaryOp::BitXor),
    ],
    &[(Tok::Char(b'+'), BinaryOp::Add)],
    &[(Tok::Char(b'-'), BinaryOp::Sub)],
    &[(Tok::Char(b'*'), BinaryOp::Mul)],
    &[(Tok::Char(b'/'), BinaryOp::Div)],
    &[
        (Tok::Char(b'%'), BinaryOp::Mod),
        (Tok::Shl, BinaryOp::Shl),
        (Tok::Shr, BinaryOp::Shr),
    ],
    &[(Tok::Char(b'^'), BinaryOp::Pow)],
];

fn op_at(level: usize, t: Tok) -> Option<BinaryOp> {
    LEVELS[level]
        .iter()
        .find(|(tok, _)| *tok == t)
        .map(|&(_, op)| op)
}

fn compound_op(c: u8) -> BinaryOp {
    match c {
        b'+' => BinaryOp::Add,
        b'-' => BinaryOp::Sub,
        b'%' => BinaryOp::Mod,
        b'|' => BinaryOp::BitOr,
        b'&' => BinaryOp::BitAnd,
        b'~' => BinaryOp::BitXor,
        b'/' => BinaryOp::Div,
        b'*' => BinaryOp::Mul,
        _ => BinaryOp::Pow, // b'^', the only remaining CompoundAssign byte
    }
}

#[cfg(test)]
#[expect(
    clippy::unnecessary_box_returns,
    reason = "helpers build boxed AST children"
)]
mod tests {
    use super::*;
    use BinaryOp::*;

    fn parse(s: &str) -> Result<Expr, CompileError> {
        parse_segment(s.as_bytes(), 0, s.len())
    }
    fn v(n: &str) -> Box<Expr> {
        Box::new(Expr::Var(n.into()))
    }
    fn bin(op: BinaryOp, a: Box<Expr>, b: Box<Expr>) -> Box<Expr> {
        Box::new(Expr::Binary(op, a, b))
    }

    #[test]
    fn eel_precedence_quirks() {
        // '-' tighter than '+', '/' tighter than '*', '^' left-assoc.
        assert_eq!(
            parse("a+b-c").unwrap(),
            *bin(Add, v("a"), bin(Sub, v("b"), v("c")))
        );
        assert_eq!(
            parse("a*b/c").unwrap(),
            *bin(Mul, v("a"), bin(Div, v("b"), v("c")))
        );
        assert_eq!(
            parse("a^b^c").unwrap(),
            *bin(Pow, bin(Pow, v("a"), v("b")), v("c"))
        );
        assert_eq!(
            parse("a||b&&c").unwrap(),
            *bin(And, bin(Or, v("a"), v("b")), v("c"))
        );
    }

    #[test]
    fn assignment_binds_inside_operands() {
        // a + (b = 1 + 2)
        let e = parse("a + b = 1 + 2").unwrap();
        let Expr::Binary(Add, _, rhs) = e else {
            panic!("{e:?}")
        };
        assert!(matches!(*rhs, Expr::Assign { op: None, .. }));
        assert!(parse("3 = x").is_err());
        assert!(parse("(c ? a : b) = 1").is_ok());
        assert!(parse("megabuf(i) += 1; x[2][] = 3").is_ok());
    }

    #[test]
    fn calls_and_ifs() {
        assert!(parse("if(a, b; c, d)").is_ok());
        assert!(parse("while(i < 3) (i += 1)").is_ok());
        assert!(parse("a ? : b").is_ok());
        assert!(parse("a ? b").is_ok());
        assert!(parse("rand()").is_ok());
        assert!(parse("f(a)(b)(c)").is_err());
        assert!(matches!(
            parse("function f(x) (x)"),
            Err(CompileError::FunctionDefinition)
        ));
    }

    #[test]
    fn splits_top_level_statements() {
        let src = b"a=1; // x; y\n b=(c;d); ;; e=[;];/* ; */f";
        let segs: Vec<_> = segments(src).into_iter().map(|(s, e)| &src[s..e]).collect();
        assert_eq!(segs, [&b"a=1;"[..], b"b=(c;d);", b"e=[;];", b"f"]);
    }
}
