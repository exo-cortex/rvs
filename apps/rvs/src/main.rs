//! rvs — the windowed player. For now a live viewer for the CPU renderer;
//! the schema-driven editor comes in P2.
//!
//! ```text
//! rvs [preset.avs | preset.json] [--bpm 120]
//!     drop a preset file on the window to load it
//!     Space: pause   R: reload   1/2/4: render at full, half, quarter resolution
//!     P: show/hide the playlist
//! ```
//!
//! The playlist is filled remotely (`rvs-ctl`, the MCP server `rvs-mcp`)
//! through a Unix socket (`rvs_remote::socket_path`): an assistant adds
//! presets with a note on what to look at; click an entry to play it.
//!
//! Audio is the synthetic test signal (`rvs-audio`) until capture exists.
//! Effects that aren't ported yet run as no-ops; the top bar counts them.

use std::path::{Path, PathBuf};
use std::time::Instant;

use eframe::egui;
use rvs_audio::TestSignal;
use rvs_core::Size;
use rvs_engine::cpu::CpuPlayer;
use rvs_preset::PresetDoc;
use rvs_remote::{Item, Pending, Reply, Request};

fn load_doc(path: &Path) -> Result<PresetDoc, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("json"))
    {
        serde_json::from_slice(&bytes).map_err(|e| e.to_string())
    } else {
        let preset = rvs_preset::legacy::parse(&bytes).map_err(|e| e.to_string())?;
        Ok(rvs_effects::legacy::preset_doc(&preset))
    }
}

struct Viewer {
    path: Option<PathBuf>,
    player: Option<CpuPlayer>,
    missing: Vec<String>,
    error: Option<String>,
    signal: TestSignal,
    start: Instant,
    last_frame: Instant,
    seconds: f64,
    paused: bool,
    /// Render resolution as a fraction of the window: 1, 2 or 4.
    divisor: u32,
    fps: f64,
    beat_flash: f32,
    texture: Option<egui::TextureHandle>,
    remote: Option<std::sync::mpsc::Receiver<Pending>>,
    remote_status: String,
    playlist: Vec<Item>,
    /// Playing entry of the playlist (None when loaded otherwise).
    current: Option<usize>,
    show_playlist: bool,
}

impl Viewer {
    fn new(path: Option<PathBuf>, bpm: f64) -> Self {
        let mut v = Viewer {
            path: None,
            player: None,
            missing: Vec::new(),
            error: None,
            signal: TestSignal::new(bpm),
            start: Instant::now(),
            last_frame: Instant::now(),
            seconds: 0.0,
            paused: false,
            divisor: 2,
            fps: 0.0,
            beat_flash: 0.0,
            texture: None,
            remote: None,
            remote_status: String::new(),
            playlist: Vec::new(),
            current: None,
            show_playlist: true,
        };
        match rvs_remote::listen() {
            Ok(rx) => {
                v.remote = Some(rx);
                v.remote_status = format!("listening on {}", rvs_remote::socket_path().display());
            }
            Err(e) => v.remote_status = e,
        }
        if let Some(p) = path {
            v.load(p);
        }
        v
    }

    fn load(&mut self, path: PathBuf) {
        let size = self
            .player
            .as_ref()
            .map_or(Size { w: 320, h: 240 }, CpuPlayer::size);
        match load_doc(&path).and_then(|doc| {
            let assets = rvs_engine::assets::Assets::for_preset(&path);
            CpuPlayer::with_assets(&doc, size, true, &assets).map_err(|e| e.to_string())
        }) {
            Ok(player) => {
                let mut missing: Vec<String> =
                    player.missing().into_iter().map(str::to_owned).collect();
                missing.sort();
                missing.dedup();
                self.missing = missing;
                self.player = Some(player);
                self.error = None;
                self.start = Instant::now();
                self.seconds = 0.0;
            }
            Err(e) => self.error = Some(format!("{}: {e}", path.display())),
        }
        self.path = Some(path);
    }

    /// A doc from the editor: rebuilt on every edit, time keeps running.
    fn live(&mut self, doc: &serde_json::Value, base: Option<&str>, label: String) -> Reply {
        let size = self
            .player
            .as_ref()
            .map_or(Size { w: 320, h: 240 }, CpuPlayer::size);
        let built = serde_json::from_value::<PresetDoc>(doc.clone())
            .map_err(|e| e.to_string())
            .and_then(|doc| {
                let assets = base.map_or_else(rvs_engine::assets::Assets::builtin, |b| {
                    rvs_engine::assets::Assets::for_preset(Path::new(b))
                });
                CpuPlayer::with_assets(&doc, size, true, &assets).map_err(|e| e.to_string())
            });
        match built {
            Ok(player) => {
                let mut missing: Vec<String> =
                    player.missing().into_iter().map(str::to_owned).collect();
                missing.sort();
                missing.dedup();
                self.missing = missing;
                self.player = Some(player);
                self.error = None;
                self.path = Some(PathBuf::from(label));
                self.current = None;
                self.reply(true, "live")
            }
            Err(e) => {
                self.error = Some(format!("{label}: {e}"));
                self.reply(false, e)
            }
        }
    }

    fn play(&mut self, index: usize) -> Result<(), String> {
        let item = self
            .playlist
            .get(index)
            .ok_or_else(|| format!("no entry {index}"))?;
        let path = PathBuf::from(&item.path);
        self.load(path);
        self.current = Some(index);
        self.error.clone().map_or(Ok(()), Err)
    }

    fn reply(&self, ok: bool, message: impl Into<String>) -> Reply {
        Reply {
            ok,
            message: message.into(),
            items: self.playlist.clone(),
            current: self.current,
            playing: self.path.as_ref().map(|p| p.display().to_string()),
            missing: self.missing.clone(),
            fps: Some(self.fps),
        }
    }

    fn handle(&mut self, request: Request) -> Reply {
        match request {
            Request::Add { path, note, play } => {
                if !Path::new(&path).is_file() {
                    return self.reply(false, format!("not a file: {path}"));
                }
                let added = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs());
                self.playlist.push(Item { path, note, added });
                self.show_playlist = true;
                let index = self.playlist.len() - 1;
                if play {
                    match self.play(index) {
                        Ok(()) => self.reply(true, format!("added and playing entry {index}")),
                        Err(e) => self.reply(false, e),
                    }
                } else {
                    self.reply(true, format!("added entry {index}"))
                }
            }
            Request::List | Request::Status => self.reply(true, ""),
            Request::Play { index } => match self.play(index) {
                Ok(()) => self.reply(true, format!("playing entry {index}")),
                Err(e) => self.reply(false, e),
            },
            Request::Remove { index } => {
                if index >= self.playlist.len() {
                    return self.reply(false, format!("no entry {index}"));
                }
                self.playlist.remove(index);
                self.current = match self.current {
                    Some(c) if c == index => None,
                    Some(c) if c > index => Some(c - 1),
                    c => c,
                };
                self.reply(true, format!("removed entry {index}"))
            }
            Request::Clear => {
                self.playlist.clear();
                self.current = None;
                self.reply(true, "cleared")
            }
            Request::Live { doc, base, label } => self.live(&doc, base.as_deref(), label),
        }
    }

    fn playlist_panel(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.strong(format!("Playlist ({})", self.playlist.len()));
            if !self.playlist.is_empty() && ui.small_button("clear").clicked() {
                self.playlist.clear();
                self.current = None;
            }
        });
        ui.small(&self.remote_status);
        ui.separator();
        let mut play = None;
        let mut remove = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            for (i, item) in self.playlist.iter().enumerate() {
                let name = Path::new(&item.path)
                    .file_name()
                    .map_or_else(|| item.path.clone(), |n| n.to_string_lossy().into_owned());
                ui.horizontal(|ui| {
                    let label = ui
                        .selectable_label(self.current == Some(i), format!("{i}. {name}"))
                        .on_hover_text(&item.path);
                    if label.clicked() {
                        play = Some(i);
                    }
                    if ui.small_button("×").on_hover_text("remove").clicked() {
                        remove = Some(i);
                    }
                });
                if let Some(note) = &item.note {
                    ui.add(egui::Label::new(egui::RichText::new(note).small().weak()).wrap());
                }
                ui.add_space(4.0);
            }
        });
        if let Some(i) = play {
            let _ = self.play(i);
        }
        if let Some(i) = remove {
            let _ = self.handle(Request::Remove { index: i });
        }
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let name = self
                .path
                .as_ref()
                .and_then(|p| p.file_name())
                .map_or("drop a preset (.avs or .json) here".into(), |n| {
                    n.to_string_lossy().into_owned()
                });
            ui.strong(name);
            ui.separator();
            ui.label(format!("{:.0} fps", self.fps));
            if let Some(p) = &self.player {
                ui.label(format!("{}×{}", p.size().w, p.size().h));
            }
            ui.separator();
            for d in [1, 2, 4] {
                let label = if d == 1 {
                    "full".to_owned()
                } else {
                    format!("1/{d}")
                };
                if ui.selectable_label(self.divisor == d, label).clicked() {
                    self.divisor = d;
                }
            }
            ui.separator();
            let beat = egui::Color32::from_gray((60.0 + 195.0 * self.beat_flash) as u8);
            ui.colored_label(beat, "● beat");
            if self.paused {
                ui.label("paused");
            }
            if !self.missing.is_empty() {
                ui.separator();
                ui.label(format!(
                    "{} effect types not ported (no-op)",
                    self.missing.len()
                ))
                .on_hover_text(self.missing.join("\n"));
            }
        });
        if let Some(e) = &self.error {
            ui.colored_label(egui::Color32::LIGHT_RED, e);
        }
    }
}

impl eframe::App for Viewer {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if let Some(path) = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .find(|p| !p.as_os_str().is_empty())
        }) {
            self.load(path);
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Space)) {
            self.paused = !self.paused;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::R))
            && let Some(p) = self.path.clone()
        {
            self.load(p);
        }
        for (key, d) in [
            (egui::Key::Num1, 1),
            (egui::Key::Num2, 2),
            (egui::Key::Num4, 4),
        ] {
            if ctx.input(|i| i.key_pressed(key)) {
                self.divisor = d;
            }
        }

        let pending: Vec<Pending> = self
            .remote
            .as_ref()
            .map(|rx| rx.try_iter().collect())
            .unwrap_or_default();
        for p in pending {
            let reply = self.handle(p.request);
            let _ = p.reply.send(reply);
        }
        if ctx.input(|i| i.key_pressed(egui::Key::P)) {
            self.show_playlist = !self.show_playlist;
        }

        egui::Panel::top("bar").show(ui, |ui| self.top_bar(ui));
        if self.show_playlist {
            egui::Panel::right("playlist")
                .resizable(true)
                .default_size(260.0)
                .show(ui, |ui| self.playlist_panel(ui));
        }

        let rect = ui.available_rect_before_wrap();
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f64();
        self.last_frame = now;
        self.fps = self.fps * 0.9 + 0.1 / dt.max(1e-6);
        self.beat_flash = (self.beat_flash - dt as f32 * 4.0).max(0.0);

        if let Some(player) = &mut self.player {
            let ppp = ctx.pixels_per_point();
            let size = Size {
                w: ((rect.width() * ppp) as u32 / self.divisor).clamp(16, 1920),
                h: ((rect.height() * ppp) as u32 / self.divisor).clamp(16, 1080),
            };
            player.resize(size);
            if !self.paused {
                self.seconds = now.duration_since(self.start).as_secs_f64();
                let audio = self.signal.frame(self.seconds);
                if audio.beat {
                    self.beat_flash = 1.0;
                }
                let pixels = player.step(&audio, self.seconds, dt);
                let rgb: Vec<u8> = pixels.iter().flat_map(|p| [p.r(), p.g(), p.b()]).collect();
                let image = egui::ColorImage::from_rgb([size.w as usize, size.h as usize], &rgb);
                match &mut self.texture {
                    Some(t) => t.set(image, egui::TextureOptions::NEAREST),
                    None => {
                        self.texture =
                            Some(ctx.load_texture("frame", image, egui::TextureOptions::NEAREST));
                    }
                }
            }
            if let Some(t) = &self.texture {
                let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                ui.painter().image(t.id(), rect, uv, egui::Color32::WHITE);
            }
        }
        ctx.request_repaint();
    }
}

fn main() -> eframe::Result {
    let mut path = None;
    let mut bpm = 120.0;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == "--bpm" {
            bpm = args.next().and_then(|v| v.parse().ok()).unwrap_or(bpm);
        } else {
            path = Some(PathBuf::from(a));
        }
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([960.0, 600.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native(
        "rvs",
        options,
        Box::new(move |_cc| Ok(Box::new(Viewer::new(path, bpm)))),
    )
}
