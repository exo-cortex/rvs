//! Differential test: rvs-eel against vis_avs' WDL-EEL2 (32-bit x86 only).
//!
//! ```text
//! cargo run --release -p preset-stats --bin eel-oracle --target i686-unknown-linux-gnu -- <dir|file>...
//!     one child process per preset (WDL-EEL2 keeps regs and rand() in process-wide
//!     statics), Markdown report on stdout
//! … -- --expr 'x = 1/0; y /= 0'
//!     run one snippet in both and print every variable
//! ```
//!
//! Per effect instance both sides get their own VM, identical inputs (`i`, `v`,
//! `x`, `y`, … and fixed non-silent audio), and run init, frame, Movement
//! code, beat, then point three times. After every run all variables and
//! `reg00..99` are compared; the first difference ends that preset.

use std::process::ExitCode;

#[cfg(not(target_arch = "x86"))]
fn main() -> ExitCode {
    eprintln!("eel-oracle needs the 32-bit build: add --target i686-unknown-linux-gnu");
    ExitCode::FAILURE
}

#[cfg(target_arch = "x86")]
fn main() -> ExitCode {
    oracle::main()
}

#[cfg(target_arch = "x86")]
mod oracle {
    use std::collections::BTreeMap;
    use std::io::Read;
    use std::path::PathBuf;
    use std::process::{Command, ExitCode, Stdio};
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use preset_stats::{Block, Dedupe, eel_blocks, preset_files};
    use rvs_core::audio::{LEGACY_LEN, LegacyVisData};
    use rvs_core::frame::Globals;
    use rvs_core::types::EelNum;
    use rvs_eel::{Host, Vm};
    use rvs_oracle::eel::{self, CPreset};
    use rvs_preset::legacy;

    const TIME_MS: f64 = 1234.0;
    const TIMEOUT: Duration = Duration::from_secs(20);

    pub(super) fn main() -> ExitCode {
        let args: Vec<String> = std::env::args().skip(1).collect();
        match args.first().map(String::as_str) {
            Some("--expr") => expr(args.get(1).map_or("", String::as_str)),
            Some("--preset") => {
                println!("{}", compare_preset(&PathBuf::from(&args[1])));
                ExitCode::SUCCESS
            }
            Some(_) => drive(&args.iter().map(PathBuf::from).collect::<Vec<_>>()),
            None => {
                eprintln!("usage: eel-oracle <dir|file>... | --expr CODE");
                ExitCode::FAILURE
            }
        }
    }

    /// Deterministic, non-silent audio for both sides.
    fn audio() -> ([u8; 2 * 2 * LEGACY_LEN], LegacyVisData) {
        let mut bytes = [0u8; 2 * 2 * LEGACY_LEN];
        let mut vis = LegacyVisData::default();
        for c in 0..2 {
            for i in 0..LEGACY_LEN {
                let spec = ((i * 7 + c * 50) % 256) as u8;
                let wave = ((i * 13 + c * 90) % 256) as u8;
                bytes[c * LEGACY_LEN + i] = spec;
                bytes[2 * LEGACY_LEN + c * LEGACY_LEN + i] = wave;
                vis.spectrum[c][i] = spec;
                vis.waveform[c][i] = wave.cast_signed();
            }
        }
        (bytes, vis)
    }

    struct TestHost(LegacyVisData);

    impl Host for TestHost {
        fn visdata(&self) -> &LegacyVisData {
            &self.0
        }
        fn time_ms(&self) -> EelNum {
            TIME_MS
        }
    }

    fn close(a: EelNum, b: EelNum) -> bool {
        #[expect(clippy::float_cmp, reason = "exact match first, incl. infinities")]
        let same = a == b;
        same || (a.is_nan() && b.is_nan()) || (a - b).abs() <= 1e-6 * a.abs().max(b.abs()).max(1.0)
    }

    fn expr(code: &str) -> ExitCode {
        let (bytes, vis) = audio();
        eel::set_audio(&bytes, TIME_MS);
        let preset = CPreset::new();
        let vis_vm = preset.vm();
        let vis_code = vis_vm.compile(code.as_bytes());
        vis_code.run();
        let mut vm = Vm::new();
        let rvs_code = vm.compile(code.as_bytes());
        vm.run(&rvs_code, &mut Globals::default(), &mut TestHost(vis));
        for s in &rvs_code.program.segments {
            if let Err(e) = &s.code {
                println!(
                    "rvs drops `{}`: {e}",
                    String::from_utf8_lossy(&code.as_bytes()[s.start..s.end])
                );
            }
        }
        let vars: BTreeMap<_, _> = vm.variables().map(|(n, v)| (n.to_string(), v)).collect();
        println!("| var | rvs | vis_avs |\n|---|---|---|");
        for (name, r) in vars {
            let c = vis_vm.get(&name);
            let mark = if close(r, c) { "" } else { "  ≠" };
            println!("| {name} | {r:?} | {c:?}{mark} |");
        }
        ExitCode::SUCCESS
    }

    /// Inputs set on both sides before run number `k`.
    #[expect(clippy::cast_precision_loss, reason = "small step counter")]
    fn inputs(k: usize) -> [(&'static str, EelNum); 9] {
        let kf = k as EelNum;
        [
            ("i", (k % 5) as EelNum / 4.0),
            ("v", 0.25 * (kf + 1.0).sin()),
            ("x", (kf * 0.7).cos()),
            ("y", (kf * 1.3).sin()),
            ("d", 0.2 + 0.1 * (k % 3) as EelNum),
            ("r", 0.5 * kf),
            ("b", (k % 2) as EelNum),
            ("w", 320.0),
            ("h", 240.0),
        ]
    }

    /// One line: `OK`, `SKIP …`, `NOCODE` or `MISMATCH\teffect\tfield\trun\tvar\trvs\tvis_avs`.
    fn compare_preset(path: &PathBuf) -> String {
        let Ok(bytes) = std::fs::read(path) else {
            return "SKIP unreadable".into();
        };
        let Ok(preset) = legacy::parse(&bytes) else {
            return "SKIP not a preset".into();
        };
        let (blocks, avstrans) = eel_blocks(&preset);
        if avstrans {
            return "SKIP avs-trans".into();
        }
        if blocks.iter().all(|b| b.code.is_empty()) {
            return "NOCODE".into();
        }
        let (audio_bytes, vis) = audio();
        eel::set_audio(&audio_bytes, TIME_MS);
        let mut host = TestHost(vis);
        let mut globals = Globals::default();
        let cpreset = CPreset::new();
        let mut i = 0;
        while i < blocks.len() {
            let instance = blocks[i].instance;
            let fields: Vec<&Block> = blocks[i..]
                .iter()
                .take_while(|b| b.instance == instance)
                .collect();
            i += fields.len();
            let mut vm = Vm::new();
            let cvm = cpreset.vm();
            let order = [
                ("init", 1),
                ("frame", 1),
                ("code", 1),
                ("beat", 1),
                ("point", 3),
            ];
            let mut steps = Vec::new();
            for (field, times) in order {
                if let Some(b) = fields.iter().find(|b| b.field == field) {
                    steps.push((b, vm.compile(&b.code), cvm.compile(&b.code), times));
                }
            }
            let mut k = 0;
            for (block, rcode, ccode, times) in &steps {
                for _ in 0..*times {
                    for (name, value) in inputs(k) {
                        let id = vm.var(name);
                        vm.set(id, value);
                        cvm.set(name, value);
                    }
                    vm.run(rcode, &mut globals, &mut host);
                    ccode.run();
                    let diff = vm
                        .variables()
                        .map(|(n, r)| (n.to_string(), r, cvm.get(n)))
                        .chain(
                            globals
                                .reg
                                .iter()
                                .zip(eel::regs())
                                .enumerate()
                                .map(|(n, (&r, c))| (format!("reg{n:02}"), r, c)),
                        )
                        .filter(|(_, r, c)| !close(*r, *c))
                        .min_by(|a, b| a.0.cmp(&b.0));
                    if let Some((name, r, c)) = diff {
                        return format!(
                            "MISMATCH\t{}\t{}\t{k}\t{name}\t{r:?}\t{c:?}",
                            block.effect, block.field
                        );
                    }
                    k += 1;
                }
            }
        }
        "OK".into()
    }

    /// Run every preset in a child process, in parallel.
    fn drive(roots: &[PathBuf]) -> ExitCode {
        let Ok(me) = std::env::current_exe() else {
            return ExitCode::FAILURE;
        };
        let mut seen = Dedupe::default();
        let paths: Vec<PathBuf> = preset_files(roots)
            .into_iter()
            .filter(|p| std::fs::read(p).is_ok_and(|b| seen.first_time(&b)))
            .collect();
        let queue = Mutex::new(paths.iter());
        let results = Mutex::new(Vec::new());
        let started = Instant::now();
        let workers = std::thread::available_parallelism().map_or(4, usize::from);
        std::thread::scope(|s| {
            for _ in 0..workers {
                s.spawn(|| {
                    // The guard is consumed by the closure: the queue is unlocked during the run.
                    while let Some(path) = queue.lock().ok().and_then(|mut q| q.next()) {
                        let line = run_child(&me, path);
                        if let Ok(mut r) = results.lock() {
                            r.push((path.display().to_string(), line));
                        }
                    }
                });
            }
        });
        let mut results = results.into_inner().unwrap_or_default();
        results.sort();
        report(&results, started.elapsed());
        ExitCode::SUCCESS
    }

    fn run_child(me: &PathBuf, path: &PathBuf) -> String {
        let Ok(mut child) = Command::new(me)
            .arg("--preset")
            .arg(path)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        else {
            return "CRASH spawn failed".into();
        };
        let t = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    let mut out = String::new();
                    if let Some(mut o) = child.stdout.take() {
                        let _ = o.read_to_string(&mut out);
                    }
                    let out = out.trim().to_string();
                    return if status.success() && !out.is_empty() {
                        out
                    } else {
                        format!("CRASH {status}")
                    };
                }
                Ok(None) if t.elapsed() > TIMEOUT => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return "TIMEOUT".into();
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(2)),
                Err(e) => return format!("CRASH {e}"),
            }
        }
    }

    fn report(results: &[(String, String)], elapsed: Duration) {
        let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
        let mut by_field: BTreeMap<String, usize> = BTreeMap::new();
        let mut by_var: BTreeMap<String, usize> = BTreeMap::new();
        for (_, line) in results {
            let kind = line.split([' ', '\t']).next().unwrap_or("").to_string();
            *kinds.entry(kind).or_default() += 1;
            let f: Vec<&str> = line.split('\t').collect();
            if f[0] == "MISMATCH" && f.len() == 7 {
                *by_field.entry(format!("`{}` {}", f[1], f[2])).or_default() += 1;
                *by_var.entry(f[4].to_string()).or_default() += 1;
            }
        }
        println!("# EEL oracle: rvs-eel vs vis_avs WDL-EEL2\n");
        println!(
            "{} presets in {:.0} s\n",
            results.len(),
            elapsed.as_secs_f64()
        );
        println!("| result | presets |\n|---|---:|");
        for (k, n) in &kinds {
            println!("| {k} | {n} |");
        }
        for (title, map) in [
            ("First mismatch by effect and field", &by_field),
            ("First mismatching variable", &by_var),
        ] {
            println!("\n## {title}\n\n| | presets |\n|---|---:|");
            let mut rows: Vec<_> = map.iter().collect();
            rows.sort_by(|a, b| b.1.cmp(a.1));
            for (k, n) in rows.iter().take(30) {
                println!("| {k} | {n} |");
            }
        }
        println!(
            "\n## Examples\n\n| preset | effect | field | run | var | rvs | vis_avs |\n|---|---|---|---:|---|---|---|"
        );
        for (path, line) in results
            .iter()
            .filter(|(_, l)| l.starts_with("MISMATCH"))
            .take(60)
        {
            let f: Vec<&str> = line.split('\t').collect();
            let name = path.rsplit('/').next().unwrap_or(path);
            println!("| {name} | {} |", f[1..].join(" | "));
        }
        for (path, line) in results
            .iter()
            .filter(|(_, l)| l.starts_with("CRASH") || l.starts_with("TIMEOUT"))
        {
            println!("* {line}: `{path}`");
        }
    }
}
