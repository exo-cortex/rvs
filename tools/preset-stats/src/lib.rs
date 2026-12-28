//! Shared corpus walking for the `preset-stats` and `eel-corpus` binaries.

use std::collections::HashSet;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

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
