use std::path::Path;
use std::time::Duration;

use bearer_token::{Token, Zeroizing};

/// How often the server asks a client whether it is there, and how many unanswered asks it puts up with. A client that is
/// frozen (a runner stopped by a signal, a machine asleep) answers none, so the server drops it, and what it holds on the
/// bus (its subscriptions, its consumers) is free for the next one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pings {
    pub interval: Duration,
    pub max_outstanding: u32,
}

impl Default for Pings {
    /// [inferred] 15 seconds and 2: a silent client is dropped at the third ask, 45 seconds on, under the minute.
    fn default() -> Self {
        Pings {
            interval: Duration::from_secs(15),
            max_outstanding: 2,
        }
    }
}

impl Pings {
    /// The server asks every `interval`, and drops the client at the ask that finds `max_outstanding` unanswered.
    pub fn drops_a_silent_client_within(&self) -> Duration {
        self.interval
            .saturating_mul(self.max_outstanding.saturating_add(1))
    }
}

/// The server's settings but its key.
#[derive(Clone, Copy, Debug)]
pub struct Config<'a> {
    pub port: u16,
    pub store_dir: &'a Path,
    pub log_file: &'a Path,
    pub pings: Pings,
}

/// `text` as a string of the config.
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

impl Config<'_> {
    /// The config of the server. It holds the key: it goes to a file that is 0600, never to a command line or a log.
    pub fn text(&self, key: &Token) -> Zeroizing<String> {
        Zeroizing::new(format!(
            "host: \"127.0.0.1\"\n\
             port: {port}\n\
             authorization {{\n  token: \"{key}\"\n}}\n\
             jetstream {{\n  store_dir: {store}\n}}\n\
             ping_interval: \"{interval}ms\"\n\
             ping_max: {max}\n\
             log_file: {log}\n\
             logfile_size_limit: 10MB\n",
            port = self.port,
            key = &*key.to_text(),
            store = quoted(&self.store_dir.display().to_string()),
            interval = self.pings.interval.as_millis(),
            max = self.pings.max_outstanding,
            log = quoted(&self.log_file.display().to_string()),
        ))
    }
}

#[cfg(test)]
#[path = "config.test.rs"]
mod tests;
