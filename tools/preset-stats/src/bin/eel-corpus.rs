//! Compile every EEL code block in a preset corpus and report what EEL would
//! drop, as Markdown.
//!
//! ```text
//! eel-corpus <dir|file>...      (dedupes presets by content)
//! ```
//!
//! The per-effect code decoders below mirror vis_avs' `load_legacy`; they
//! move to `rvs-effects` once those effects exist.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use preset_stats::{Dedupe, preset_files};
use rvs_eel::{CompileError, Program};
use rvs_preset::legacy::{self, LegacyBody, LegacyNode};
use rvs_preset::legacy_ids;

/// One code field of one effect instance.
struct Block {
    effect: &'static str,
    field: &'static str,
    code: Vec<u8>,
}

#[derive(Default)]
struct FieldStats {
    blocks: usize,
    non_empty: usize,
    segments: usize,
    ok: usize,
    errors: BTreeMap<&'static str, usize>,
}

#[derive(Default)]
struct Stats {
    presets: usize,
    with_code: usize,
    with_avstrans: usize,
    fields: BTreeMap<(&'static str, &'static str), FieldStats>,
    /// Counts `[without, with]` AVS Trans Automation in the preset.
    unknown_functions: HashMap<String, [usize; 2]>,
    arity: HashMap<String, [usize; 2]>,
    /// Dropped segments, split by whether the preset uses AVS Trans Automation.
    dropped: [usize; 2],
    segments: [usize; 2],
    syntax_samples: Vec<String>,
    /// Syntax errors (presets without AVS Trans) by the byte where parsing failed.
    syntax_at: BTreeMap<String, usize>,
    bytes: usize,
}

fn main() -> ExitCode {
    let roots: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    if roots.is_empty() {
        eprintln!("usage: eel-corpus <dir|file>...");
        return ExitCode::FAILURE;
    }
    let mut stats = Stats::default();
    let mut seen = Dedupe::default();
    let mut compile_time = std::time::Duration::ZERO;
    for path in preset_files(&roots) {
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        if !seen.first_time(&bytes) {
            continue;
        }
        let Ok(preset) = legacy::parse(&bytes) else {
            continue;
        };
        stats.presets += 1;
        let mut blocks = Vec::new();
        let mut avstrans = false;
        for node in &preset.effects {
            collect_blocks(node, &mut blocks, &mut avstrans);
        }
        stats.with_avstrans += usize::from(avstrans);
        stats.with_code += usize::from(blocks.iter().any(|b| !b.code.is_empty()));
        let t = Instant::now();
        for b in &blocks {
            let program = Program::compile(&b.code);
            stats.add(b, &program, avstrans);
        }
        compile_time += t.elapsed();
    }
    stats.report(compile_time);
    ExitCode::SUCCESS
}

fn collect_blocks(node: &LegacyNode, out: &mut Vec<Block>, avstrans: &mut bool) {
    let key = legacy_ids::lookup(&node.id).map_or("", |k| k.key);
    match &node.body {
        LegacyBody::List(list) => {
            if let Some(code) = &list.header.code {
                out.push(Block {
                    effect: key,
                    field: "init",
                    code: code.init.clone(),
                });
                out.push(Block {
                    effect: key,
                    field: "frame",
                    code: code.frame.clone(),
                });
            }
            for child in &list.children {
                collect_blocks(child, out, avstrans);
            }
        }
        LegacyBody::Payload(data) => {
            *avstrans |= key == "misc/avs-trans";
            for (field, code) in decode_code(key, data) {
                out.push(Block {
                    effect: key,
                    field,
                    code,
                });
            }
        }
    }
}

const PBFI: [&str; 4] = ["point", "frame", "beat", "init"];

/// Code fields of one effect payload (`vis_avs/avs/vis_avs/e_*.cpp`, `load_legacy`).
fn decode_code(key: &str, d: &[u8]) -> Vec<(&'static str, Vec<u8>)> {
    let mut r = Reader { d, pos: 0 };
    let fields: &[&'static str] = match key {
        // e_superscope.cpp, e_dynamicmovement.cpp, e_colormodifier.cpp, e_dynamicdistancemodifier.cpp
        "render/superscope"
        | "trans/dynamic-movement"
        | "trans/color-modifier"
        | "trans/dynamic-distance-modifier" => return r.versioned_or_fixed(&PBFI),
        // e_dynamicshift.cpp
        "trans/dynamic-shift" => return r.versioned_or_fixed(&["init", "frame", "beat"]),
        // e_movement.cpp:  effect id 32767 = custom code
        "trans/movement" => return r.movement(),
        // e_bump.cpp: 7 ints, then sized strings
        "trans/bump" => {
            r.pos = 28;
            return ["frame", "beat", "init"]
                .iter()
                .map(|&f| (f, r.sized()))
                .collect();
        }
        // e_texer2.cpp: version, 260-byte path, 4 ints
        "render/texer-ii" => {
            r.pos = 4 + 260 + 16;
            return ["init", "frame", "beat", "point"]
                .iter()
                .map(|&f| (f, r.sized()))
                .collect();
        }
        // e_triangle.cpp
        "render/triangle" => &["init", "frame", "beat", "point"],
        // e_globalvariables.cpp: load time + 24 unused bytes
        "misc/global-variables" => {
            r.pos = 28;
            &["init", "frame", "beat"]
        }
        _ => return Vec::new(),
    };
    fields.iter().map(|&f| (f, r.nul_terminated())).collect()
}

struct Reader<'a> {
    d: &'a [u8],
    pos: usize,
}

impl Reader<'_> {
    /// `Effect::string_load_legacy` (`vis_avs/avs/vis_avs/effect.cpp:208`).
    fn sized(&mut self) -> Vec<u8> {
        let left = self.d.len().saturating_sub(self.pos);
        if left < 4 {
            return Vec::new();
        }
        let size = u32::from_le_bytes(self.d[self.pos..self.pos + 4].try_into().unwrap_or([0; 4]))
            as usize;
        let start = self.pos + 4;
        // vis_avs compares against the bytes left *including* the length field.
        if size > 0 && left >= size {
            self.pos = start + size;
            let s = &self.d[start.min(self.d.len())..self.pos.min(self.d.len())];
            cut_nul(s).to_vec()
        } else {
            self.pos = start;
            Vec::new()
        }
    }

    /// `Effect::string_nt_load_legacy`
    fn nul_terminated(&mut self) -> Vec<u8> {
        let s = cut_nul(self.d.get(self.pos..).unwrap_or_default());
        if self.pos < self.d.len() {
            self.pos += s.len() + 1;
        }
        s.to_vec()
    }

    /// Version byte 1 → sized strings; otherwise fixed 256-byte C strings.
    fn versioned_or_fixed(&mut self, fields: &[&'static str]) -> Vec<(&'static str, Vec<u8>)> {
        if self.d.first() == Some(&1) {
            self.pos = 1;
            return fields.iter().map(|&f| (f, self.sized())).collect();
        }
        if self.d.len() < 256 * fields.len() {
            return Vec::new();
        }
        fields
            .iter()
            .enumerate()
            .map(|(i, &f)| (f, cut_nul(&self.d[i * 256..(i + 1) * 256]).to_vec()))
            .collect()
    }

    /// `E_Movement::load_legacy` (`vis_avs/avs/vis_avs/e_movement.cpp`).
    fn movement(&mut self) -> Vec<(&'static str, Vec<u8>)> {
        if self.d.get(..4) != Some(&32767i32.to_le_bytes()) {
            return Vec::new();
        }
        self.pos = 4;
        let mut fixed = 256;
        if self.d[self.pos..].starts_with(b"!rect ") {
            self.pos += 6;
            fixed -= 6;
        }
        let code = if self.d.get(self.pos) == Some(&1) {
            self.pos += 1;
            self.sized()
        } else if self.d.len() - self.pos >= 256 {
            cut_nul(&self.d[self.pos..self.pos + fixed]).to_vec()
        } else {
            Vec::new()
        };
        vec![("code", code)]
    }
}

fn cut_nul(s: &[u8]) -> &[u8] {
    s.iter().position(|&b| b == 0).map_or(s, |n| &s[..n])
}

fn error_kind(e: &CompileError) -> &'static str {
    match e {
        CompileError::Syntax { .. } => "syntax",
        CompileError::UnknownFunction { .. } => "unknown fn",
        CompileError::Arity { .. } => "arity",
        CompileError::PostCode => "post-code",
        CompileError::FunctionDefinition => "fn definition",
        CompileError::NotAssignable => "not assignable",
    }
}

impl Stats {
    #[expect(clippy::many_single_char_names, reason = "short-lived locals")]
    fn add(&mut self, b: &Block, p: &Program, avstrans: bool) {
        let f = self.fields.entry((b.effect, b.field)).or_default();
        f.blocks += 1;
        f.non_empty += usize::from(!b.code.is_empty());
        self.bytes += b.code.len();
        let a = usize::from(avstrans);
        for s in &p.segments {
            f.segments += 1;
            self.segments[a] += 1;
            let Err(e) = &s.code else {
                f.ok += 1;
                continue;
            };
            self.dropped[a] += 1;
            *f.errors.entry(error_kind(e)).or_default() += 1;
            match e {
                CompileError::UnknownFunction { name } => {
                    self.unknown_functions
                        .entry(name.to_ascii_lowercase())
                        .or_default()[a] += 1;
                }
                CompileError::Arity { name, got } => {
                    self.arity
                        .entry(format!("{}/{got}", name.to_ascii_lowercase()))
                        .or_default()[a] += 1;
                }
                CompileError::Syntax { at } if !avstrans => {
                    let key = match b.code.get(*at) {
                        None => "end of statement".to_string(),
                        Some(&c) if c.is_ascii_graphic() => format!("'{}'", char::from(c)),
                        Some(&c) => format!("0x{c:02x}"),
                    };
                    let n = self.syntax_at.entry(key.clone()).or_default();
                    *n += 1;
                    // One sample per failing byte, for variety.
                    if *n > 1 {
                        continue;
                    }
                    let text = String::from_utf8_lossy(&b.code[s.start..s.end]);
                    let text: String = text.chars().take(100).collect();
                    self.syntax_samples.push(format!(
                        "{key} in {} {}: `{}`",
                        b.effect,
                        b.field,
                        text.replace(['\n', '\r'], " ").replace('`', "'")
                    ));
                }
                _ => {}
            }
        }
    }

    #[expect(clippy::cast_precision_loss, reason = "percentages")]
    fn report(&self, time: std::time::Duration) {
        let pct = |a: usize, b: usize| 100.0 * a as f64 / b.max(1) as f64;
        let segs = self.segments[0] + self.segments[1];
        let dropped = self.dropped[0] + self.dropped[1];
        println!("# EEL corpus compile report\n");
        println!("| | count |\n|---|---:|");
        println!("| presets (unique) | {} |", self.presets);
        println!("| … with any EEL code | {} |", self.with_code);
        println!("| … using AVS Trans Automation | {} |", self.with_avstrans);
        println!("| code bytes | {} |", self.bytes);
        println!("| statements | {segs} |");
        println!(
            "| dropped statements | {dropped} ({:.2} %) |",
            pct(dropped, segs)
        );
        println!(
            "| … in presets without AVS Trans | {} of {} ({:.2} %) |",
            self.dropped[0],
            self.segments[0],
            pct(self.dropped[0], self.segments[0])
        );
        println!(
            "| … in presets with AVS Trans | {} of {} ({:.2} %) |",
            self.dropped[1],
            self.segments[1],
            pct(self.dropped[1], self.segments[1])
        );
        println!(
            "| compile time (all blocks) | {:.0} ms |",
            time.as_secs_f64() * 1000.0
        );

        println!("\n## Per effect and field\n");
        println!("| effect | field | blocks | non-empty | statements | dropped | why |");
        println!("|---|---|---:|---:|---:|---:|---|");
        for ((effect, field), f) in &self.fields {
            let why: Vec<_> = f.errors.iter().map(|(k, n)| format!("{k} {n}")).collect();
            println!(
                "| `{effect}` | {field} | {} | {} | {} | {} | {} |",
                f.blocks,
                f.non_empty,
                f.segments,
                f.segments - f.ok,
                why.join(", ")
            );
        }

        for (title, map) in [
            ("Unknown functions", &self.unknown_functions),
            ("Wrong parameter counts (name/got)", &self.arity),
        ] {
            println!("\n## {title}\n");
            println!("| name | without AVS Trans | with AVS Trans |\n|---|---:|---:|");
            let mut rows: Vec<_> = map.iter().collect();
            rows.sort_by(|a, b| {
                b.1[0]
                    .cmp(&a.1[0])
                    .then(b.1[1].cmp(&a.1[1]))
                    .then(a.0.cmp(b.0))
            });
            for (n, c) in rows.iter().take(40) {
                println!("| `{n}` | {} | {} |", c[0], c[1]);
            }
        }

        println!("\n## Syntax errors by failing byte (presets without AVS Trans)\n");
        println!("| byte | statements |\n|---|---:|");
        let mut rows: Vec<_> = self.syntax_at.iter().collect();
        rows.sort_by(|a, b| b.1.cmp(a.1));
        for (k, n) in rows.iter().take(25) {
            println!("| {} | {n} |", k.replace('|', "\\|"));
        }

        println!("\n## Syntax error samples (presets without AVS Trans)\n");
        for s in &self.syntax_samples {
            println!("* {s}");
        }
    }
}
