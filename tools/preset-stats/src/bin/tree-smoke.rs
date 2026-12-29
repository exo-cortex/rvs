//! Load every corpus preset into the CPU tree executor and render a few
//! frames, with effects that aren't ported yet as no-ops. Finds panics and
//! config errors in the legacy → PresetDoc → CpuTree path.
//!
//! ```text
//! tree-smoke <dir|file>...
//! ```

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use preset_stats::{Dedupe, preset_files};
use rvs_core::audio::AudioFrame;
use rvs_core::backend::CpuDevice;
use rvs_core::frame::{
    FrameTime, Globals, LegacyRng, RenderState, ResourceError, Resources, SetupCx,
};
use rvs_core::{CpuTarget, FrameCx, Image, Px, Size};
use rvs_engine::cpu::{CpuTree, registry};
use rvs_preset::legacy;

#[derive(Debug)]
struct NoFiles;
impl Resources for NoFiles {
    fn image(&self, name: &str) -> Result<Image, ResourceError> {
        Err(ResourceError {
            name: name.into(),
            reason: "smoke test".into(),
        })
    }
}

fn main() -> ExitCode {
    let roots: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    if roots.is_empty() {
        eprintln!("usage: tree-smoke <dir|file>...");
        return ExitCode::FAILURE;
    }
    std::panic::set_hook(Box::new(|_| {}));
    let reg = registry();
    let size = Size { w: 64, h: 48 };
    let (mut presets, mut ran, mut no_ops, mut complete) = (0usize, 0usize, 0usize, Vec::new());
    let (mut errors, mut panics) = (Vec::new(), Vec::new());
    let mut seen = Dedupe::default();
    let started = Instant::now();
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
        presets += 1;
        let doc = rvs_effects::legacy::preset_doc(&preset);
        let result = std::panic::catch_unwind(|| {
            let mut globals = Globals::default();
            let mut dev = CpuDevice { threads: 1 };
            let mut cx = SetupCx {
                size,
                globals: &mut globals,
                resources: &NoFiles,
            };
            let mut tree =
                CpuTree::build(&doc, &reg, &mut cx, &mut dev, true).map_err(|e| e.to_string())?;
            let missing = tree.missing().len();
            let mut front = vec![Px(0x0040_2010); size.area()];
            let mut back = vec![Px::BLACK; size.area()];
            let mut buffers: [Option<Image>; 8] = Default::default();
            let mut render = RenderState::ZERO;
            let mut rng = LegacyRng::new(1);
            let audio = AudioFrame::default();
            for (i, beat) in [false, true, false].into_iter().enumerate() {
                let mut fcx = FrameCx {
                    size,
                    audio: &audio,
                    beat,
                    preinit: false,
                    time: FrameTime {
                        index: i as u64,
                        seconds: f64::from(u8::try_from(i).unwrap_or(0)) / 60.0,
                        dt: 1.0 / 60.0,
                    },
                    enabled: true,
                    render: &mut render,
                    globals: &mut globals,
                    rng: &mut rng,
                };
                tree.prepare(&mut fcx);
                tree.render(&mut CpuTarget::new(
                    size,
                    &mut front,
                    &mut back,
                    &mut buffers,
                ));
            }
            Ok::<usize, String>(missing)
        });
        match result {
            Ok(Ok(missing)) => {
                ran += 1;
                no_ops += missing;
                if missing == 0 {
                    complete.push(path.display().to_string());
                }
            }
            Ok(Err(e)) => errors.push(format!("{}: {e}", path.display())),
            Err(_) => panics.push(path.display().to_string()),
        }
    }
    println!(
        "presets: {presets}, ran: {ran}, build errors: {}, panics: {}",
        errors.len(),
        panics.len()
    );
    println!("fully supported (no no-op nodes): {}", complete.len());
    for p in complete.iter().take(15) {
        println!("  {p}");
    }
    println!(
        "no-op (not yet ported) nodes: {no_ops}, time: {:.1} s",
        started.elapsed().as_secs_f64()
    );
    for e in errors.iter().take(10) {
        println!("error: {e}");
    }
    for p in panics.iter().take(10) {
        println!("panic: {p}");
    }
    ExitCode::SUCCESS
}
