//! rvs-tui — terminal preset editor; the rvs viewer renders live.
//!
//! ```text
//! rvs-tui preset.avs|preset.json [--theme dusk|paper|theme.json]
//!
//! arrows        navigate (Right: into children / a grid, Left: parent)
//! Shift+Left    to the parent, also from inside a grid     Esc: leave a grid
//! Home / End    first / last sibling
//! Space         effect on/off, toggle, next option
//! + / -         step a number or option     PgUp / PgDn: x10
//! Enter         edit text / code in $EDITOR
//! Ctrl+S        save as <name>.json         t: next theme      q: quit
//! ```
//!
//! `--dump 100x30 [--keys "Right Down Space"]` replays keys and prints one
//! frame as text instead (no terminal, no viewer; for tests and agents).
//!
//! Every edit sends the whole doc to the viewer (`rvs_remote::Request::Live`,
//! socket `~/.mcp_sockets/rvs.sock`). Plan: `wiki/modern/tui-editor.md`.

mod draw;
mod style;

use std::path::PathBuf;
use std::process::Command;

use anyhow::{Context, Result, bail};
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use rvs_editor::{Editor, Item, Key, ParamView};
use rvs_theme::{Role, Theme};
use rvs_tree_nav::{Layout, LayoutConfig, Nav, NavState, Outcome, Tree, Viewport};

use crate::style::role;

const LAYOUT: LayoutConfig = LayoutConfig {
    min_column: 12,
    max_column: 44,
    connector: 5,
    max_preview: 2,
};

struct App {
    editor: Editor,
    tree: Tree<Key, Item>,
    nav: NavState<Key>,
    theme: Theme,
    /// Cursor cell inside the grid widget.
    grid_cell: usize,
    status: String,
    /// Send edits to the viewer (off in `--dump`).
    live: bool,
    quit_armed: bool,
    quit: bool,
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let mut path = None;
    let mut theme = Theme::default();
    let mut dump = None;
    let mut keys = String::new();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--dump" => {
                let size = args.next().context("--dump needs WxH")?;
                let (w, h) = size.split_once('x').context("--dump needs WxH")?;
                dump = Some((w.parse::<u16>()?, h.parse::<u16>()?));
            }
            "--keys" => keys = args.next().context("--keys needs a list")?,
            "--theme" => {
                let t = args.next().context("--theme needs a name or a file")?;
                theme = match Theme::builtin(&t) {
                    Some(th) => th,
                    None => Theme::from_json(&std::fs::read_to_string(&t)?)?,
                };
            }
            "-h" | "--help" => {
                println!("rvs-tui preset.avs|preset.json [--theme dusk|paper|theme.json]");
                return Ok(());
            }
            _ => path = Some(PathBuf::from(a)),
        }
    }
    let Some(path) = path else {
        bail!("usage: rvs-tui preset.avs|preset.json [--theme dusk|paper|theme.json]");
    };
    let editor = Editor::open(&path).with_context(|| path.display().to_string())?;
    let mut app = App::new(editor, theme, dump.is_none());
    if let Some((w, h)) = dump {
        print!("{}", app.render_text(w, h, &keys)?);
        return Ok(());
    }
    app.send_live();

    let mut terminal = ratatui::init();
    let result = app.run(&mut terminal);
    ratatui::restore();
    result
}

impl App {
    fn new(editor: Editor, theme: Theme, live: bool) -> App {
        App {
            tree: editor.tree(),
            editor,
            nav: NavState::default(),
            theme,
            grid_cell: 0,
            status: String::new(),
            live,
            quit_armed: false,
            quit: false,
        }
    }

    /// `--dump`: replay `keys`, drawing after every key as the terminal
    /// does (layout freezes offsets), and return the last frame as text.
    fn render_text(&mut self, w: u16, h: u16, keys: &str) -> Result<String> {
        let area = Rect::new(0, 0, w, h);
        let mut buf = ratatui::buffer::Buffer::empty(area);
        self.draw(area, &mut buf);
        for token in keys.split_whitespace() {
            self.key(parse_key(token)?, None);
            buf.reset();
            self.draw(area, &mut buf);
        }
        let mut out = String::new();
        for y in 0..h {
            let line: String = (0..w).map(|x| buf[(x, y)].symbol()).collect();
            out.push_str(line.trim_end());
            out.push('\n');
        }
        Ok(out)
    }

    fn run(&mut self, terminal: &mut DefaultTerminal) -> Result<()> {
        while !self.quit {
            terminal.draw(|f| self.draw(f.area(), f.buffer_mut()))?;
            if let Event::Key(k) = event::read()?
                && k.kind == KeyEventKind::Press
            {
                self.key(k, Some(terminal));
            }
        }
        Ok(())
    }

    fn draw(&mut self, area: Rect, buf: &mut ratatui::buffer::Buffer) {
        if area.height < 3 {
            return;
        }
        let body = Rect::new(area.x, area.y + 1, area.width, area.height - 2);
        let layout: Layout = rvs_tree_nav::layout(
            &self.tree,
            &mut self.nav,
            Viewport {
                width: body.width,
                height: body.height,
            },
            &LAYOUT,
        );
        draw::View {
            tree: &self.tree,
            layout: &layout,
            theme: &self.theme,
            grid_cell: self.grid_cell,
        }
        .draw(body, buf);

        // title bar
        let bar = role(&self.theme, Role::StatusBar);
        let top = Rect::new(area.x, area.y, area.width, 1);
        buf.set_style(top, bar);
        let name = self
            .editor
            .path
            .as_ref()
            .and_then(|p| p.file_name())
            .map_or_else(|| "untitled".into(), |n| n.to_string_lossy().into_owned());
        let dirty = if self.editor.dirty { " *" } else { "" };
        let title = Line::from(vec![
            Span::styled(
                format!(" {name}{dirty} "),
                bar.patch(role(&self.theme, Role::Label)),
            ),
            Span::styled(format!("  {}", self.status), bar),
        ]);
        buf.set_line(top.x, top.y, &title, top.width);

        // help line
        let bottom = Rect::new(area.x, area.y + area.height - 1, area.width, 1);
        buf.set_style(bottom, bar);
        let key = bar.patch(role(&self.theme, Role::Key));
        let mut spans = Vec::new();
        for (k, what) in self.help(layout.cursor) {
            spans.push(Span::styled(format!(" {k}"), key));
            spans.push(Span::styled(format!(" {what} "), bar));
        }
        buf.set_line(bottom.x, bottom.y, &Line::from(spans), bottom.width);
    }

    fn help(&self, cursor: Option<usize>) -> Vec<(&'static str, &'static str)> {
        let mut h = Vec::new();
        if self.nav.inside() {
            h.extend([
                ("arrows", "cell"),
                ("+/-", "change"),
                ("S-Left/Esc", "leave"),
            ]);
            return h;
        }
        match cursor.map(|c| &self.tree.node(c).item) {
            Some(Item::Effect(_)) => h.push(("Space", "on/off")),
            Some(Item::Param(p)) => match &p.view {
                ParamView::Toggle(_) => h.push(("Space", "toggle")),
                ParamView::Choice { .. } => h.push(("Space/+/-", "option")),
                ParamView::Int(_) | ParamView::Float(_) => {
                    h.extend([("+/-", "step"), ("PgUp/PgDn", "x10")]);
                }
                ParamView::Code(_) | ParamView::Text(_) | ParamView::Resource(_) => {
                    h.push(("Enter", "$EDITOR"));
                }
                ParamView::Grid { .. } => h.push(("Right", "edit grid")),
                _ => {}
            },
            _ => {}
        }
        h.extend([("^S", "save"), ("t", "theme"), ("q", "quit")]);
        h
    }

    fn cursor_key(&mut self) -> Option<Key> {
        let ix = self.nav.cursor(&self.tree)?;
        Some(self.tree.node(ix).key.clone())
    }

    fn key(&mut self, k: KeyEvent, terminal: Option<&mut DefaultTerminal>) {
        let shift = k.modifiers.contains(KeyModifiers::SHIFT);
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        if !matches!(k.code, KeyCode::Char('q')) {
            self.quit_armed = false;
        }
        if self.nav.inside() {
            self.grid_key(k, shift);
            return;
        }
        let Some(key) = self.cursor_key() else {
            if matches!(k.code, KeyCode::Char('q')) || ctrl {
                self.quit = true;
            }
            return;
        };
        let edit = match k.code {
            KeyCode::Char('c') if ctrl => {
                self.quit = true;
                None
            }
            KeyCode::Char('s') if ctrl => {
                self.status = match self.editor.save_json() {
                    Ok(p) => format!("saved {}", p.display()),
                    Err(e) => format!("save failed: {e}"),
                };
                None
            }
            KeyCode::Char('q') => {
                if self.editor.dirty && !self.quit_armed {
                    self.quit_armed = true;
                    self.status = "unsaved changes: q again to quit, Ctrl+S to save".into();
                } else {
                    self.quit = true;
                }
                None
            }
            KeyCode::Char('t') => {
                let names: Vec<_> = Theme::builtin_names().collect();
                let i = names
                    .iter()
                    .position(|n| *n == self.theme.name)
                    .map_or(0, |i| i + 1);
                let name = names[i % names.len()];
                if let Some(t) = Theme::builtin(name) {
                    self.theme = t;
                }
                self.status = format!("theme {name}");
                None
            }
            KeyCode::Left if shift => self.nav_to(Nav::Parent),
            KeyCode::Up => self.nav_to(Nav::Up),
            KeyCode::Down => self.nav_to(Nav::Down),
            KeyCode::Left => self.nav_to(Nav::Left),
            KeyCode::Right => self.nav_to(Nav::Right),
            KeyCode::Home => self.nav_to(Nav::First),
            KeyCode::End => self.nav_to(Nav::Last),
            KeyCode::Char(' ') => Some(self.editor.toggle(&key)),
            KeyCode::Char('+' | '=') => Some(self.plus_minus(&key, 1)),
            KeyCode::Char('-') => Some(self.plus_minus(&key, -1)),
            KeyCode::PageUp => Some(self.editor.step(&key, 10)),
            KeyCode::PageDown => Some(self.editor.step(&key, -10)),
            KeyCode::Enter => match (self.editor.text(&key), terminal) {
                (Some(text), Some(terminal)) => Some(self.external_edit(&key, &text, terminal)),
                (Some(_), None) => None,
                (None, _) => self.nav_to(Nav::Right),
            },
            _ => None,
        };
        if let Some(result) = edit {
            self.after_edit(result);
        }
    }

    fn nav_to(&mut self, nav: Nav) -> Option<Result<(), rvs_editor::EditorError>> {
        if self.nav.apply(&self.tree, nav) == Outcome::Entered {
            self.grid_cell = 0;
        }
        None
    }

    fn plus_minus(&mut self, key: &Key, dir: i32) -> Result<(), rvs_editor::EditorError> {
        self.editor
            .step(key, dir)
            .or_else(|_| self.editor.cycle(key, dir > 0))
    }

    fn grid_key(&mut self, k: KeyEvent, shift: bool) {
        let Some(key) = self.cursor_key() else {
            return;
        };
        let Some(Item::Param(p)) = self.tree.find(&key).map(|ix| &self.tree.node(ix).item) else {
            self.nav.leave();
            return;
        };
        let ParamView::Grid { cols, values } = &p.view else {
            self.nav.leave();
            return;
        };
        let (cols, n) = (*cols, values.len());
        let c = self.grid_cell;
        let edit = match k.code {
            KeyCode::Left if shift => {
                self.nav.leave();
                None
            }
            KeyCode::Esc => {
                self.nav.leave();
                None
            }
            KeyCode::Left if c.is_multiple_of(cols) => {
                self.nav.leave();
                None
            }
            KeyCode::Left => {
                self.grid_cell -= 1;
                None
            }
            KeyCode::Right if c % cols + 1 < cols => {
                self.grid_cell += 1;
                None
            }
            KeyCode::Up if c >= cols => {
                self.grid_cell -= cols;
                None
            }
            KeyCode::Down if c + cols < n => {
                self.grid_cell += cols;
                None
            }
            KeyCode::Char('+' | '=') => Some(self.editor.step_cell(&key, c, 1)),
            KeyCode::Char('-') => Some(self.editor.step_cell(&key, c, -1)),
            KeyCode::PageUp => Some(self.editor.step_cell(&key, c, 10)),
            KeyCode::PageDown => Some(self.editor.step_cell(&key, c, -10)),
            _ => None,
        };
        if let Some(result) = edit {
            self.after_edit(result);
        }
    }

    fn after_edit(&mut self, result: Result<(), rvs_editor::EditorError>) {
        match result {
            Ok(()) => {
                self.tree = self.editor.tree();
                self.send_live();
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// Edit text in `$EDITOR` (default `vi`), terminal suspended meanwhile.
    fn external_edit(
        &mut self,
        key: &Key,
        text: &str,
        terminal: &mut DefaultTerminal,
    ) -> Result<(), rvs_editor::EditorError> {
        let file = std::env::temp_dir().join(format!("rvs-tui-{}.eel", std::process::id()));
        std::fs::write(&file, text)?;
        let editor = std::env::var("VISUAL")
            .or_else(|_| std::env::var("EDITOR"))
            .unwrap_or_else(|_| "vi".into());
        ratatui::restore();
        let status = Command::new("sh")
            .arg("-c")
            .arg(format!("{editor} \"$1\""))
            .arg("sh")
            .arg(&file)
            .status();
        *terminal = ratatui::init();
        let _ = terminal.clear();
        let new = std::fs::read_to_string(&file);
        let _ = std::fs::remove_file(&file);
        match (status, new) {
            (Ok(s), Ok(new)) if s.success() => {
                let new = new.strip_suffix('\n').unwrap_or(&new).to_owned();
                if new == text {
                    Ok(())
                } else {
                    self.editor.set_text(key, new)
                }
            }
            (Ok(s), _) => {
                self.status = format!("{editor} exited with {s}");
                Ok(())
            }
            (Err(e), _) => Err(e.into()),
        }
    }

    fn send_live(&mut self) {
        if !self.live {
            return;
        }
        let req = rvs_remote::Request::Live {
            doc: self.editor.doc_json(),
            base: self.editor.path.as_ref().map(|p| p.display().to_string()),
            label: self
                .editor
                .path
                .as_ref()
                .map_or_else(|| "rvs-tui".into(), |p| format!("rvs-tui: {}", p.display())),
        };
        self.status = match rvs_remote::send(&req) {
            Ok(r) if r.ok => "viewer: live".into(),
            Ok(r) => format!("viewer: {}", r.message),
            Err(_) => "viewer not running (start rvs to see the preset)".into(),
        };
    }
}

/// `Right`, `S-Left`, `Space`, `PgUp`, a single character, … (for `--keys`).
fn parse_key(token: &str) -> Result<KeyEvent> {
    let (shift, name) = token
        .strip_prefix("S-")
        .map_or((false, token), |rest| (true, rest));
    let code = match name {
        "Up" => KeyCode::Up,
        "Down" => KeyCode::Down,
        "Left" => KeyCode::Left,
        "Right" => KeyCode::Right,
        "Home" => KeyCode::Home,
        "End" => KeyCode::End,
        "PgUp" => KeyCode::PageUp,
        "PgDn" => KeyCode::PageDown,
        "Enter" => KeyCode::Enter,
        "Esc" => KeyCode::Esc,
        "Space" => KeyCode::Char(' '),
        _ => {
            let mut chars = name.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) => KeyCode::Char(c),
                _ => bail!("unknown key {token:?}"),
            }
        }
    };
    let mods = if shift {
        KeyModifiers::SHIFT
    } else {
        KeyModifiers::NONE
    };
    Ok(KeyEvent::new(code, mods))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/demo-superscope.json");
        App::new(Editor::open(&path).unwrap(), Theme::default(), false)
    }

    #[test]
    fn navigates_and_edits() {
        let text = app().render_text(100, 20, "Down Right").unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines[0].contains("demo-superscope.json"));
        // column 0, connector, the cursor's preview on the same row
        let row = lines
            .iter()
            .find(|l| l.contains("Set Render Mode"))
            .unwrap();
        assert!(row.contains("-+-"), "{text}");
        let mut a = app();
        a.render_text(100, 20, "Down Space").unwrap();
        assert!(a.editor.dirty);
        assert!(!a.editor.doc.nodes[0].enabled);
    }
}
