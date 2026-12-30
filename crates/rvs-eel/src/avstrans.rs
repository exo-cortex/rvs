//! AVS Trans Automation (APE "Misc: AVSTrans Automation"): a source-to-source
//! preprocessor run on every EEL block of a preset before compiling.
//!
//! Reference: vis_avs `e_eeltrans_translate.cpp` (`dev`), ported literally
//! on Windows-1252 bytes (all its index arithmetic is byte-based):
//!
//! ```text
//! prefix (the code of all AVS Trans effects) + "\r\n" + block
//!  ─► comments: `//` and `/* */` removed; `//$avstrans_…=…` settings read
//!  ─► `#define NAME body`, `#define f(a,b) body` (C style), `#include file`
//!  ─► replacements (case-insensitive text, case-sensitive, C-style macros)
//!  ─► statements split at top-level `;` and re-emitted per mode:
//!       linear (default): `stmt;\r\n` each
//!       assign / exec / plus: rewritten into `assign()`, `exec2/3()`, `+`
//! ```
//!
//! A block starting with `//$notrans` is left alone (checked by the caller).

const PLACEHOLDER: &[u8] = b"cahghagahS8Jee4";
const NL: &[u8] = b"\r\n";
const VAR_PATTERN: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_.";

/// How statements are re-emitted (`//$avstrans_mode=`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Linear,
    Assign,
    Exec,
    Plus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReplaceMode {
    CaseSensitive,
    CaseInsensitive,
    CStyle,
}

#[derive(Debug, Clone)]
struct Replacement {
    from: Vec<u8>,
    to: Vec<u8>,
    mode: ReplaceMode,
}

fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if from > hay.len() {
        return None;
    }
    if needle.is_empty() {
        return Some(from);
    }
    hay[from..]
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|p| p + from)
}

fn rfind(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.len() > hay.len() {
        return None;
    }
    (0..=hay.len() - needle.len())
        .rev()
        .find(|&i| &hay[i..i + needle.len()] == needle)
}

fn lower(s: &[u8]) -> Vec<u8> {
    s.to_ascii_lowercase()
}

fn is_var(b: u8) -> bool {
    VAR_PATTERN.contains(&b)
}

/// `std::string::substr(pos, len)`, clamped like C++ (no throw for pos ≤ size).
fn substr(s: &[u8], pos: usize, len: usize) -> Vec<u8> {
    let pos = pos.min(s.len());
    s[pos..pos.saturating_add(len).min(s.len())].to_vec()
}

fn split(input: &[u8], delim: &[u8], limit: i32) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut last = 0;
    let mut pos = find(input, delim, 0);
    let mut i = 1;
    while let Some(p) = pos {
        if limit > 0 && i >= limit {
            break;
        }
        out.push(input[last..p].to_vec());
        last = p + delim.len();
        pos = find(input, delim, last);
        i += 1;
    }
    if limit != 0 {
        out.push(input[last..].to_vec());
    }
    out
}

/// `spec_trim`: spaces, CR and LF at both ends (not tabs).
fn trim(s: &mut Vec<u8>) {
    let keep = |b: &u8| !matches!(b, b' ' | b'\r' | b'\n');
    match s.iter().position(keep) {
        None => s.clear(),
        Some(start) => {
            let end = s.iter().rposition(keep).unwrap_or(start);
            *s = s[start..=end].to_vec();
        }
    }
}

fn replace_all(input: &mut Vec<u8>, from: &[u8], to: &[u8]) {
    if from.is_empty() {
        return;
    }
    let mut pos = find(input, from, 0);
    while let Some(p) = pos {
        input.splice(p..p + from.len(), to.iter().copied());
        pos = find(input, from, p + to.len());
    }
}

fn replace_all_insensitive(input: &mut Vec<u8>, from: &[u8], to: &[u8]) {
    let from = lower(from);
    if from.is_empty() {
        return;
    }
    let mut tmp = lower(input);
    let mut pos = find(&tmp, &from, 0);
    while let Some(p) = pos {
        input.splice(p..p + from.len(), to.iter().copied());
        tmp.splice(p..p + from.len(), to.iter().copied());
        pos = find(&tmp, &from, p + to.len());
    }
}

/// Index of the `)` closing the first `(`.
fn parse_bracket(input: &[u8]) -> Option<usize> {
    let mut depth = 0i32;
    for (i, &b) in input.iter().enumerate() {
        match b {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn make_execs(v: &mut Vec<Vec<u8>>) {
    let mut i = 0;
    while i + 2 < v.len() {
        let joined = [
            b"exec3(".as_slice(),
            &v[i],
            b",",
            &v[i + 1],
            b",",
            &v[i + 2],
            b")",
        ]
        .concat();
        v[i] = joined;
        v.drain(i + 1..i + 3);
        i += 1;
    }
    if v.len() - i == 2 {
        v[i] = [b"exec2(".as_slice(), &v[i], b",", &v[i + 1], b")"].concat();
        v.remove(i + 1);
    }
}

fn join(v: &[Vec<u8>], delim: &[u8]) -> Vec<u8> {
    v.join(delim)
}

/// The original's bracket-error marker.
fn bracket_error(input: &[u8], count: &[u8]) -> Vec<u8> {
    let mut s = input.to_vec();
    replace_all(&mut s, b"=", b"dummyequaldummy");
    replace_all(&mut s, b";", b"dummysemicolondummy");
    replace_all(&mut s, b"(", b"[");
    replace_all(&mut s, b")", b"]");
    [b"BRACKETS[".as_slice(), count, b"]->", &s, b"<-BRACKETS"].concat()
}

impl Replacement {
    /// `Replacement::c_style_replace`.
    fn c_style(&self, input: &mut Vec<u8>) {
        let Some(r) = self.from.iter().position(|&b| b == b'(') else {
            return;
        };
        let name = self.from[..r].to_vec();
        let inner = substr(&self.from, r + 1, self.from.len().saturating_sub(r + 2));
        let mut params = split(&inner, b",", -1);
        for p in &mut params {
            trim(p);
        }
        let to = &self.to;
        let (mut parts, mut tokens) = (Vec::<Vec<u8>>::new(), Vec::<usize>::new());
        let (mut this_alpha, mut last_part) = (false, 0usize);
        let mut j = 0;
        while j < to.len() {
            let last_alpha = this_alpha;
            this_alpha = is_var(to[j]);
            if this_alpha && !last_alpha {
                for (i, p) in params.iter().enumerate() {
                    let after = to.get(j + p.len()).copied().unwrap_or(0);
                    if to[j..].starts_with(p) && !is_var(after) {
                        let mut tmp = to[last_part..j].to_vec();
                        let mut tmp2 = tmp.clone();
                        trim(&mut tmp2);
                        if !parts.is_empty() && tmp2.starts_with(b"##") {
                            let r = find(&tmp, b"##", 0).unwrap_or(0);
                            tmp = tmp[r + 2..].to_vec();
                            trim(&mut tmp);
                        }
                        if tmp2.len() > 2 && tmp2.ends_with(b"##") {
                            let r = rfind(&tmp, b"##").unwrap_or(tmp.len());
                            tmp.truncate(r);
                            trim(&mut tmp);
                        }
                        parts.push(tmp);
                        tokens.push(i);
                        last_part = j + p.len();
                        break;
                    }
                }
            }
            j += 1;
        }
        let mut rest = to[last_part.min(to.len())..].to_vec();
        if !parts.is_empty() {
            let mut t = rest.clone();
            trim(&mut t);
            if t.starts_with(b"##") {
                let r = find(&rest, b"##", 0).unwrap_or(0);
                rest = rest[r + 2..].to_vec();
                trim(&mut rest);
            }
        }
        let call = [name.as_slice(), b"("].concat();
        let mut out = Vec::new();
        let mut rem = std::mem::take(input);
        let mut r = find(&rem, &call, 0);
        while let Some(p) = r {
            out.extend_from_slice(&rem[..p]);
            let mid = rem[p..].to_vec();
            let Some(r2) = parse_bracket(&mid) else {
                out.extend_from_slice(&mid);
                rem.clear();
                break;
            };
            let last = mid[r2 + 1..].to_vec();
            let mid = mid[..=r2].to_vec();
            let args = &mid[name.len() + 1..r2];
            let (mut given, mut depth, mut comma) = (Vec::new(), 0i32, 0usize);
            for (k, &b) in args.iter().enumerate() {
                match b {
                    b'(' => depth += 1,
                    b')' => depth -= 1,
                    b',' if depth == 0 => {
                        given.push(args[comma..k].to_vec());
                        comma = k + 1;
                    }
                    _ => {}
                }
            }
            given.push(args[comma..].to_vec());
            if given.len() == params.len() {
                for (part, &t) in parts.iter().zip(&tokens) {
                    out.extend_from_slice(part);
                    out.extend_from_slice(&given[t]);
                }
                out.extend_from_slice(&rest);
            } else {
                out.extend_from_slice(&mid);
            }
            rem = last;
            r = find(&rem, &call, 0);
        }
        out.extend_from_slice(&rem);
        *input = out;
    }
}

/// The translator state for one block.
struct Translator<'a> {
    mode: Mode,
    trans_first: bool,
    replacements: Vec<Replacement>,
    include: &'a dyn Fn(&[u8]) -> Option<Vec<u8>>,
}

impl std::fmt::Debug for Translator<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Translator")
            .field("mode", &self.mode)
            .field("replacements", &self.replacements)
            .finish_non_exhaustive()
    }
}

impl Translator<'_> {
    fn do_replacements(&self, input: &mut Vec<u8>) {
        for r in &self.replacements {
            match r.mode {
                ReplaceMode::CaseSensitive => replace_all(input, &r.from, &r.to),
                ReplaceMode::CaseInsensitive => replace_all_insensitive(input, &r.from, &r.to),
                ReplaceMode::CStyle => r.c_style(input),
            }
        }
    }

    fn command_split(input: &[u8]) -> Vec<Vec<u8>> {
        let input = [input, b";"].concat();
        let (mut out, mut last, mut depth) = (Vec::new(), 0usize, 0i32);
        for (i, &b) in input.iter().enumerate() {
            match b {
                b'(' => depth += 1,
                b')' => depth -= 1,
                b';' if depth == 0 => {
                    out.push(input[last..i].to_vec());
                    last = i + 1;
                }
                _ => {}
            }
        }
        if depth != 0 {
            return vec![bracket_error(&input, depth.to_string().as_bytes())];
        }
        out
    }

    fn transform(&self, input: &[u8], indent: usize, do_parse: bool) -> Vec<u8> {
        let (mut linear, mut assign) = (Vec::new(), Vec::new());
        let mut out_field: Vec<Vec<u8>> = Vec::new();
        for mut item in Self::command_split(input) {
            trim(&mut item);
            if item.is_empty() {
                continue;
            }
            linear.extend_from_slice(&item);
            linear.extend_from_slice(b";\r\n");
            item = self.parse_command(&item, indent);
            let fields = split(&item, b"=", 2);
            if fields.len() == 2 {
                if fields[1].contains(&b'=') {
                    item = [
                        b"assign(".as_slice(),
                        &fields[0],
                        b",",
                        &self.transform(&fields[1], indent, true),
                        b")",
                    ]
                    .concat();
                } else if do_parse
                    || find(&fields[0], b"megabuf[", 0).is_some()
                    || find(&fields[0], b"megabuf(", 0).is_some()
                {
                    item = [b"assign(".as_slice(), &fields[0], b",", &fields[1], b")"].concat();
                }
            }
            assign.extend_from_slice(&item);
            assign.extend_from_slice(b";\r\n");
            out_field.push(item);
        }
        let (exec, plus) = if do_parse {
            let plus = join(
                &out_field,
                &[b"+\r\n".as_slice(), &vec![b' '; indent]].concat(),
            );
            while out_field.len() > 1 {
                make_execs(&mut out_field);
            }
            (out_field.first().cloned().unwrap_or_default(), plus)
        } else {
            (join(&out_field, b";\r\n"), join(&out_field, b";\r\n"))
        };
        match self.mode {
            Mode::Linear => linear,
            Mode::Assign => assign,
            Mode::Exec => exec,
            Mode::Plus => plus,
        }
    }

    fn parse_command(&self, input: &[u8], indent: usize) -> Vec<u8> {
        let Some(r) = input.iter().position(|&b| b == b'(') else {
            return input.to_vec();
        };
        let Some(r2) = parse_bracket(input) else {
            return bracket_error(input, b"?");
        };
        let params = &input[r + 1..r2.max(r + 1)];
        let mut out = [&input[..r], b"("].concat();
        let (mut depth, mut comma) = (0i32, 0usize);
        for (i, &b) in params.iter().enumerate() {
            match b {
                b'(' => depth += 1,
                b')' => depth -= 1,
                b',' if depth == 0 => {
                    out.extend(self.transform(&params[comma..i], indent + 1, true));
                    out.push(b',');
                    comma = i + 1;
                }
                _ => {}
            }
        }
        out.extend(self.transform(&params[comma..], indent + 1, true));
        out.push(b')');
        out.extend(self.parse_command(&input[r2 + 1..], indent));
        out
    }

    fn preprocessor(&mut self, line: &[u8]) -> Vec<u8> {
        let tmp = split(line, b" ", 3);
        match tmp.first().map(Vec::as_slice) {
            Some(b"define") => {
                if tmp.len() == 3 {
                    let mode = if tmp[1].contains(&b'(') {
                        ReplaceMode::CStyle
                    } else {
                        ReplaceMode::CaseInsensitive
                    };
                    self.replacements.push(Replacement {
                        from: tmp[1].clone(),
                        to: tmp[2].clone(),
                        mode,
                    });
                }
                Vec::new()
            }
            Some(b"include") if tmp.len() >= 2 => (self.include)(&substr(line, 8, usize::MAX))
                .map(|file| [b";\r\n".as_slice(), &file, b"\r\n;"].concat())
                .unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    /// `handle_comment`: `$avstrans_…=…` settings.
    fn comment(&mut self, c: &[u8]) {
        if c.first() != Some(&b'$') {
            return;
        }
        let Some(eq) = c.iter().position(|&b| b == b'=') else {
            return;
        };
        let left = lower(&c[1..eq]);
        let right = &c[eq + 1..];
        // `find("->")` as a 32-bit unsigned: npos + 2 wraps to 1.
        let arrow = find(right, b"->", 0);
        let to_start = arrow.map_or(1, |r| r + 2);
        let from_end = |minus: usize| arrow.map_or(right.len(), |r| r.saturating_sub(minus));
        match left.as_slice() {
            b"avstrans_mode" => {
                self.mode = match right {
                    b"linear" => Mode::Linear,
                    b"assign" => Mode::Assign,
                    b"exec" => Mode::Exec,
                    b"plus" => Mode::Plus,
                    _ => self.mode,
                };
            }
            b"avstrans_transfirst" => match right {
                b"0" | b"no" | b"off" => self.trans_first = false,
                b"1" | b"on" | b"yes" => self.trans_first = true,
                _ => {}
            },
            b"avstrans_replacement"
            | b"avstrans_replacement_casesens"
            | b"avstrans_replacement_cstyle" => {
                let to = substr(right, to_start, usize::MAX);
                if to.is_empty() {
                    return;
                }
                let (from, mode) = match left.as_slice() {
                    b"avstrans_replacement" => {
                        (&right[..from_end(0)], ReplaceMode::CaseInsensitive)
                    }
                    b"avstrans_replacement_casesens" => {
                        (&right[..from_end(1)], ReplaceMode::CaseSensitive)
                    }
                    _ => (&right[..from_end(1)], ReplaceMode::CStyle),
                };
                self.replacements.push(Replacement {
                    from: from.to_vec(),
                    to,
                    mode,
                });
            }
            _ => {}
        }
    }

    /// `read_settings_from_comments`.
    #[expect(
        clippy::single_match_else,
        reason = "mirrors the reference's switch statements"
    )]
    fn read_comments(&mut self, input: &mut Vec<u8>) {
        while let Some(r) = input.iter().position(|&b| b == b'/' || b == b'#') {
            if input[r] == b'/' {
                match input.get(r + 1) {
                    Some(b'*') => match find(input, b"*/", r) {
                        Some(e) => {
                            input.drain(r..e + 2);
                        }
                        None => input.truncate(r),
                    },
                    Some(b'/') => match find(input, NL, r) {
                        Some(e) => {
                            let c = input[r + 2..e].to_vec();
                            self.comment(&c);
                            input.drain(r..e + 2);
                        }
                        None => {
                            let c = input[r + 2..].to_vec();
                            self.comment(&c);
                            input.truncate(r);
                        }
                    },
                    _ => {
                        input.splice(r..=r, PLACEHOLDER.iter().copied());
                    }
                }
            } else {
                match find(input, NL, r) {
                    Some(e) => {
                        let line = input[r + 1..e].to_vec();
                        let rep = self.preprocessor(&line);
                        input.splice(r..e + 2, rep);
                    }
                    None => {
                        let line = input[r + 1..].to_vec();
                        self.preprocessor(&line);
                        let rep = self.preprocessor(&line);
                        input.splice(r.., rep);
                    }
                }
            }
        }
        replace_all(input, PLACEHOLDER, b"/");
    }
}

/// `translate(prefix_code, input, translate_firstlevel, base_path)`.
/// `include` loads a file named by `#include` (next to the preset).
pub fn translate(
    prefix: &[u8],
    input: &[u8],
    trans_first: bool,
    include: &dyn Fn(&[u8]) -> Option<Vec<u8>>,
) -> Vec<u8> {
    let mut t = Translator {
        mode: Mode::Linear,
        trans_first,
        replacements: Vec::new(),
        include,
    };
    let mut all = [prefix, NL, input].concat();
    t.read_comments(&mut all);
    t.do_replacements(&mut all);
    let first = t.trans_first;
    t.transform(&all, 0, first)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tr(prefix: &str, input: &str) -> String {
        String::from_utf8(translate(
            prefix.as_bytes(),
            input.as_bytes(),
            false,
            &|_| None,
        ))
        .unwrap()
    }

    #[test]
    fn linear_mode_strips_comments_and_splits() {
        assert_eq!(tr("", "a=1; // note\r\nb = a/2;"), "a=1;\r\nb = a/2;\r\n");
        assert_eq!(tr("", "x=1;/* gone */y=2"), "x=1;\r\ny=2;\r\n");
    }

    #[test]
    fn defines_from_the_prefix() {
        assert_eq!(tr("#define SPEED 0.1\r\n", "t=t+speed;"), "t=t+0.1;\r\n");
        // Textual like the C preprocessor: no parentheses added.
        assert_eq!(
            tr("#define sq(a) (a*a)\r\n", "y=sq(x+1);"),
            "y=(x+1*x+1);\r\n"
        );
    }

    #[test]
    fn exec_mode_from_a_comment() {
        assert_eq!(tr("", "//$avstrans_mode=exec\r\na=1;b=2"), "a=1;\r\nb=2");
        // with transfirst the first level is folded into exec2()/assign()
        let s = String::from_utf8(translate(
            b"",
            b"//$avstrans_mode=exec\r\na=1;b=2",
            true,
            &|_| None,
        ))
        .unwrap();
        assert_eq!(s, "exec2(assign(a,1),assign(b,2))");
    }
}
