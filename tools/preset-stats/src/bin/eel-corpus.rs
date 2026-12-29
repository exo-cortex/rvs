//! Compile every EEL code block in a preset corpus and report what EEL would
//! drop, as Markdown.
//!
//! ```text
//! eel-corpus [--run] <dir|file>...      (dedupes presets by content)
//!   --run   also execute every effect's code once (init, frame, beat,
//!           point × 3) with silent audio, to find panics and slow code
//! ```
//!
//! The per-effect code decoders live in the crate's lib.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use preset_stats::{Block, Dedupe, eel_blocks, preset_files};
use rvs_core::frame::Globals;
use rvs_eel::{CompileError, NoHost, Program, Vm};
use rvs_preset::legacy;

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
    /// Calls per function in statements that compile, and presets using it.
    calls: HashMap<String, (usize, usize)>,
    /// Syntax errors (presets without AVS Trans) by the byte where parsing failed.
    syntax_at: BTreeMap<String, usize>,
    bytes: usize,
    run: Option<RunStats>,
}

#[derive(Default)]
struct RunStats {
    presets: usize,
    time: std::time::Duration,
    panics: Vec<String>,
    slowest: Vec<(std::time::Duration, String)>,
}

fn main() -> ExitCode {
    let mut run = false;
    let mut roots = Vec::new();
    for arg in std::env::args_os().skip(1) {
        if arg == "--run" {
            run = true;
        } else {
            roots.push(PathBuf::from(arg));
        }
    }
    if roots.is_empty() {
        eprintln!("usage: eel-corpus [--run] <dir|file>...");
        return ExitCode::FAILURE;
    }
    let mut stats = Stats::default();
    if run {
        stats.run = Some(RunStats::default());
        // Panics are counted per preset; keep stderr quiet.
        std::panic::set_hook(Box::new(|_| {}));
    }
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
        let (blocks, avstrans) = eel_blocks(&preset);
        stats.with_avstrans += usize::from(avstrans);
        stats.with_code += usize::from(blocks.iter().any(|b| !b.code.is_empty()));
        let t = Instant::now();
        let programs: Vec<_> = blocks.iter().map(|b| Program::compile(&b.code)).collect();
        compile_time += t.elapsed();
        let mut used = std::collections::HashSet::new();
        for (b, program) in blocks.iter().zip(&programs) {
            stats.add(b, program, avstrans);
            for e in program.statements() {
                e.walk(&mut |e| {
                    if let rvs_eel::Expr::Call { name, .. } = e {
                        let name = name.to_ascii_lowercase();
                        stats.calls.entry(name.clone()).or_default().0 += 1;
                        used.insert(name);
                    }
                });
            }
        }
        for name in used {
            stats.calls.entry(name).or_default().1 += 1;
        }
        if let Some(r) = &mut stats.run {
            r.run_preset(&blocks, &path.display().to_string());
        }
    }
    stats.report(compile_time);
    ExitCode::SUCCESS
}

impl RunStats {
    /// Run each effect instance in its own VM, sharing one `Globals`, in
    /// the order a frame would: init, frame, beat, then point three times.
    fn run_preset(&mut self, blocks: &[Block], path: &str) {
        let t = Instant::now();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut globals = Globals::default();
            let mut host = NoHost::default();
            let mut i = 0;
            while i < blocks.len() {
                let instance = blocks[i].instance;
                let fields: Vec<&Block> = blocks[i..]
                    .iter()
                    .take_while(|b| b.instance == instance)
                    .collect();
                i += fields.len();
                let mut vm = Vm::new();
                let order = [
                    ("init", 1),
                    ("frame", 1),
                    ("code", 1),
                    ("beat", 1),
                    ("point", 3),
                ];
                let compiled: Vec<_> = order
                    .iter()
                    .filter_map(|&(f, n)| {
                        fields
                            .iter()
                            .find(|b| b.field == f)
                            .map(|b| (vm.compile(&b.code), n))
                    })
                    .collect();
                for (c, n) in &compiled {
                    for _ in 0..*n {
                        vm.run(c, &mut globals, &mut host);
                    }
                }
            }
        }));
        let elapsed = t.elapsed();
        self.presets += 1;
        self.time += elapsed;
        if result.is_err() {
            self.panics.push(path.to_string());
        }
        self.slowest.push((elapsed, path.to_string()));
        self.slowest.sort_by_key(|a| std::cmp::Reverse(a.0));
        self.slowest.truncate(10);
    }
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
        if let Some(r) = &self.run {
            println!(
                "| run: presets / total time | {} / {:.0} ms |",
                r.presets,
                r.time.as_secs_f64() * 1000.0
            );
            println!("| run: panics | {} |", r.panics.len());
        }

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

        println!("\n## Function calls (statements that compile)\n");
        println!("| function | calls | presets |\n|---|---:|---:|");
        let mut rows: Vec<_> = self.calls.iter().collect();
        rows.sort_by(|a, b| b.1.1.cmp(&a.1.1).then(a.0.cmp(b.0)));
        for (n, (c, p)) in rows {
            println!("| `{n}` | {c} | {p} |");
        }

        println!("\n## Syntax errors by failing byte (presets without AVS Trans)\n");
        println!("| byte | statements |\n|---|---:|");
        let mut rows: Vec<_> = self.syntax_at.iter().collect();
        rows.sort_by(|a, b| b.1.cmp(a.1));
        for (k, n) in rows.iter().take(25) {
            println!("| {} | {n} |", k.replace('|', "\\|"));
        }

        if let Some(r) = &self.run {
            println!("\n## Run: slowest presets (init, frame, beat, point × 3)\n");
            println!("| ms | preset |\n|---:|---|");
            for (t, p) in &r.slowest {
                println!("| {:.1} | `{p}` |", t.as_secs_f64() * 1000.0);
            }
            for p in &r.panics {
                println!("* panic: `{p}`");
            }
        }

        println!("\n## Syntax error samples (presets without AVS Trans)\n");
        for s in &self.syntax_samples {
            println!("* {s}");
        }
    }
}
