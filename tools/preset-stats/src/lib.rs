//! Shared corpus walking for the `preset-stats`, `eel-corpus` and `eel-oracle`
//! binaries, including the per-effect EEL code decoders (they move to
//! `rvs-effects` once those effects exist).

use std::collections::HashSet;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use rvs_preset::legacy::{LegacyBody, LegacyNode, LegacyPreset};
use rvs_preset::legacy_ids;

/// All `*.avs` files below the roots (case-insensitive extension), sorted.
pub fn preset_files(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for root in roots {
        collect(root, &mut files);
    }
    files.sort();
    files
}

fn collect(path: &Path, out: &mut Vec<PathBuf>) {
    if path.is_dir() {
        let Ok(entries) = std::fs::read_dir(path) else {
            eprintln!("cannot read directory {}", path.display());
            return;
        };
        for entry in entries.flatten() {
            collect(&entry.path(), out);
        }
    } else if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("avs"))
    {
        out.push(path.to_path_buf());
    }
}

/// Remembers file contents seen so far (64-bit hash + length).
#[derive(Debug, Default)]
pub struct Dedupe(HashSet<(u64, usize)>);

impl Dedupe {
    /// `true` the first time these bytes are seen.
    pub fn first_time(&mut self, bytes: &[u8]) -> bool {
        let mut h = DefaultHasher::new();
        bytes.hash(&mut h);
        self.0.insert((h.finish(), bytes.len()))
    }
}

/// One code field of one effect instance.
#[derive(Debug)]
pub struct Block {
    /// Which effect instance in the preset the field belongs to.
    pub instance: usize,
    pub effect: &'static str,
    pub field: &'static str,
    pub code: Vec<u8>,
}

/// Every EEL code field in a preset, in tree order, and whether the preset
/// uses AVS Trans Automation (whose macros must be expanded first).
pub fn eel_blocks(preset: &LegacyPreset) -> (Vec<Block>, bool) {
    let mut blocks = Vec::new();
    let mut avstrans = false;
    let mut next = 0;
    for node in &preset.effects {
        collect_blocks(node, &mut blocks, &mut avstrans, &mut next);
    }
    (blocks, avstrans)
}

fn collect_blocks(node: &LegacyNode, out: &mut Vec<Block>, avstrans: &mut bool, next: &mut usize) {
    let key = legacy_ids::lookup(&node.id).map_or("", |k| k.key);
    let instance = *next;
    *next += 1;
    match &node.body {
        LegacyBody::List(list) => {
            if let Some(code) = &list.header.code {
                out.push(Block {
                    instance,
                    effect: key,
                    field: "init",
                    code: code.init.clone(),
                });
                out.push(Block {
                    instance,
                    effect: key,
                    field: "frame",
                    code: code.frame.clone(),
                });
            }
            for child in &list.children {
                collect_blocks(child, out, avstrans, next);
            }
        }
        LegacyBody::Payload(data) => {
            *avstrans |= key == "misc/avs-trans";
            for (field, code) in decode_code(key, data) {
                out.push(Block {
                    instance,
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
