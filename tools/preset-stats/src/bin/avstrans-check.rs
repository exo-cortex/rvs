//! For presets with an enabled AVS Trans Automation: how many EEL statements
//! fail to compile before and after translation (all effects, all blocks).
//!
//! ```text
//! avstrans-check <dir|file>...
//! ```

use std::path::PathBuf;

use preset_stats::{Dedupe, preset_files};
use rvs_effects::misc::avs_trans::AvsTransConfig;
use rvs_engine::cpu::registry;
use rvs_preset::text::{decode_win1252, encode_win1252};
use rvs_preset::{NodeDoc, legacy};

fn collect<'a>(
    nodes: &'a [NodeDoc],
    trans: &mut Vec<(bool, AvsTransConfig)>,
    code: &mut Vec<(&'a NodeDoc, &'static str)>,
    reg: &rvs_engine::Registry<rvs_core::Cpu>,
) {
    for n in nodes {
        if n.effect.0 == "misc/avs-trans" {
            if let Ok(c) = serde_json::from_value(n.config.clone()) {
                trans.push((n.enabled, c));
            }
        } else {
            for &k in reg.code_keys(&n.effect.0) {
                code.push((n, k));
            }
        }
        collect(&n.children, trans, code, reg);
    }
}

fn dropped(src: &[u8]) -> (usize, usize) {
    let p = rvs_eel::Program::compile(src);
    (
        p.segments.iter().filter(|s| s.code.is_err()).count(),
        p.segments.len(),
    )
}

fn main() {
    let roots: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let reg = registry();
    let mut seen = Dedupe::default();
    let (mut presets, mut before, mut after, mut total_b, mut total_a) = (0, 0, 0, 0, 0);
    let mut worst: Vec<(usize, String)> = Vec::new();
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
        let doc = rvs_effects::legacy::preset_doc(&preset);
        let (mut trans, mut code) = (Vec::new(), Vec::new());
        collect(&doc.nodes, &mut trans, &mut code, &reg);
        if !trans.iter().any(|(e, _)| *e) {
            continue;
        }
        presets += 1;
        let first = trans.last().is_some_and(|(_, c)| c.translate_first_level);
        let prefix: Vec<u8> = trans
            .iter()
            .flat_map(|(_, c)| [encode_win1252(&c.code), b"\r\n".to_vec()].concat())
            .collect();
        let mut preset_after = 0;
        for (n, k) in code {
            let Some(src) = n.config.get(k).and_then(|v| v.as_str()) else {
                continue;
            };
            let raw = encode_win1252(src);
            let (db, tb) = dropped(&raw);
            let out = if raw.starts_with(b"//$notrans") {
                raw.clone()
            } else {
                rvs_eel::avstrans::translate(&prefix, &raw, first, &|_| None)
            };
            let (da, ta) = dropped(&encode_win1252(&decode_win1252(&out)));
            before += db;
            after += da;
            total_b += tb;
            total_a += ta;
            preset_after += da;
        }
        if preset_after > 0 {
            worst.push((preset_after, path.display().to_string()));
        }
    }
    println!("presets with AVS Trans enabled: {presets}");
    println!("dropped statements before translation: {before} of {total_b}");
    println!("dropped statements after translation:  {after} of {total_a}");
    worst.sort_by(|a, b| b.cmp(a));
    for (n, p) in worst.iter().take(8) {
        println!("  {n:>4} dropped after: {p}");
    }
}
