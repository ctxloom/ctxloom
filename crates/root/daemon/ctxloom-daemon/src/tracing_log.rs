//! The daemon's `tracing` subscriber: what angzarr logs of its own failures (a bus item that
//! failed, a subscription that never started, a serve that ended, a relay, a snapshot or a
//! retention that failed, a child's output copy) is a line of `daemon.log`, through the same
//! writer its other lines are said by, so each reaches the log once and ctxloom renders none of
//! them again. Installed by the daemon process alone; a CLI command installs none and says
//! nothing of them.
//!
//! A line is `LEVEL target: message field=value ...`: plain text, no ANSI, no time of its own
//! (the log's envelope stamps each line when it is said). The level is WARN and above until
//! `RUST_LOG` says otherwise, in its `target=level,...` words (angzarr's targets are
//! `angzarr_embedded::*`, e.g. `RUST_LOG=angzarr_embedded=debug`); words that are no filter
//! leave the default.

use std::io::{self, Write};
use std::sync::{Arc, Mutex, PoisonError};

use tracing_subscriber::filter::{LevelFilter, Targets};
use tracing_subscriber::fmt::{self, MakeWriter};
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::Layer as _;

/// The daemon's log, as a writer of whole lines.
type Say = Arc<Mutex<Box<dyn FnMut(&str) + Send>>>;

/// One event's text, said as one line when the writer is dropped: the formatter makes a writer
/// for each event and writes it, so an event is never split across lines.
struct Line {
    say: Say,
    text: Vec<u8>,
}

impl Write for Line {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.text.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        let text = String::from_utf8_lossy(&self.text);
        let text = text.trim_end();
        if !text.is_empty() {
            (self.say.lock().unwrap_or_else(PoisonError::into_inner))(text);
        }
    }
}

struct Lines(Say);

impl<'a> MakeWriter<'a> for Lines {
    type Writer = Line;

    fn make_writer(&'a self) -> Line {
        Line {
            say: Arc::clone(&self.0),
            text: Vec::new(),
        }
    }
}

/// The subscriber over `say`, filtered by `spec` (`RUST_LOG`'s words) or, where none is given or
/// it is no filter, WARN and above.
fn built(say: Box<dyn FnMut(&str) + Send>, spec: Option<&str>) -> impl SubscriberInitExt {
    let filter = spec
        .and_then(|words| words.parse::<Targets>().ok())
        .unwrap_or_else(|| Targets::new().with_default(LevelFilter::WARN));
    let lines = fmt::layer()
        .with_writer(Lines(Arc::new(Mutex::new(say))))
        .with_ansi(false)
        .without_time()
        .with_filter(filter);
    tracing_subscriber::registry().with(lines)
}

/// Install the subscriber for the process, the daemon's: `say` its log, `spec` the `RUST_LOG`
/// it was started with. One already installed stays (a second install is not an error).
pub(crate) fn install(say: Box<dyn FnMut(&str) + Send>, spec: Option<&str>) {
    let _ = built(say, spec).try_init();
}

/// The subscriber for this thread until the guard drops (a test's).
#[cfg(test)]
pub(crate) fn scoped(say: Box<dyn FnMut(&str) + Send>, spec: Option<&str>) -> impl Drop {
    built(say, spec).set_default()
}

#[cfg(test)]
#[path = "tracing_log.test.rs"]
mod tests;
