//! The names of a worker's runs and the roots of the streams of both, in one place, so that `worker`, `run`, the runner and
//! the daemon cannot disagree: a worker's name is never used twice, so the id of each run it names is unique among all.

use uuid::Uuid;

/// A name that would make an id ambiguous.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BadName;

/// A name is lower-case letters, digits and hyphens, not empty and not starting or ending with a hyphen: no dot, which
/// parts a name from the number of its run, and nothing a person could tell apart only by looking.
pub fn check_name(name: &str) -> Result<(), BadName> {
    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    match !name.is_empty()
        && name.chars().all(plain)
        && !name.starts_with('-')
        && !name.ends_with('-')
    {
        true => Ok(()),
        false => Err(BadName),
    }
}

/// The id of the `n`th run of a worker, `n` counted from 1 by the worker, whoever wished it.
pub fn run_id(worker: &str, n: u32) -> String {
    format!("{worker}.{n}")
}

/// Which run of `worker` `run` is, if it is one of its runs.
pub fn run_number(worker: &str, run: &str) -> Option<u32> {
    let number = run.strip_prefix(worker)?.strip_prefix('.')?;
    number
        .parse::<u32>()
        .ok()
        .filter(|n| *n > 0 && number == n.to_string())
}

/// The namespace of every root: a fixed number, so that every process makes the same.
const NAMESPACE: Uuid = Uuid::from_bytes([
    0x63, 0x74, 0x78, 0x6c, 0x6f, 0x6f, 0x6d, 0x2d, 0x6e, 0x65, 0x78, 0x74, 0x2d, 0x69, 0x64, 0x73,
]);

/// The root of the stream of a worker.
pub fn worker_root(name: &str) -> [u8; 16] {
    *Uuid::new_v5(&NAMESPACE, format!("worker:{name}").as_bytes()).as_bytes()
}

/// The session a run belongs to: its name without the run's number (`brisk-copper-moth.2.1` is of `brisk-copper-moth.2`, `call-1.1` of
/// `call-1`). The events say the run and nothing else, and what sees one event alone needs the session from it.
pub fn session_of(run: &str) -> &str {
    run.rsplit_once('.').map_or(run, |(session, _)| session)
}

/// The worker a run belongs to: `<worker>.<n>.<m>` is of `<worker>`; a name with fewer parts is its own.
pub fn run_worker(run: &str) -> &str {
    let session = session_of(run);
    session
        .rsplit_once('.')
        .map_or(session, |(worker, _)| worker)
}

/// The root of the stream of a session, by its name. [inferred] `session:` before the name, as the other two have their kind: the pages
/// say that a session has a name and a stream, and no more.
pub fn session_root(name: &str) -> [u8; 16] {
    *Uuid::new_v5(&NAMESPACE, format!("session:{name}").as_bytes()).as_bytes()
}

/// The id of the command that a call makes: the same call is the same command, so that a call repeated counts once.
pub fn call_command(call: &str, what: &str) -> [u8; 16] {
    *Uuid::new_v5(&NAMESPACE, format!("call:{call}:{what}").as_bytes()).as_bytes()
}

/// The root of the stream of a run, by its id.
pub fn run_root(run: &str) -> [u8; 16] {
    *Uuid::new_v5(&NAMESPACE, format!("run:{run}").as_bytes()).as_bytes()
}

/// The id the program knows a message by: a function of the worker and the id, the same in the next run of the worker (the program takes
/// an id that is a UUID, and the person's `--id m1` is not one). The run compares with it what a program names, so that nobody keeps a
/// table of names.
pub fn program_id(worker: &str, message: &str) -> String {
    Uuid::new_v5(
        &Uuid::NAMESPACE_URL,
        format!("ctxloom-next:{worker}:{message}").as_bytes(),
    )
    .to_string()
}

#[cfg(test)]
#[path = "ids.test.rs"]
mod tests;
