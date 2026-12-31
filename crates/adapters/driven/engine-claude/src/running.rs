//! What claude's own files in a worker's home say about the processes it runs.
//!
//! Claude keeps a file for each process it runs, `sessions/<pid>.json` in its configuration folder (the worker's home): the
//! number, the session, and `procStart`, the start of the process as the platform counts it (on Linux field 22 of
//! `/proc/<pid>/stat`). A killed claude leaves its file, so a file is a claim and not a proof; the number **and** `procStart`
//! together name the process, and whoever ends it checks both ([`engine_ports::RunningAgents`]).
//!
//! The keys are those of a real file read on 2026-12-26 (claude 2.1.358), tokens left out. A file whose number is not its
//! name, whose `procStart` is missing, or a name that is not `<number>.json` is an error: a program that has changed what
//! it writes must be noticed, not read as "nothing runs".
//!
//! One second kind is known: claude 2.1.358 (seen on 2026-12-30) writes `<number>.<64 lower-case hex digits>.key` beside the process
//! file, and a killed claude leaves both. It says nothing of a running process and holds a secret: it is passed over, and never
//! opened.

use std::path::Path;
use std::sync::Arc;

use engine_ports::{CannotTell, Leftover, RunningAgents};
use file_system::{Fs, Kind};
use surface_ports::Json;

/// Where claude keeps one file for each process, under its configuration folder.
pub const PROCESS_FILES: &str = "sessions";

/// Claude's own process files, read through `fs`.
#[derive(Clone, Debug)]
pub struct Processes {
    fs: Arc<dyn Fs>,
}

impl Processes {
    pub fn new(fs: Arc<dyn Fs>) -> Processes {
        Processes { fs }
    }
}

fn cannot(path: &Path, why: impl std::fmt::Display) -> CannotTell {
    CannotTell {
        path: path.display().to_string(),
        ext_err_txt: why.to_string(),
    }
}

/// The number a file's name says: `<digits>.json` and no other.
fn number_of(name: &str) -> Option<u32> {
    let digits = name.strip_suffix(".json")?;
    digits
        .bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| digits.parse().ok())
        .flatten()
}

/// A name `<number>.<64 lower-case hex digits>.key`: the second kind of file that claude writes beside a process file.
fn is_key_file(name: &str) -> bool {
    let Some(rest) = name.strip_suffix(".key") else {
        return false;
    };
    let Some((digits, hex)) = rest.split_once('.') else {
        return false;
    };
    !digits.is_empty()
        && digits.bytes().all(|b| b.is_ascii_digit())
        && hex.len() == 64
        && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

impl RunningAgents for Processes {
    fn running(&self, home: &Path) -> Result<Vec<Leftover>, CannotTell> {
        let dir = home.join(PROCESS_FILES);
        let entries = match self.fs.read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(cannot(&dir, e)),
        };
        let mut found = Vec::new();
        for entry in entries {
            let path = dir.join(&entry.name);
            if entry.kind == Kind::File && entry.name.to_str().is_some_and(is_key_file) {
                continue;
            }
            let named = entry.name.to_str().and_then(number_of);
            let (Kind::File, Some(pid)) = (entry.kind, named) else {
                return Err(cannot(&path, "not a process file of this program"));
            };
            found.push(self.read(&path, pid)?);
        }
        found.sort_by_key(|claim| claim.pid);
        Ok(found)
    }
}

impl Processes {
    fn read(&self, path: &Path, pid: u32) -> Result<Leftover, CannotTell> {
        let text = self.fs.read_to_string(path).map_err(|e| cannot(path, e))?;
        let doc = Json::parse(&text).map_err(|e| cannot(path, e))?;
        let said = match doc.get("pid") {
            Some(Json::Number(digits)) => digits.parse::<u32>().ok(),
            _ => None,
        };
        if said != Some(pid) {
            return Err(cannot(path, "its number is not the one its name gives"));
        }
        let started = doc
            .get("procStart")
            .and_then(Json::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| cannot(path, "it does not say when its process started"))?;
        Ok(Leftover {
            pid,
            started: started.to_string(),
            place: String::new(),
        })
    }
}

#[cfg(test)]
#[path = "running.test.rs"]
mod tests;
