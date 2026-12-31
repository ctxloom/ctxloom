//! Where the new core keeps what the scenarios look at: an agent's home, the files its program was given, a worker's runner lock and the
//! stores of its runs. The place is the one the agent was started in, as its recorded start says (its arguments and its environment),
//! so that no path is built a second time here; a place that is not there, or holds nothing, is a failure and never an empty answer, for
//! a step that says "it was not given" would pass on a directory that is not there.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::reasons::{wrong, Failure};
use crate::world::World;

fn start_of(w: &World, worker: &str) -> Result<Value, Failure> {
    w.agent(worker)
        .events_of("start")
        .pop()
        .ok_or_else(|| wrong(format!("the agent of {worker} was never started")))
}

fn env_of(start: &Value, name: &str) -> Result<PathBuf, Failure> {
    start["env"][name]
        .as_str()
        .map(PathBuf::from)
        .ok_or_else(|| wrong(format!("the agent was started without {name}")))
}

fn existing(dir: PathBuf, what: &str) -> Result<PathBuf, Failure> {
    match dir.is_dir() {
        true => Ok(dir),
        false => Err(wrong(format!(
            "{what} is not where the agent was started with it: {}",
            dir.display()
        ))),
    }
}

/// The home of the agent's program, from its recorded start.
pub fn home_in(start: &Value) -> Result<PathBuf, Failure> {
    existing(env_of(start, "CLAUDE_CONFIG_DIR")?, "the agent's home")
}

/// The worker's folder (its runner lock, its door, its run stores), from its recorded start: the folder of the door it was given.
pub fn place_in(start: &Value) -> Result<PathBuf, Failure> {
    let door = env_of(start, "CTXLOOM_DOOR")?;
    let place = door
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| wrong("the agent's door has no folder"))?;
    existing(place, "the worker's folder")
}

/// The text of the file that the agent's program was started with after `flag`.
pub fn file_after(start: &Value, flag: &str) -> Result<String, Failure> {
    let args: Vec<&str> = start["args"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let file = args
        .iter()
        .position(|a| *a == flag)
        .and_then(|i| args.get(i + 1))
        .ok_or_else(|| wrong(format!("the agent was started without {flag}")))?;
    std::fs::read_to_string(file).map_err(|e| wrong(format!("{flag} {file}: {e}")))
}

/// Every file under `home`, by its path under it. A home that holds no file is a failure: what it lacks cannot be told from what is not there.
pub fn files_under(home: &Path) -> Result<Vec<String>, Failure> {
    let mut found = Vec::new();
    let mut todo = vec![home.to_path_buf()];
    while let Some(dir) = todo.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            match path.is_dir() {
                true => todo.push(path),
                false => found.push(
                    path.strip_prefix(home)
                        .unwrap_or(&path)
                        .display()
                        .to_string(),
                ),
            }
        }
    }
    match found.is_empty() {
        true => Err(wrong(format!("the home {} holds no file", home.display()))),
        false => Ok(found),
    }
}

/// The folder of the worker's newest session among the data directory's workers (`NAME_N`), for a worker whose agent never recorded a start.
pub fn newest_place(data: &Path, worker: &str) -> Option<PathBuf> {
    std::fs::read_dir(data.join("workers"))
        .ok()?
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let number: u64 = name.strip_prefix(&format!("{worker}_"))?.parse().ok()?;
            Some((number, e.path()))
        })
        .max_by_key(|(number, _)| *number)
        .map(|(_, path)| path)
}

/// The home of `worker`'s agent, which holds files.
pub fn home_dir(w: &World, worker: &str) -> Result<PathBuf, Failure> {
    home_in(&start_of(w, worker)?)
}

/// Every file of the home of `worker`'s agent.
pub fn home_files(w: &World, worker: &str) -> Result<Vec<String>, Failure> {
    files_under(&home_dir(w, worker)?)
}

/// The text of the file that `worker`'s agent was started with after `flag`.
pub fn started_with(w: &World, worker: &str, flag: &str) -> Result<String, Failure> {
    file_after(&start_of(w, worker)?, flag)
}

/// The folder of the session that `worker` is in.
pub fn place_dir(w: &World, worker: &str) -> Result<PathBuf, Failure> {
    match start_of(w, worker) {
        Ok(start) => place_in(&start),
        Err(never) => newest_place(&w.d.data, worker).ok_or(never),
    }
}

/// The run stores of `worker`: the folder that holds a file for each run.
pub fn runs_dir(w: &World, worker: &str) -> Result<PathBuf, Failure> {
    existing(place_dir(w, worker)?.join("runs"), "the run stores")
}

/// The file that is locked while `worker`'s runner lives.
pub fn runner_lock(w: &World, worker: &str) -> Result<PathBuf, Failure> {
    place_dir(w, worker).map(|place| place.join("runner.lock"))
}

#[cfg(test)]
#[path = "places.test.rs"]
mod tests;
