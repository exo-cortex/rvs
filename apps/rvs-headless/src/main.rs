//! rvs-headless — render a preset without a window.
//!
//! ```text
//! rvs-headless preset.avs [--frames 120] [--size 320x240] [--fps 60] [--bpm 120] [--png out.png] [--scale 1]
//! rvs-headless preset.avs --json          print the decoded preset instead
//! rvs-headless preset.json …               a PresetDoc as JSON works too
//! ```
//!
//! Plays the preset on the CPU with a synthetic test signal (beats at
//! `--bpm`) and writes the last frame as PNG. Effects not ported yet are
//! no-ops and listed on stderr. Later: window/video output, socket control.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::BufWriter;
use std::path::PathBuf;
use std::process::ExitCode;

use rvs_audio::TestSignal;
use rvs_core::{Px, Size};
use rvs_engine::cpu::CpuPlayer;

struct Args {
    preset: PathBuf,
    frames: u32,
    size: Size,
    fps: f64,
    bpm: f64,
    png: PathBuf,
    json: bool,
    scale: u32,
}

fn parse_args() -> Result<Args, String> {
    let mut args = std::env::args().skip(1);
    let mut a = Args {
        preset: PathBuf::new(),
        frames: 120,
        size: Size { w: 320, h: 240 },
        fps: 60.0,
        bpm: 120.0,
        png: PathBuf::from("out.png"),
        json: false,
        scale: 1,
    };
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--frames" => a.frames = value()?.parse().map_err(|e| format!("--frames: {e}"))?,
            "--fps" => a.fps = value()?.parse().map_err(|e| format!("--fps: {e}"))?,
            "--bpm" => a.bpm = value()?.parse().map_err(|e| format!("--bpm: {e}"))?,
            "--png" => a.png = value()?.into(),
            "--json" => a.json = true,
            "--scale" => a.scale = value()?.parse().map_err(|e| format!("--scale: {e}"))?,
            "--size" => {
                let v = value()?;
                let (w, h) = v.split_once('x').ok_or("--size wants WxH")?;
                a.size = Size {
                    w: w.parse().map_err(|e| format!("--size: {e}"))?,
                    h: h.parse().map_err(|e| format!("--size: {e}"))?,
                };
            }
            "-h" | "--help" => return Err(String::new()),
            _ if a.preset.as_os_str().is_empty() => a.preset = arg.into(),
            _ => return Err(format!("unexpected argument {arg}")),
        }
    }
    if a.preset.as_os_str().is_empty() {
        return Err(String::new());
    }
    Ok(a)
}

/// Write `pixels` as RGB PNG, each pixel enlarged to `scale`×`scale`.
fn write_png(path: &PathBuf, size: Size, pixels: &[Px], scale: u32) -> Result<(), String> {
    let scale = scale.max(1);
    let file = File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut enc = png::Encoder::new(BufWriter::new(file), size.w * scale, size.h * scale);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let mut rgb = Vec::with_capacity(pixels.len() * 3 * (scale * scale) as usize);
    for row in pixels.chunks(size.w as usize) {
        let line: Vec<u8> = row
            .iter()
            .flat_map(|p| std::iter::repeat_n([p.r(), p.g(), p.b()], scale as usize).flatten())
            .collect();
        for _ in 0..scale {
            rgb.extend_from_slice(&line);
        }
    }
    enc.write_header()
        .and_then(|mut w| w.write_image_data(&rgb))
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn run(a: &Args) -> Result<(), String> {
    let bytes = std::fs::read(&a.preset).map_err(|e| format!("{}: {e}", a.preset.display()))?;
    let err = |e: &dyn std::fmt::Display| format!("{}: {e}", a.preset.display());
    let doc: rvs_preset::PresetDoc = if a
        .preset
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("json"))
    {
        serde_json::from_slice(&bytes).map_err(|e| err(&e))?
    } else {
        rvs_effects::legacy::preset_doc(&rvs_preset::legacy::parse(&bytes).map_err(|e| err(&e))?)
    };
    if a.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    let assets = rvs_engine::assets::Assets::for_preset(&a.preset);
    let mut player =
        CpuPlayer::with_assets(&doc, a.size, true, &assets).map_err(|e| e.to_string())?;
    let mut missing: BTreeMap<&str, usize> = BTreeMap::new();
    for key in player.missing() {
        *missing.entry(key).or_default() += 1;
    }
    for (key, n) in &missing {
        eprintln!("not ported yet (no-op): {key} ×{n}");
    }
    let mut signal = TestSignal::new(a.bpm);
    let dt = 1.0 / a.fps;
    for f in 0..a.frames.max(1) {
        let t = f64::from(f) * dt;
        player.step(&signal.frame(t), t, dt);
    }
    let size = player.size();
    let last = player
        .step(
            &signal.frame(f64::from(a.frames) * dt),
            f64::from(a.frames) * dt,
            dt,
        )
        .to_vec();
    write_png(&a.png, size, &last, a.scale)?;
    eprintln!(
        "wrote {} ({}×{}, frame {})",
        a.png.display(),
        size.w,
        size.h,
        a.frames + 1
    );
    Ok(())
}

fn main() -> ExitCode {
    match parse_args() {
        Ok(a) => match run(&a) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("rvs-headless: {e}");
                ExitCode::FAILURE
            }
        },
        Err(e) => {
            if !e.is_empty() {
                eprintln!("rvs-headless: {e}");
            }
            eprintln!(
                "usage: rvs-headless preset.avs [--frames N] [--size WxH] [--fps F] [--bpm B] [--png out.png] [--scale N] [--json]"
            );
            ExitCode::FAILURE
        }
    }
}
