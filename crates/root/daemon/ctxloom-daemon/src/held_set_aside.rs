//! The holds an upgrade leaves behind: at its start the daemon sets aside every hold that names a
//! type it does not know. A hold a hook or a command kept while no daemon served is a file of
//! records whose payloads name their types (`ctxloom.sessions.v1.ClaimName`); a build that moved
//! a message to another package, or dropped it, cannot read the records an older build wrote, and
//! the streams they were for are in a store the daemon never reads. Such a hold is moved aside
//! whole (`<root>.held.unknown-<seconds>`, beside where it was, never deleted and never retyped),
//! and the count is said once, in the log, coded ([`HoldsSetAside`]).
//!
//! This is the daemon's second reading of a hold file, beside the start sweep's flush of a judged
//! run's session (`StartFlush`): a file it is told by the type URLs it names alone, never by
//! delivering it.

use std::fmt;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use coded_diagnostic::{code, Arg, Diagnostic};
use file_system::Fs;
use run_ports::HoldError;

/// The holds a start set aside, and how many records they kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HoldsSetAside {
    /// The holds moved.
    pub files: u64,
    /// The facts and commands they kept.
    pub records: u64,
    /// The directory they were moved within, `<home>/held`.
    pub dir: String,
}

impl fmt::Display for HoldsSetAside {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for HoldsSetAside {
    fn code(&self) -> &str {
        code!("held-unknown-set-aside")
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        vec![
            ("files", Arg::Uint(self.files)),
            ("records", Arg::Uint(self.records)),
            ("dir", self.dir.as_str().into()),
        ]
    }
}

/// One value, for the binary's catalog test.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![Box::new(HoldsSetAside {
        files: 2,
        records: 7,
        dir: "/home/u/.ctxloom/held".to_string(),
    })]
}

/// Whether this build knows the message `full_name`: a message of a domain it runs (what its store
/// can hold) or of the daemon's API.
pub(crate) fn knows(full_name: &str) -> bool {
    static API: OnceLock<std::collections::HashSet<String>> = OnceLock::new();
    let api = API.get_or_init(|| {
        daemon_proto::descriptors()
            .map(|set| {
                set.file
                    .iter()
                    .flat_map(|file| {
                        file.message_type
                            .iter()
                            .map(|message| format!("{}.{}", file.package(), message.name()))
                    })
                    .collect()
            })
            .unwrap_or_default()
    });
    api.contains(full_name) || ctxloom_store_sqlite::holds_type(full_name)
}

/// Every hold under `home` that names a type `known` does not know, moved aside as of `seconds`
/// (the Unix time): none when nothing was.
pub(crate) fn sweep(
    fs: &Arc<dyn Fs>,
    home: &Path,
    seconds: i64,
    known: &dyn Fn(&str) -> bool,
) -> Result<Option<HoldsSetAside>, HoldError> {
    let spool = fact_spool::Spool::at_home(Arc::clone(fs), home);
    let moved = spool.set_aside_unknown(known, &seconds.to_string())?;
    Ok((moved.files > 0).then(|| HoldsSetAside {
        files: moved.files,
        records: moved.records,
        dir: spool.dir().display().to_string(),
    }))
}

#[cfg(test)]
#[path = "held_set_aside.test.rs"]
mod tests;
