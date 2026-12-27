//! What a test may replace in the program: its clock, its named moments and what its nats-server must be. The real program
//! has the machine's clock, moments that do nothing and the pinned nats-server.
//!
//! Behind the program's `test-support` feature, and only when the environment names a test home, the clock is the one that
//! every process of that home shares and the moments are those a scenario holds or kills at. A build without the feature
//! does not hold the name of that variable at all. In a test home the nats-server is judged by its version alone, so that a
//! stand-in that ends at once can be the bus.

use std::sync::Arc;

use process_env::EnvSnapshot;
use seat_bus::Expected;
use seat_host::SystemClock;
use seat_ports::{Clock, Moments, NoMoments};

use crate::error::Failure;

/// The machine's own time zone, as the person's times are told in it. Read once, where the seams are made.
struct SystemZone(jiff::tz::TimeZone);

impl seat_cli::Zone for SystemZone {
    fn offset_seconds(&self, unix_seconds: i64) -> i32 {
        jiff::Timestamp::from_second(unix_seconds).map_or(0, |t| self.0.to_offset(t).seconds())
    }
}

#[derive(Clone)]
pub struct Seams {
    /// The zone of the person's times. A test gives one: the system's follows `TZ`, and the home of a test sets it.
    pub zone: Arc<dyn seat_cli::Zone>,
    pub clock: Arc<dyn Clock>,
    pub moments: Arc<dyn Moments>,
    /// What the nats-server must be: the pin of the install.
    pub nats: Expected,
    /// More for the environment of an agent that a runner starts: empty in the real program; a test home names itself here.
    pub agent_env: std::collections::BTreeMap<String, String>,
}

impl Seams {
    /// The machine's clock, and moments that do nothing.
    pub fn real() -> Seams {
        Seams {
            zone: Arc::new(SystemZone(jiff::tz::TimeZone::system())),
            clock: Arc::new(SystemClock),
            moments: Arc::new(NoMoments),
            nats: Expected::pinned(),
            agent_env: std::collections::BTreeMap::new(),
        }
    }

    /// The seams of the program started in `env`.
    #[cfg(not(feature = "test-support"))]
    #[allow(
        clippy::unnecessary_wraps,
        reason = "one signature, with and without the feature"
    )]
    pub fn of(_env: &EnvSnapshot) -> Result<Seams, Failure> {
        Ok(Seams::real())
    }

    /// The seams of the program started in `env`: those of the test home it names, when it names one.
    #[cfg(feature = "test-support")]
    pub fn of(env: &EnvSnapshot) -> Result<Seams, Failure> {
        use crate::error::{boxed, NextError};
        let Some(home) = env.non_empty(seat_test_support::TEST_HOME_VARIABLE) else {
            return Ok(Seams::real());
        };
        let home = std::path::Path::new(home);
        let failed = |e: std::io::Error| {
            boxed(NextError::TestHome {
                path: home.display().to_string(),
                ext_err_txt: e.to_string(),
            })
        };
        Ok(Seams {
            zone: Seams::real().zone,
            clock: Arc::new(seat_test_support::SharedClock::open(home).map_err(failed)?),
            moments: Arc::new(seat_test_support::TestMoments::open(home).map_err(failed)?),
            // A test home runs a stand-in nats-server: the version the pin names is judged, its file's checksum is not.
            nats: Expected {
                sha256: None,
                ..Expected::pinned()
            },
            agent_env: std::collections::BTreeMap::from([(
                seat_test_support::TEST_HOME_VARIABLE.to_owned(),
                home.display().to_string(),
            )]),
        })
    }
}
