//! The runner as a program: `ctxloom-next runner SEAT RUN`, and the same in the person's own process for a terminal.

mod aside;
mod conversations;
mod guidance;
mod life;
mod notices;
mod one_off;
mod store;
mod surroundings;
mod text;
mod upgrade;

pub use aside::set_aside;
pub use life::{one_off, run, Args, Host};
pub use one_off::end_of;

use std::collections::BTreeMap;

use seat_ports::SeatName;

use crate::seams::Seams;

/// More for the environment of the agent of `seat`: nothing in the real program; a test home names itself, and its stand-in agent
/// is told which seat it is.
pub fn agent_env(seams: &Seams, seat: &SeatName) -> BTreeMap<String, String> {
    let mut env = seams.agent_env.clone();
    if !env.is_empty() {
        env.insert("STAND_IN_ID".to_owned(), seat.to_string());
        // The stand-in poses as Claude, whose adapter tells a program that waits out its limit by this variable: the test says which
        // kind of program it is posing as.
        #[cfg(feature = "test-support")]
        if let Some(home) = env.get(seat_test_support::TEST_HOME_VARIABLE) {
            let waits = seat_test_support::stand_in_waits_out_limit(
                std::path::Path::new(home),
                seat.as_str(),
            );
            env.insert(
                engine_claude::RETRY_WATCHDOG.to_owned(),
                if waits { "1" } else { "0" }.to_owned(),
            );
        }
    }
    env
}
