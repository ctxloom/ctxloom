//! A per-thread capture of a process, read from `/proc/<pid>/task/*`, for the
//! log line a wedged server leaves before it is killed.
//!
//! Each thread's state, its CPU ticks over a short pause (so a thread spinning
//! on a self-waking poll is told from one parked on a lock: a spin has CPU, a
//! park has none), the kernel's wait channel and, where the kernel lets the
//! caller read it, the kernel stack. No debugger is run: only files are read,
//! through the file-system seam.
//!
//! It runs between the decision to kill and the kill, so it is bounded: a
//! thread count, a size per field and a time. What is left out is said.

use std::path::Path;
use std::time::{Duration, Instant};

use file_system::Fs;

/// How much one capture reads.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    /// The most threads read.
    pub threads: usize,
    /// The most bytes kept of one file.
    pub field: usize,
    /// The longest the reading may take, the pause between the samples
    /// excluded.
    pub within: Duration,
}

/// The supervisor's: a daemon has dozens of threads, a line each stays small,
/// and the reading is a fraction of the kill's grace.
pub(crate) const LIMITS: Limits = Limits {
    threads: 256,
    field: 512,
    within: Duration::from_secs(2),
};

/// How long between the two samples of a thread's CPU ticks.
pub(crate) const PAUSE: Duration = Duration::from_millis(200);

/// What `/proc/<pid>/task/<tid>/stat` says of a thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ThreadStat {
    /// R running, S sleeping, D uninterruptible wait, and so on.
    pub state: char,
    /// User plus system clock ticks used so far.
    pub ticks: u64,
}

/// A `stat` line's state and CPU ticks. The comm, in parentheses, may hold
/// anything, so the fields are counted from its last closing one.
pub(crate) fn parse_stat(line: &str) -> Option<ThreadStat> {
    let after = &line[line.rfind(')')? + 1..];
    let mut fields = after.split_whitespace();
    let state = fields.next()?.chars().next()?;
    let mut rest = fields.skip(10);
    let user: u64 = rest.next()?.parse().ok()?;
    let system: u64 = rest.next()?.parse().ok()?;
    Some(ThreadStat {
        state,
        ticks: user.saturating_add(system),
    })
}

fn comm_of(line: &str) -> &str {
    match (line.find('('), line.rfind(')')) {
        (Some(open), Some(close)) if open < close => &line[open + 1..close],
        _ => "?",
    }
}

/// A file of the thread, cut to `limit` bytes and on one line; `None` when
/// the kernel will not say.
fn field(fs: &dyn Fs, path: &Path, limit: usize) -> Option<String> {
    let bytes = fs.read(path).ok()?;
    let cut = &bytes[..bytes.len().min(limit)];
    let text = String::from_utf8_lossy(cut);
    let one: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    (!one.is_empty()).then(|| one.join("; "))
}

/// The capture of process `pid` under `proc` (`/proc`), as log lines. `pause`
/// is the wait between the two samples of CPU ticks.
pub(crate) fn capture(
    fs: &dyn Fs,
    proc: &Path,
    pid: u32,
    limits: Limits,
    pause: &dyn Fn(),
) -> Vec<String> {
    let tasks = proc.join(pid.to_string()).join("task");
    let Ok(entries) = fs.read_dir(&tasks) else {
        return vec![format!(
            "stack capture of pid {pid}: {} cannot be read",
            tasks.display()
        )];
    };
    let mut tids: Vec<u32> = entries
        .iter()
        .filter_map(|e| e.name.to_str().and_then(|n| n.parse().ok()))
        .collect();
    tids.sort_unstable();
    let unread = tids.len().saturating_sub(limits.threads);
    tids.truncate(limits.threads);
    let started = Instant::now();
    let stat_of = |tid: u32| {
        let text = fs.read(&tasks.join(tid.to_string()).join("stat")).ok()?;
        let line = String::from_utf8_lossy(&text).into_owned();
        Some((comm_of(&line).to_string(), parse_stat(&line)?))
    };
    let before: Vec<Option<(String, ThreadStat)>> = tids.iter().map(|t| stat_of(*t)).collect();
    pause();
    let mut lines = vec![format!(
        "stack capture of pid {pid}: {} threads (cpu is ticks of 10 ms over the pause; a thread with cpu and no wait is spinning, one without is parked)",
        tids.len() + unread
    )];
    let mut skipped = 0;
    for (tid, first) in tids.iter().zip(&before) {
        if started.elapsed() >= limits.within {
            skipped += 1;
            continue;
        }
        let dir = tasks.join(tid.to_string());
        let (comm, was) = match first {
            Some((comm, stat)) => (comm.as_str(), Some(*stat)),
            None => ("?", None),
        };
        let now = stat_of(*tid).map(|(_, stat)| stat);
        let state = now.map_or('?', |s| s.state);
        let cpu = match (was, now) {
            (Some(a), Some(b)) => format!("{}", b.ticks.saturating_sub(a.ticks)),
            _ => "?".to_string(),
        };
        let wchan = field(fs, &dir.join("wchan"), limits.field).unwrap_or_default();
        let stack = field(fs, &dir.join("stack"), limits.field);
        let mut line = format!("  tid {tid} [{comm}] state {state}, cpu +{cpu}, wchan {wchan}");
        if let Some(stack) = stack {
            line.push_str(&format!(", stack {stack}"));
        }
        lines.push(line);
    }
    if skipped > 0 {
        lines.push(format!(
            "  {skipped} threads not read: the time bound passed"
        ));
    }
    if unread > 0 {
        lines.push(format!("  {unread} threads not read: the thread limit"));
    }
    lines
}

#[cfg(test)]
#[path = "stacks.test.rs"]
mod tests;
