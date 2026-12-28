//! The reference interpreter: AST → [`Node`] (names resolved to slots,
//! special forms made explicit) → recursive evaluation.
//!
//! Evaluation order: operands left to right; for assignments the value
//! first, then the target (so `x += f()` reads `x` after `f()`, as the x87
//! code does).

use rvs_core::frame::Globals;
use rvs_core::memory::{BLOCK_LEN, MEGABUF_BLOCKS, PagedMemory};
use rvs_core::types::EelNum;

use crate::Host;
use crate::ast::{BinaryOp, Expr, UnaryOp};
use crate::ops::{self, truthy};

/// `NSEEL_LOOPFUNC_SUPPORT_MAXLEN`: cap for `loop` counts and `while` iterations.
pub(crate) const LOOP_MAX: i32 = 1_048_576;
/// `NSEEL_STACK_SIZE`
const STACK_MAX: usize = 4096;
#[expect(clippy::cast_possible_wrap, reason = "8 M fits")]
const MEGABUF_LEN: i64 = (MEGABUF_BLOCKS * BLOCK_LEN) as i64;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Node {
    Const(EelNum),
    Var(u32),
    Reg(u8),
    Mem(Box<Node>),
    GMem(Box<Node>),
    Neg(Box<Node>),
    Not(Box<Node>),
    Bin(BinaryOp, Box<Node>, Box<Node>),
    Assign(Option<BinaryOp>, Box<Node>, Box<Node>),
    If(Box<Node>, Option<Box<Node>>, Option<Box<Node>>),
    Seq(Vec<Node>),
    Loop(Box<Node>, Box<Node>),
    While(Box<Node>),
    Call(Builtin, Vec<Node>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Builtin {
    Sin,
    Cos,
    Tan,
    Sqrt,
    Log,
    Log10,
    Asin,
    Acos,
    Atan,
    Atan2,
    Exp,
    Abs,
    Sqr,
    Min,
    Max,
    Sign,
    Rand,
    Floor,
    Ceil,
    Invsqrt,
    Sigmoid,
    Band,
    Bor,
    Freembuf,
    Memcpy,
    Memset,
    Memtop,
    StackPush,
    StackPop,
    StackPeek,
    StackExch,
    /// `mem_set_values`, `mem_get_values`, `mem_multiply_sum`,
    /// `mem_insert_shuffle`, `__dbg_getstackptr`: unused in the corpus,
    /// evaluate their arguments and return 0 for now.
    Unimplemented,
    Getosc,
    Getspec,
    Gettime,
    Getkbmouse,
}

/// Resolve names. `slot` interns a (lower-cased) variable name.
pub(crate) fn lower(e: &Expr, slot: &mut impl FnMut(&str) -> u32) -> Node {
    let mut go = |e: &Expr| lower(e, slot);
    match e {
        Expr::Num(v) => Node::Const(*v),
        Expr::Var(name) => match reg_index(name) {
            Some(r) => Node::Reg(r),
            None => Node::Var(slot(&name.to_ascii_lowercase())),
        },
        Expr::Index { base, index } => {
            let index = index.as_deref().map(&mut go);
            if matches!(&**base, Expr::Var(n) if n.eq_ignore_ascii_case("gmem")) {
                Node::GMem(Box::new(index.unwrap_or(Node::Const(0.0))))
            } else {
                let base = go(base);
                let addr = match index {
                    Some(i) => Node::Bin(BinaryOp::Add, Box::new(base), Box::new(i)),
                    None => base,
                };
                Node::Mem(Box::new(addr))
            }
        }
        Expr::Unary(UnaryOp::Plus, e) => go(e),
        Expr::Unary(UnaryOp::Neg, e) => Node::Neg(Box::new(go(e))),
        Expr::Unary(UnaryOp::Not, e) => Node::Not(Box::new(go(e))),
        Expr::Binary(op, a, b) => Node::Bin(*op, Box::new(go(a)), Box::new(go(b))),
        Expr::Assign { op, target, value } => {
            Node::Assign(*op, Box::new(go(target)), Box::new(go(value)))
        }
        Expr::IfElse {
            cond,
            then,
            otherwise,
        } => Node::If(
            Box::new(go(cond)),
            then.as_deref().map(|e| Box::new(go(e))),
            otherwise.as_deref().map(|e| Box::new(go(e))),
        ),
        Expr::Seq(es) => Node::Seq(es.iter().map(go).collect()),
        Expr::Call { name, args, body } => lower_call(name, args, body.as_deref(), slot),
    }
}

/// `reg00`..`reg99`, any case (`get_global_var`, `nseel-compiler.c:5538`).
fn reg_index(name: &str) -> Option<u8> {
    let b = name.as_bytes();
    (b.len() == 5
        && b[..3].eq_ignore_ascii_case(b"reg")
        && b[3].is_ascii_digit()
        && b[4].is_ascii_digit())
    .then(|| (b[3] - b'0') * 10 + (b[4] - b'0'))
}

fn lower_call(
    name: &str,
    args: &[Expr],
    body: Option<&Expr>,
    slot: &mut impl FnMut(&str) -> u32,
) -> Node {
    let mut a: Vec<Node> = args.iter().map(|e| lower(e, slot)).collect();
    if a.is_empty() {
        a.push(Node::Const(0.0)); // `f()` passes one empty parameter
    }
    let mut take = || {
        Box::new(if a.is_empty() {
            Node::Const(0.0)
        } else {
            a.remove(0)
        })
    };
    let name = name.to_ascii_lowercase();
    let builtin = match name.as_str() {
        "if" => return Node::If(take(), Some(take()), Some(take())),
        "while" => {
            let cond = take();
            return Node::While(match body {
                // while (cond) (body) → while (cond ? (body; 1) : 0)
                Some(b) => Box::new(Node::If(
                    cond,
                    Some(Box::new(Node::Seq(vec![lower(b, slot), Node::Const(1.0)]))),
                    None,
                )),
                None => cond,
            });
        }
        "loop" => return Node::Loop(take(), take()),
        "assign" => return Node::Assign(None, take(), take()),
        "equal" => return Node::Bin(BinaryOp::Eq, take(), take()),
        "below" => return Node::Bin(BinaryOp::Lt, take(), take()),
        "above" => return Node::Bin(BinaryOp::Gt, take(), take()),
        "pow" => return Node::Bin(BinaryOp::Pow, take(), take()),
        "bnot" => return Node::Not(take()),
        "megabuf" => return Node::Mem(take()),
        "gmegabuf" => return Node::GMem(take()),
        "exec2" | "exec3" => return Node::Seq(a),
        "__denormal_likely" | "__denormal_unlikely" => return *take(),
        "sin" => Builtin::Sin,
        "cos" => Builtin::Cos,
        "tan" => Builtin::Tan,
        "sqrt" => Builtin::Sqrt,
        "log" => Builtin::Log,
        "log10" => Builtin::Log10,
        "asin" => Builtin::Asin,
        "acos" => Builtin::Acos,
        "atan" => Builtin::Atan,
        "atan2" => Builtin::Atan2,
        "exp" => Builtin::Exp,
        "abs" => Builtin::Abs,
        "sqr" => Builtin::Sqr,
        "min" => Builtin::Min,
        "max" => Builtin::Max,
        "sign" => Builtin::Sign,
        "rand" => Builtin::Rand,
        "floor" => Builtin::Floor,
        "ceil" => Builtin::Ceil,
        "invsqrt" => Builtin::Invsqrt,
        "sigmoid" => Builtin::Sigmoid,
        "band" => Builtin::Band,
        "bor" => Builtin::Bor,
        "freembuf" => Builtin::Freembuf,
        "memcpy" => Builtin::Memcpy,
        "memset" => Builtin::Memset,
        "__memtop" => Builtin::Memtop,
        "stack_push" => Builtin::StackPush,
        "stack_pop" => Builtin::StackPop,
        "stack_peek" => Builtin::StackPeek,
        "stack_exch" => Builtin::StackExch,
        "getosc" => Builtin::Getosc,
        "getspec" => Builtin::Getspec,
        "gettime" => Builtin::Gettime,
        "getkbmouse" => Builtin::Getkbmouse,
        _ => Builtin::Unimplemented,
    };
    Node::Call(builtin, a)
}

/// A storage location an expression can denote.
#[derive(Debug, Clone, Copy)]
enum Loc {
    Var(u32),
    Reg(u8),
    Mem(u32),
    GMem(u32),
    /// Not a place (rejected at compile time; kept so evaluation never panics).
    Scratch,
}

pub(crate) struct Exec<'a> {
    pub vars: &'a mut [EelNum],
    pub megabuf: &'a mut PagedMemory,
    pub stack: &'a mut Vec<EelNum>,
    pub globals: &'a mut Globals,
    pub host: &'a mut dyn Host,
}

impl Exec<'_> {
    pub(crate) fn eval(&mut self, n: &Node) -> EelNum {
        match n {
            Node::Const(v) => *v,
            Node::Var(_) | Node::Reg(_) | Node::Mem(_) | Node::GMem(_) | Node::Assign(..) => {
                let loc = self.place(n);
                self.load(loc)
            }
            Node::Neg(e) => -self.eval(e),
            Node::Not(e) => ops::from_bool(!truthy(self.eval(e))),
            Node::Bin(BinaryOp::And, a, b) => {
                ops::from_bool(truthy(self.eval(a)) && truthy(self.eval(b)))
            }
            Node::Bin(BinaryOp::Or, a, b) => {
                ops::from_bool(truthy(self.eval(a)) || truthy(self.eval(b)))
            }
            Node::Bin(op, a, b) => {
                let a = self.eval(a);
                let b = self.eval(b);
                binary(*op, a, b)
            }
            Node::If(c, a, b) => {
                let branch = if truthy(self.eval(c)) { a } else { b };
                branch.as_deref().map_or(0.0, |e| self.eval(e))
            }
            Node::Seq(es) => es.iter().fold(0.0, |_, e| self.eval(e)),
            Node::Loop(count, body) => {
                let n = ops::trunc_i32(self.eval(count)).min(LOOP_MAX);
                for _ in 0..n.max(0) {
                    self.eval(body);
                }
                0.0
            }
            Node::While(body) => {
                for _ in 0..LOOP_MAX {
                    if !truthy(self.eval(body)) {
                        break;
                    }
                }
                0.0
            }
            Node::Call(f, args) => self.call(*f, args),
        }
    }

    fn place(&mut self, n: &Node) -> Loc {
        match n {
            Node::Var(i) => Loc::Var(*i),
            Node::Reg(r) => Loc::Reg(*r),
            Node::Mem(e) => Loc::Mem(ops::mem_index(self.eval(e))),
            Node::GMem(e) => Loc::GMem(ops::mem_index(self.eval(e))),
            Node::If(c, a, b) => {
                let branch = if truthy(self.eval(c)) { a } else { b };
                branch.as_deref().map_or(Loc::Scratch, |e| self.place(e))
            }
            Node::Seq(es) => match es.split_last() {
                Some((last, init)) => {
                    for e in init {
                        self.eval(e);
                    }
                    self.place(last)
                }
                None => Loc::Scratch,
            },
            Node::Assign(op, target, value) => {
                let v = self.eval(value);
                let loc = self.place(target);
                let new = match op {
                    None => v,
                    Some(op) => binary(*op, self.load(loc), v),
                };
                self.store(loc, ops::flush(new));
                loc
            }
            _ => {
                self.eval(n);
                Loc::Scratch
            }
        }
    }

    fn load(&self, loc: Loc) -> EelNum {
        match loc {
            Loc::Var(i) => self.vars[i as usize],
            Loc::Reg(r) => self.globals.reg[r as usize],
            Loc::Mem(i) => self.megabuf.get(i),
            Loc::GMem(i) => self.globals.gmegabuf.get(i),
            Loc::Scratch => 0.0,
        }
    }

    fn store(&mut self, loc: Loc, v: EelNum) {
        match loc {
            Loc::Var(i) => self.vars[i as usize] = v,
            Loc::Reg(r) => self.globals.reg[r as usize] = v,
            Loc::Mem(i) => *self.megabuf.slot(i) = v,
            Loc::GMem(i) => *self.globals.gmegabuf.slot(i) = v,
            Loc::Scratch => {}
        }
    }

    #[expect(
        clippy::many_single_char_names,
        reason = "x, y, z are the C parameters"
    )]
    fn call(&mut self, f: Builtin, args: &[Node]) -> EelNum {
        // Stack functions take places; everything else takes values.
        match f {
            Builtin::StackPop | Builtin::StackExch => {
                let loc = self.place(&args[0]);
                let top = self.stack.pop().unwrap_or(0.0);
                if f == Builtin::StackExch {
                    let old = self.load(loc);
                    self.stack.push(old);
                }
                self.store(loc, top);
                return top;
            }
            _ => {}
        }
        let mut v = [0.0; 3];
        for (slot, a) in v.iter_mut().zip(args) {
            *slot = self.eval(a);
        }
        for a in args.iter().skip(3) {
            self.eval(a);
        }
        let [x, y, z] = v;
        match f {
            Builtin::Sin => libm::sin(x),
            Builtin::Cos => libm::cos(x),
            Builtin::Tan => libm::tan(x),
            Builtin::Sqrt => libm::sqrt(x.abs()), // `fabs; fsqrt`
            Builtin::Log => libm::log(x),
            Builtin::Log10 => libm::log10(x),
            Builtin::Asin => libm::asin(x),
            Builtin::Acos => libm::acos(x),
            Builtin::Atan => libm::atan(x),
            Builtin::Atan2 => libm::atan2(x, y),
            Builtin::Exp => libm::exp(x),
            Builtin::Abs => x.abs(),
            Builtin::Sqr => x * x,
            // nseel_asm_min/max: first operand wins when `x < y` (or NaN) **(verify order)**.
            Builtin::Min => {
                if ops::ge(x, y) {
                    y
                } else {
                    x
                }
            }
            Builtin::Max => {
                if ops::ge(x, y) {
                    x
                } else {
                    y
                }
            }
            Builtin::Sign => ops::sign(x),
            Builtin::Rand => ops::rand(x, self.globals.eel_rng.next_u32()),
            Builtin::Floor => libm::floor(x),
            Builtin::Ceil => libm::ceil(x),
            Builtin::Invsqrt => ops::invsqrt(x),
            Builtin::Sigmoid => ops::sigmoid(x, y),
            Builtin::Band => ops::band(x, y),
            Builtin::Bor => ops::bor(x, y),
            Builtin::Freembuf => x,
            Builtin::Memset => {
                self.memset(x, y, z);
                x
            }
            Builtin::Memcpy => {
                self.memcpy(x, y, z);
                x
            }
            #[expect(clippy::cast_precision_loss, reason = "8 M, exact")]
            Builtin::Memtop => (MEGABUF_BLOCKS * BLOCK_LEN) as EelNum,
            Builtin::StackPush => {
                if self.stack.len() < STACK_MAX {
                    self.stack.push(x);
                }
                x
            }
            Builtin::StackPeek => {
                let depth = ops::trunc_i32(x).max(0) as usize;
                self.stack.iter().rev().nth(depth).copied().unwrap_or(0.0)
            }
            Builtin::Getosc => ops::getosc(self.host.visdata(), x, y, z),
            Builtin::Getspec => ops::getspec(self.host.visdata(), x, y, z),
            Builtin::Gettime => self.host.time_ms() / 1000.0 - x,
            Builtin::Getkbmouse => self.host.kbmouse(ops::trunc_i32(x + 0.5)),
            Builtin::StackPop | Builtin::StackExch | Builtin::Unimplemented => 0.0,
        }
    }

    /// `__NSEEL_RAM_MemSet` (`nseel-ram.c:393`): offsets via `(int)(x + 0.0001)`.
    fn memset(&mut self, dest: EelNum, value: EelNum, len: EelNum) {
        let (offs, len) = clip(ops::trunc_i32(dest + 0.0001), ops::trunc_i32(len + 0.0001));
        for i in offs..offs + len {
            *self.megabuf.slot(i) = value;
        }
    }

    /// `__NSEEL_RAM_MemCpy` (`nseel-ram.c:309`): overlapping ranges behave like memmove.
    fn memcpy(&mut self, dest: EelNum, src: EelNum, len: EelNum) {
        let mut d = i64::from(ops::trunc_i32(dest + 0.0001));
        let mut s = i64::from(ops::trunc_i32(src + 0.0001));
        let mut n = i64::from(ops::trunc_i32(len + 0.0001));
        let size = MEGABUF_LEN;
        if s < 0 {
            n += s;
            d -= s;
            s = 0;
        }
        if d < 0 {
            n += d;
            s -= d;
            d = 0;
        }
        n = n.min(size - s).min(size - d);
        if s == d || n < 1 {
            return;
        }
        let copy: Vec<EelNum> = (s..s + n).map(|i| self.megabuf.get(i as u32)).collect();
        for (i, v) in (d..d + n).zip(copy) {
            *self.megabuf.slot(i as u32) = v;
        }
    }
}

/// Clip `[offs, offs+len)` to the megabuf like `__NSEEL_RAM_MemSet`.
fn clip(offs: i32, len: i32) -> (u32, u32) {
    let size = MEGABUF_LEN;
    let (mut o, mut l) = (i64::from(offs), i64::from(len));
    if o < 0 {
        l += o;
        o = 0;
    }
    if o >= size || l < 1 {
        return (0, 0);
    }
    l = l.min(size - o);
    (o as u32, l as u32)
}

fn binary(op: BinaryOp, a: EelNum, b: EelNum) -> EelNum {
    use ops::{eq, from_bool, ge, gt};
    match op {
        BinaryOp::Add => a + b,
        BinaryOp::Sub => a - b,
        BinaryOp::Mul => a * b,
        BinaryOp::Div => a / b,
        BinaryOp::Pow => libm::pow(a, b),
        BinaryOp::Mod => ops::modulo(a, b),
        BinaryOp::Shl => ops::shl(a, b),
        BinaryOp::Shr => ops::shr(a, b),
        BinaryOp::BitAnd => ops::bitwise(a, b, |x, y| x & y),
        BinaryOp::BitOr => ops::bitwise(a, b, |x, y| x | y),
        BinaryOp::BitXor => ops::bitwise(a, b, |x, y| x ^ y),
        BinaryOp::Lt => from_bool(gt(b, a)),
        BinaryOp::Gt => from_bool(gt(a, b)),
        BinaryOp::Le => from_bool(ge(b, a)),
        BinaryOp::Ge => from_bool(ge(a, b)),
        BinaryOp::Eq => from_bool(eq(a, b)),
        BinaryOp::Ne => from_bool(!eq(a, b)),
        #[expect(clippy::float_cmp, reason = "=== is exact by definition")]
        BinaryOp::EqExact => from_bool(a == b),
        #[expect(clippy::float_cmp, reason = "!== is exact by definition")]
        BinaryOp::NeExact => from_bool(a != b),
        // Short-circuit forms are handled in `eval`; reached only via `&&=`-like misuse.
        BinaryOp::And => from_bool(truthy(a) && truthy(b)),
        BinaryOp::Or => from_bool(truthy(a) || truthy(b)),
    }
}
