//! `daemon status`: what runs, since when, and whether the bus is there. It looks and starts nothing, makes no file and no
//! key.

use std::time::{SystemTime, UNIX_EPOCH};

use file_system::Fs;
use std::sync::Arc;
use worker_bus::{answers, endpoint_in, KeyFile};
use worker_host::Places;

use crate::error::{boxed, Failure};
use crate::health::serving;
use crate::supervise::{lives, read_record};

/// The time as `2026-12-26 10:11:12 UTC`.
pub fn utc(time: SystemTime) -> String {
    let secs = time
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let (days, rest) = (secs / 86_400, secs % 86_400);
    // Days since 1970-01-01 as a civil date (the days-from-civil algorithm, run backwards).
    let z = i64::try_from(days).unwrap_or(0) + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02} UTC",
        rest / 3_600,
        rest % 3_600 / 60,
        rest % 60
    )
}

/// What runs at `places`, in words, a line each: the supervisor, the daemon, the bus.
pub async fn lines(fs: &Arc<dyn Fs>, places: &Places) -> Result<Vec<String>, Failure> {
    let supervisor =
        match read_record(fs.as_ref(), &places.supervisor_record()).filter(|who| lives(fs, who)) {
            Some(who) => {
                let since = fs
                    .metadata(&places.supervisor_record())
                    .map(|meta| format!(" since {}", utc(meta.modified)))
                    .unwrap_or_default();
                format!("supervisor: keeps this home (pid {}){since}", who.pid)
            }
            None => "supervisor: none runs".to_string(),
        };
    let daemon = match serving(fs.as_ref(), places).await {
        Some(daemon) => format!(
            "daemon: serving (pid {}) since {}",
            daemon.pid,
            utc(daemon.since)
        ),
        None => "daemon: not serving".to_string(),
    };
    let bus = match endpoint_in(fs.as_ref(), &places.bus_dir()) {
        None => "bus: not started".to_string(),
        Some(url) => {
            let keys = KeyFile::new(Arc::clone(fs), &places.bus_key());
            match keys.existing().map_err(boxed)? {
                Some(key) if answers(&url, &key).await => format!("bus: answering at {url}"),
                _ => format!("bus: not answering at {url}"),
            }
        }
    };
    Ok(vec![supervisor, daemon, bus])
}

#[cfg(test)]
#[path = "status.test.rs"]
mod tests;
