//! Effect usage over a preset corpus, as Markdown.
//!
//! ```text
//! preset-stats [--all] <dir|file>...
//!   --all   count duplicate files too (default: dedupe by content);
//!           counts then match avs-preset-depends `-c` for APEs
//! ```
//!
//! "Presets" columns count each preset once per effect, however often the
//! effect appears in it.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::process::ExitCode;

use rvs_preset::legacy::{self, LegacyBody, LegacyEffectId, LegacyError, LegacyVersion};
use rvs_preset::legacy_ids::{self, Match};

use preset_stats::{Dedupe, preset_files};

/// What a record resolves to, for counting.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Label {
    Known {
        key: &'static str,
        name: &'static str,
    },
    Unknown(String),
}

#[derive(Default)]
struct EffectCount {
    presets: usize,
    instances: usize,
    /// Instances found under an old APE alias.
    alias_instances: usize,
}

#[derive(Default)]
struct Stats {
    files: usize,
    duplicates: usize,
    read_errors: Vec<(PathBuf, String)>,
    too_short: usize,
    bad_magic: usize,
    parsed: usize,
    v01: usize,
    with_warnings: usize,
    effects: HashMap<Label, EffectCount>,
    /// Distinct labels per parsed preset, for coverage.
    preset_sets: Vec<BTreeSet<Label>>,
    effects_per_preset: Vec<usize>,
    max_depth: HashMap<usize, usize>,
    lists: usize,
    lists_with_code: usize,
}

fn main() -> ExitCode {
    let mut all = false;
    let mut roots = Vec::new();
    for arg in std::env::args_os().skip(1) {
        match arg.to_str() {
            Some("--all") => all = true,
            Some("-h" | "--help") => {
                eprintln!("usage: preset-stats [--all] <dir|file>...");
                return ExitCode::SUCCESS;
            }
            _ => roots.push(PathBuf::from(arg)),
        }
    }
    if roots.is_empty() {
        eprintln!("usage: preset-stats [--all] <dir|file>...");
        return ExitCode::FAILURE;
    }

    let files = preset_files(&roots);
    let mut stats = Stats::default();
    let mut seen = Dedupe::default();
    for path in &files {
        stats.files += 1;
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                stats.read_errors.push((path.clone(), e.to_string()));
                continue;
            }
        };
        if !all && !seen.first_time(&bytes) {
            stats.duplicates += 1;
            continue;
        }
        stats.add(&bytes);
    }
    stats.report(all);
    ExitCode::SUCCESS
}

fn label(id: &LegacyEffectId) -> (Label, bool) {
    match legacy_ids::lookup(id) {
        Some(k) => (
            Label::Known {
                key: k.key,
                name: k.name,
            },
            k.how == Match::Alias,
        ),
        None => (
            Label::Unknown(match id {
                LegacyEffectId::Builtin(n) => format!("builtin #{n}"),
                LegacyEffectId::Ape { id, .. } => format!("APE \"{id}\""),
            }),
            false,
        ),
    }
}

impl Stats {
    fn add(&mut self, bytes: &[u8]) {
        let preset = match legacy::parse(bytes) {
            Ok(p) => p,
            Err(LegacyError::TooShort(_)) => {
                self.too_short += 1;
                return;
            }
            Err(LegacyError::BadMagic) => {
                self.bad_magic += 1;
                return;
            }
        };
        self.parsed += 1;
        if preset.version == LegacyVersion::V01 {
            self.v01 += 1;
        }
        if !preset.warnings.is_empty() {
            self.with_warnings += 1;
        }

        let mut set = BTreeSet::new();
        let mut count = 0;
        let mut depth = 0;
        legacy::walk(&preset.effects, &mut |node, d| {
            count += 1;
            depth = depth.max(d);
            if let LegacyBody::List(list) = &node.body {
                self.lists += 1;
                self.lists_with_code += usize::from(list.header.code.is_some());
            }
            let (label, alias) = label(&node.id);
            let e = self.effects.entry(label.clone()).or_default();
            e.instances += 1;
            e.alias_instances += usize::from(alias);
            set.insert(label);
        });
        for l in &set {
            if let Some(e) = self.effects.get_mut(l) {
                e.presets += 1;
            }
        }
        self.preset_sets.push(set);
        self.effects_per_preset.push(count);
        *self.max_depth.entry(depth).or_default() += 1;
    }

    #[expect(clippy::cast_precision_loss, reason = "percentages of small counts")]
    fn report(&self, all: bool) {
        let pct = |n: usize| 100.0 * n as f64 / self.parsed.max(1) as f64;

        println!("# Preset corpus statistics\n");
        println!("| | count |\n|---|---:|");
        println!("| `.avs` files | {} |", self.files);
        if all {
            println!("| duplicates | counted (`--all`) |");
        } else {
            println!("| duplicates skipped | {} |", self.duplicates);
        }
        println!("| parsed | {} |", self.parsed);
        println!("| … of which format 0.1 | {} |", self.v01);
        println!(
            "| … with truncation warnings (loaded like vis_avs) | {} |",
            self.with_warnings
        );
        println!("| bad magic | {} |", self.bad_magic);
        println!("| too short | {} |", self.too_short);
        println!("| read errors | {} |", self.read_errors.len());
        println!(
            "| effect lists (with 2.8+ code section) | {} ({}) |",
            self.lists, self.lists_with_code
        );
        let mut per = self.effects_per_preset.clone();
        per.sort_unstable();
        if !per.is_empty() {
            let q = |f: f64| per[((per.len() - 1) as f64 * f) as usize];
            println!(
                "| effects per preset: median / p90 / max | {} / {} / {} |",
                q(0.5),
                q(0.9),
                q(1.0)
            );
        }

        let mut rows: Vec<_> = self.effects.iter().collect();
        rows.sort_by(|a, b| b.1.presets.cmp(&a.1.presets).then(a.0.cmp(b.0)));

        println!("\n## Known effects\n");
        println!("| # | effect | key | presets | % | instances | via old alias |");
        println!("|---:|---|---|---:|---:|---:|---:|");
        let known: Vec<_> = rows
            .iter()
            .filter(|(l, _)| matches!(l, Label::Known { .. }))
            .collect();
        for (i, (l, c)) in known.iter().enumerate() {
            let Label::Known { key, name } = l else {
                continue;
            };
            println!(
                "| {} | {name} | `{key}` | {} | {:.1} | {} | {} |",
                i + 1,
                c.presets,
                pct(c.presets),
                c.instances,
                c.alias_instances
            );
        }

        println!("\n## Unknown effects (neither vis_avs nor rvs)\n");
        println!("| id | presets | % | instances |\n|---|---:|---:|---:|");
        for (l, c) in rows.iter().filter(|(l, _)| matches!(l, Label::Unknown(_))) {
            let Label::Unknown(s) = l else { continue };
            println!(
                "| {} | {} | {:.2} | {} |",
                s.replace('|', "\\|"),
                c.presets,
                pct(c.presets),
                c.instances
            );
        }

        // Port effects in frequency order: after the first N, how many
        // presets use nothing else?
        println!("\n## Coverage (effects ported in the order above)\n");
        println!("| first N effects | presets fully covered | % |\n|---:|---:|---:|");
        let mut ported = HashSet::new();
        let mut marks = vec![5, 10, 15, 20, 25, 30, 40, 50, 60];
        marks.push(known.len());
        for (i, (l, _)) in known.iter().enumerate() {
            ported.insert(*l);
            if marks.contains(&(i + 1)) {
                let covered = self
                    .preset_sets
                    .iter()
                    .filter(|s| s.iter().all(|l| ported.contains(l)))
                    .count();
                println!("| {} | {covered} | {:.1} |", i + 1, pct(covered));
            }
        }

        println!("\n## Nesting depth (deepest Effect List per preset)\n");
        println!("| depth | presets |\n|---:|---:|");
        let mut depths: Vec<_> = self.max_depth.iter().collect();
        depths.sort();
        for (d, n) in depths {
            println!("| {d} | {n} |");
        }

        for (p, e) in &self.read_errors {
            eprintln!("read error: {}: {e}", p.display());
        }
    }
}
