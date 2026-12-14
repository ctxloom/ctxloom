//! The adapters under the station's ports.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use site_station::{Clock, Usage};

/// The directory under a site's home that holds the station's files.
pub const STATION_DIR: &str = "station";

/// The process's own monotonic clock.
pub struct ProcessClock(Instant);

impl ProcessClock {
    pub fn new() -> ProcessClock {
        ProcessClock(Instant::now())
    }
}

impl Default for ProcessClock {
    fn default() -> ProcessClock {
        ProcessClock::new()
    }
}

impl Clock for ProcessClock {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }
}

/// The stop the verb's loop is asked about: raised by the signals it was
/// made to hear (SIGTERM and SIGINT in the verb), heard on a runtime of its
/// own that lives as long as this does, as the supervisor's is.
pub struct StopOnSignal {
    flag: Arc<AtomicBool>,
    _runtime: Option<tokio::runtime::Runtime>,
}

impl StopOnSignal {
    /// Hear the signals `signals` makes (called inside the listener's
    /// runtime, so the process's default for each of `heard` is gone from now
    /// on), raising the flag on the first of `heard`.
    pub fn listening(
        signals: impl FnOnce() -> std::io::Result<os::Signals>,
        heard: &'static [os::Signal],
    ) -> Result<StopOnSignal, String> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let flag = Arc::new(AtomicBool::new(false));
        let signals = {
            let _entered = runtime.enter();
            signals().map_err(|e| e.to_string())?
        };
        runtime.spawn(hear_stop(signals, heard, Arc::clone(&flag)));
        Ok(StopOnSignal {
            flag,
            _runtime: Some(runtime),
        })
    }

    /// A stop nothing raises: what stands when the process cannot listen for
    /// its signals (said), so a SIGTERM ends it as it would any process.
    pub fn never() -> StopOnSignal {
        StopOnSignal {
            flag: Arc::new(AtomicBool::new(false)),
            _runtime: None,
        }
    }

    pub fn requested(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }
}

/// Wait for the first of `heard`, and raise `flag`. A signal the set holds
/// but `heard` does not is let pass.
async fn hear_stop(mut signals: os::Signals, heard: &'static [os::Signal], flag: Arc<AtomicBool>) {
    loop {
        let signal = signals.recv().await;
        if heard.contains(&signal) {
            flag.store(true, Ordering::SeqCst);
            return;
        }
    }
}

/// What the station reads as use: nothing yet. The station serves no transport of its own: the
/// hook service (S20) comes over the shared pinned TLS (R-station-tls), and its connections and
/// duties are what will count as use, so until then the idle exit fires after the idle bound.
pub struct NeverUsed;

impl Usage for NeverUsed {
    fn in_use(&self) -> bool {
        false
    }
}
