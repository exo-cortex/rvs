//! Remote control of the running viewer (`rvs`): a temporary playlist that
//! tools (`rvs-ctl`, the MCP server `rvs-mcp`) fill and activate.
//!
//! ```text
//! rvs-mcp / rvs-ctl ──► Unix socket ($RVS_SOCKET, else ~/.mcp_sockets/rvs.sock) ──► viewer
//!                       one JSON request line, one JSON reply line per connection
//! ```

use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::mpsc;

use serde::{Deserialize, Serialize};

/// What a client asks the viewer.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Request {
    /// Append a preset; `play` also switches to it.
    Add {
        path: String,
        note: Option<String>,
        play: bool,
    },
    List,
    /// Play entry `index` (0-based).
    Play {
        index: usize,
    },
    Remove {
        index: usize,
    },
    Clear,
    /// What is playing, missing effects, frame rate.
    Status,
    /// Play a preset document sent inline (the editor's live doc), outside
    /// the playlist. `base`: the preset's file, for assets next to it.
    Live {
        doc: serde_json::Value,
        base: Option<String>,
        label: String,
    },
}

/// One playlist entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Item {
    pub path: String,
    pub note: Option<String>,
    /// Seconds since the Unix epoch when it was added.
    pub added: u64,
}

/// The viewer's answer.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Reply {
    pub ok: bool,
    pub message: String,
    pub items: Vec<Item>,
    /// Index of the playing entry, if it came from the playlist.
    pub current: Option<usize>,
    pub playing: Option<String>,
    pub missing: Vec<String>,
    pub fps: Option<f64>,
}

impl Reply {
    pub fn error(message: impl Into<String>) -> Self {
        Reply {
            ok: false,
            message: message.into(),
            ..Reply::default()
        }
    }
}

/// `$RVS_SOCKET` if set, else `~/.mcp_sockets/rvs.sock`: the directory
/// shared with a sandboxed assistant (Claude Code runs inside bwrap and sees
/// neither `$XDG_RUNTIME_DIR` nor `/tmp` of the host).
pub fn socket_path() -> PathBuf {
    if let Some(p) = std::env::var_os("RVS_SOCKET") {
        return PathBuf::from(p);
    }
    let home = std::env::var_os("HOME").map_or_else(|| PathBuf::from("/tmp"), PathBuf::from);
    home.join(".mcp_sockets").join("rvs.sock")
}

/// Send one request to the running viewer.
pub fn send(req: &Request) -> Result<Reply, String> {
    send_to(&socket_path(), req)
}

/// [`send`] to a given socket.
pub fn send_to(path: &std::path::Path, req: &Request) -> Result<Reply, String> {
    let mut stream = UnixStream::connect(path)
        .map_err(|e| format!("no viewer at {}: {e} (is `rvs` running?)", path.display()))?;
    let mut line = serde_json::to_string(req).map_err(|e| e.to_string())?;
    line.push('\n');
    stream
        .write_all(line.as_bytes())
        .map_err(|e| e.to_string())?;
    let mut answer = String::new();
    BufReader::new(stream)
        .read_line(&mut answer)
        .map_err(|e| e.to_string())?;
    serde_json::from_str(&answer).map_err(|e| format!("bad reply: {e}"))
}

/// A request waiting for the viewer's answer.
#[derive(Debug)]
pub struct Pending {
    pub request: Request,
    pub reply: mpsc::Sender<Reply>,
}

/// Listen on the socket in a background thread; requests arrive on the
/// returned channel and are answered through [`Pending::reply`]. A stale
/// socket file is replaced; if another viewer is listening, nothing is
/// started (`Err`).
pub fn listen() -> Result<mpsc::Receiver<Pending>, String> {
    listen_at(&socket_path())
}

/// [`listen`] on a given socket.
pub fn listen_at(path: &std::path::Path) -> Result<mpsc::Receiver<Pending>, String> {
    if UnixStream::connect(path).is_ok() {
        return Err(format!("another viewer is listening on {}", path.display()));
    }
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::remove_file(path);
    let listener = UnixListener::bind(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let tx = tx.clone();
            std::thread::spawn(move || serve(&stream, &tx));
        }
    });
    Ok(rx)
}

fn serve(stream: &UnixStream, tx: &mpsc::Sender<Pending>) {
    let mut line = String::new();
    let mut reader = BufReader::new(stream);
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let reply = match serde_json::from_str::<Request>(&line) {
        Ok(request) => {
            let (reply_tx, reply_rx) = mpsc::channel();
            if tx
                .send(Pending {
                    request,
                    reply: reply_tx,
                })
                .is_err()
            {
                return;
            }
            reply_rx
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap_or_else(|_| Reply::error("viewer did not answer"))
        }
        Err(e) => Reply::error(format!("bad request: {e}")),
    };
    if let Ok(mut s) = serde_json::to_string(&reply) {
        s.push('\n');
        let _ = (&*stream).write_all(s.as_bytes());
    }
}

/// A short human-readable view of a reply (for rvs-ctl and the MCP tools).
pub fn describe(reply: &Reply) -> String {
    let mut out = String::new();
    if !reply.message.is_empty() {
        let _ = writeln!(out, "{}", reply.message);
    }
    if let Some(p) = &reply.playing {
        let _ = writeln!(out, "playing: {p}");
    }
    if let Some(fps) = reply.fps {
        let _ = writeln!(out, "fps: {fps:.0}");
    }
    if !reply.missing.is_empty() {
        let _ = writeln!(out, "not ported (no-op): {}", reply.missing.join(", "));
    }
    for (i, item) in reply.items.iter().enumerate() {
        let mark = if reply.current == Some(i) { '▶' } else { ' ' };
        let note = item
            .note
            .as_deref()
            .map(|n| format!(" — {n}"))
            .unwrap_or_default();
        let _ = writeln!(out, "{mark} {i}: {}{note}", item.path);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_reply_round_trip() {
        let sock =
            std::env::temp_dir().join(format!("rvs-remote-test-{}.sock", std::process::id()));
        let rx = listen_at(&sock).unwrap();
        std::thread::spawn(move || {
            for p in rx {
                let n = matches!(p.request, Request::Add { .. }) as usize;
                let _ = p.reply.send(Reply {
                    ok: true,
                    message: format!("got {n}"),
                    ..Reply::default()
                });
            }
        });
        let reply = send_to(
            &sock,
            &Request::Add {
                path: "/x.avs".into(),
                note: Some("look".into()),
                play: false,
            },
        )
        .unwrap();
        assert!(reply.ok);
        assert_eq!(reply.message, "got 1");
        let _ = std::fs::remove_file(sock);
    }
}
