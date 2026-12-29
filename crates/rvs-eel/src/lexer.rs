//! Tokens, exactly as WDL-EEL2's minimal lexer in EEL1 compat mode produces
//! them (`vis_avs/avs/3rdparty/WDL-EEL2/eel2/nseel-eval.c`:
//! `nseel_simple_tokenizer`, `nseellex`; `nseel-compiler.c:5733` for values).
//!
//! ```text
//!  word   = [A-Za-z0-9_#$.]+ (or "$~" digits, or "$'c'")   → value, identifier or error
//!  other  = one byte; a few pair up: << >> <= >= && || == === != !== += -= …
//!  space  = ASCII whitespace, // line and /* block */ comments
//! ```
//!
//! Quirks kept on purpose: no exponent notation (`1e5` is an error), `.` is an
//! identifier character (`a.b` is one name), quotes are not strings (compat
//! mode), bytes ≥ 0x80 are never part of a word (C `char` is signed).

use rvs_core::types::EelNum;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tok {
    Num(EelNum),
    Ident,
    Shl,
    Shr,
    Le,
    Ge,
    /// `==` (with tolerance)
    Eq,
    /// `===`
    EqExact,
    /// `!=`
    Ne,
    /// `!==`
    NeExact,
    AndAnd,
    OrOr,
    /// `+=` etc.; the byte is the operator (`b'+'`, `b'~'`, …).
    CompoundAssign(u8),
    /// Any other single byte, including ones the grammar rejects (`#`, `"`,
    /// or the first byte of a malformed word such as `1e5`).
    Char(u8),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub tok: Tok,
    /// Byte range in the source.
    pub start: usize,
    pub end: usize,
}

fn is_space(b: u8) -> bool {
    // C `isspace` in the "C" locale.
    matches!(b, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Raw token boundaries (`nseel_simple_tokenizer`, compat mode). With
/// `comments` set, comments are returned as tokens and `in_comment` carries an
/// unterminated `/*` across calls (only the segment splitter uses this).
pub(crate) fn raw_token(
    src: &[u8],
    pos: &mut usize,
    end: usize,
    comments: Option<&mut bool>,
) -> Option<(usize, usize)> {
    let mut p = *pos;
    if let Some(in_comment) = comments {
        if *in_comment {
            let start = p;
            p = skip_block_comment(src, p, end, in_comment);
            *pos = p;
            return (p > start).then_some((start, p));
        }
        while p < end && is_space(src[p]) {
            p += 1;
        }
        if p >= end {
            *pos = end;
            return None;
        }
        let start = p;
        if src[p] == b'/' && p + 1 < end && (src[p + 1] == b'/' || src[p + 1] == b'*') {
            if src[p + 1] == b'/' {
                while p < end && src[p] != b'\r' && src[p] != b'\n' {
                    p += 1;
                }
            } else {
                *in_comment = true;
                p = skip_block_comment(src, p + 2, end, in_comment);
            }
            *pos = p;
            return Some((start, p));
        }
    } else {
        p = skip_space_and_comments(src, p, end);
    }
    if p >= end {
        *pos = end;
        return None;
    }
    let start = p;
    let b = src[p];
    if b == b'$' && p + 3 < end && src[p + 1] == b'\'' && src[p + 3] == b'\'' {
        p += 4;
    } else if is_word(b)
        || b == b'#'
        || b == b'$'
        || (b == b'.' && p + 1 < end && src[p + 1].is_ascii_digit())
    {
        if b == b'$' && p + 1 < end && src[p + 1] == b'~' {
            p += 1;
        }
        p += 1;
        while p < end && (is_word(src[p]) || src[p] == b'.') {
            p += 1;
        }
    } else {
        p += 1;
    }
    *pos = p;
    Some((start, p))
}

fn skip_block_comment(src: &[u8], mut p: usize, end: usize, in_comment: &mut bool) -> usize {
    while p < end {
        let c = src[p];
        p += 1;
        if c == b'*' && p < end && src[p] == b'/' {
            p += 1;
            *in_comment = false;
            break;
        }
    }
    p
}

/// `nseel_skip_space_and_comments`
fn skip_space_and_comments(src: &[u8], mut p: usize, end: usize) -> usize {
    loop {
        while p < end && is_space(src[p]) {
            p += 1;
        }
        if p + 1 >= end || src[p] != b'/' {
            return p;
        }
        if src[p + 1] == b'/' {
            while p < end && src[p] != b'\r' && src[p] != b'\n' {
                p += 1;
            }
        } else if src[p + 1] == b'*' {
            p += 2;
            while p + 1 < end && (src[p] != b'*' || src[p + 1] != b'/') {
                p += 1;
            }
            p += 2;
            if p >= end {
                return end;
            }
        } else {
            return p;
        }
    }
}

/// Tokenise `src[start..end]`. Like the C lexer, two-byte operators peek one
/// byte past a token even across `end` (into the rest of `src`).
pub fn tokens(src: &[u8], start: usize, end: usize) -> Vec<Token> {
    let mut out = Vec::new();
    let mut pos = start;
    while let Some((s, e)) = raw_token(src, &mut pos, end, None) {
        let (tok, e) = classify(src, s, e);
        pos = e;
        out.push(Token {
            tok,
            start: s,
            end: e,
        });
    }
    out
}

/// `nseellex`: turn raw token bytes into a [`Tok`]; may extend the token by
/// one or two bytes for compound operators. Returns the new end.
fn classify(src: &[u8], s: usize, e: usize) -> (Tok, usize) {
    let t = &src[s..e];
    let first = t[0];
    let next = src.get(e).copied().unwrap_or(0);
    let after = src.get(e + 1).copied().unwrap_or(0);
    let err = (Tok::Char(first), e);

    if (first == b'0' || first == b'$') && t.len() > 1 && (t[1] | 0x20) == b'x' {
        return if t.len() > 2 && t[2..].iter().all(u8::is_ascii_hexdigit) {
            (Tok::Num(strtoul(&t[2..], 16)), e)
        } else {
            err
        };
    }
    if first.is_ascii_alphabetic() || first == b'_' {
        return (Tok::Ident, e);
    }
    if first.is_ascii_digit() || (first == b'.' && t.len() > 1 && t[1].is_ascii_digit()) {
        let mut dots = 0;
        let valid = t.iter().all(|&b| {
            dots += usize::from(b == b'.');
            b.is_ascii_digit() || (b == b'.' && dots == 1)
        });
        if !valid {
            return err;
        }
        return (Tok::Num(atof(t)), e);
    }
    if first == b'$' && t.len() > 1 {
        return dollar(t).map_or(err, |v| (Tok::Num(v), e));
    }
    let two = |tok| (tok, e + 1);
    match (first, next) {
        (b'<', b'<') => two(Tok::Shl),
        (b'<', b'=') => two(Tok::Le),
        (b'>', b'>') => two(Tok::Shr),
        (b'>', b'=') => two(Tok::Ge),
        (b'&', b'&') => two(Tok::AndAnd),
        (b'|', b'|') => two(Tok::OrOr),
        (b'+' | b'-' | b'%' | b'|' | b'&' | b'~' | b'/' | b'*' | b'^', b'=') => {
            two(Tok::CompoundAssign(first))
        }
        (b'!', b'=') if after == b'=' => (Tok::NeExact, e + 2),
        (b'!', b'=') => two(Tok::Ne),
        (b'=', b'=') if after == b'=' => (Tok::EqExact, e + 2),
        (b'=', b'=') => two(Tok::Eq),
        _ => (Tok::Char(first), e),
    }
}

/// `$~N`, `$e`, `$pi`, `$phi`, `$'c'` (`nseel_translate`). The constants
/// are the same doubles as the C literals.
#[expect(clippy::cast_precision_loss, reason = "2^53 - 1 at most, exact")]
fn dollar(t: &[u8]) -> Option<EelNum> {
    if t[1] == b'~' {
        if t.len() == 2 || !t[2..].iter().all(u8::is_ascii_digit) {
            return None;
        }
        let v = strtoul(&t[2..], 10).min(53.0) as u32;
        return Some(((1u64 << v) - 1) as EelNum);
    }
    if t.eq_ignore_ascii_case(b"$e") {
        return Some(std::f64::consts::E);
    }
    if t.eq_ignore_ascii_case(b"$pi") {
        return Some(std::f64::consts::PI);
    }
    if t.eq_ignore_ascii_case(b"$phi") {
        return Some(1.618_033_988_749_895);
    }
    if t.len() == 4 && t[1] == b'\'' && t[3] == b'\'' && t[2] != 0 {
        // `(EEL_F)tmp[2]` with a signed `char`.
        return Some(EelNum::from(t[2].cast_signed()));
    }
    None
}

/// C `strtoul` with a 32-bit `unsigned long` (vis_avs is a 32-bit Windows
/// build): saturates at `u32::MAX`.
#[expect(clippy::cast_precision_loss, reason = "at most u32::MAX, exact")]
fn strtoul(digits: &[u8], radix: u32) -> EelNum {
    let mut v: u64 = 0;
    for &d in digits {
        let Some(n) = char::from(d).to_digit(radix) else {
            break;
        };
        v = (v * u64::from(radix) + u64::from(n)).min(u64::from(u32::MAX) + 1);
    }
    v.min(u64::from(u32::MAX)) as EelNum
}

/// C `atof` on a token of digits with at most one dot.
fn atof(t: &[u8]) -> EelNum {
    // Only ASCII digits and one '.', so this is valid UTF-8 and a valid Rust float.
    std::str::from_utf8(t)
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(s: &str) -> Vec<Tok> {
        tokens(s.as_bytes(), 0, s.len())
            .into_iter()
            .map(|t| t.tok)
            .collect()
    }

    #[test]
    fn numbers_and_constants() {
        assert_eq!(
            toks("1.5 .5 7. 0x1F $x10 $pi $PHI $'A' $~3"),
            vec![
                Tok::Num(1.5),
                Tok::Num(0.5),
                Tok::Num(7.0),
                Tok::Num(31.0),
                Tok::Num(16.0),
                Tok::Num(std::f64::consts::PI),
                Tok::Num(1.618_033_988_749_895),
                Tok::Num(65.0),
                Tok::Num(7.0),
            ]
        );
        // No exponent notation, no double dots, unknown $ names.
        assert_eq!(
            toks("1e5 1.2.3 $foo"),
            vec![Tok::Char(b'1'), Tok::Char(b'1'), Tok::Char(b'$')]
        );
        assert_eq!(toks("0xFFFFFFFFFF"), vec![Tok::Num(4_294_967_295.0)]);
    }

    #[test]
    fn operators_and_comments() {
        assert_eq!(
            toks("a+=b // c\n!==d /* e */ <<= x"),
            vec![
                Tok::Ident,
                Tok::CompoundAssign(b'+'),
                Tok::Ident,
                Tok::NeExact,
                Tok::Ident,
                Tok::Shl,
                Tok::Char(b'='),
                Tok::Ident,
            ]
        );
        assert_eq!(
            toks("a.b \"s\""),
            vec![Tok::Ident, Tok::Char(b'"'), Tok::Ident, Tok::Char(b'"')]
        );
    }
}
