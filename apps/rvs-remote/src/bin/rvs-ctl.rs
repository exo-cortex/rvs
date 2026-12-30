//! Control the running viewer from the command line.
//!
//! ```text
//! rvs-ctl add <preset> [--note "what to look at"] [--play]
//! rvs-ctl list | status | clear
//! rvs-ctl play <n> | remove <n>
//! ```

use std::process::ExitCode;

use rvs_remote::{Request, describe, send};

fn usage() -> ExitCode {
    eprintln!(
        "usage: rvs-ctl add <preset> [--note TEXT] [--play] | list | status | clear | play <n> | remove <n>"
    );
    ExitCode::FAILURE
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let index = |i: usize| args.get(i).and_then(|s| s.parse().ok());
    let request = match args.first().map(String::as_str) {
        Some("add") => {
            let Some(path) = args.get(1) else {
                return usage();
            };
            let path = std::fs::canonicalize(path)
                .map_or_else(|_| path.clone(), |p| p.display().to_string());
            let note = args
                .iter()
                .position(|a| a == "--note")
                .and_then(|i| args.get(i + 1))
                .cloned();
            Request::Add {
                path,
                note,
                play: args.iter().any(|a| a == "--play"),
            }
        }
        Some("list") => Request::List,
        Some("status") => Request::Status,
        Some("clear") => Request::Clear,
        Some("play") => match index(1) {
            Some(index) => Request::Play { index },
            None => return usage(),
        },
        Some("remove") => match index(1) {
            Some(index) => Request::Remove { index },
            None => return usage(),
        },
        _ => return usage(),
    };
    match send(&request) {
        Ok(reply) => {
            print!("{}", describe(&reply));
            if reply.ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
