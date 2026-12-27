//! How a request ended, from what its run recorded: the usage limit comes out whichever of the turn's end and the run's end
//! was recorded first.

use run::domain::{RunEvent, RunOver, TurnEnded};
use run::words::{Ending, TurnEnd};
use seat_cli::OneOffHow;

use super::super::life::Ended;
use super::end_of;

fn limit_over() -> RunOver {
    RunOver {
        ending: Ending::Limit,
        code: 0,
        signal: 0,
        detail: format!("{}3600 the provider's limit", runner_app::LIMIT_UNTIL),
    }
}

fn turn(how: TurnEnd) -> RunEvent {
    TurnEnded {
        messages: vec!["m1".into()],
        how,
        text: String::new(),
        turn: 0,
        pieces: 0,
        goes_on: false,
    }
    .into()
}

fn ended(events: Vec<RunEvent>) -> Ended {
    Ended {
        code: 0,
        over: limit_over(),
        events,
        unanswered: None,
        signalled: None,
    }
}

#[test]
fn the_limit_comes_out_with_its_time_in_both_orders_of_the_turns_end_and_the_runs_end() {
    for events in [
        // The turn ended first, then the body ended the run.
        vec![turn(TurnEnd::Limit), limit_over().into()],
        // The body ended the run first, and the turn's end was recorded after it.
        vec![limit_over().into(), turn(TurnEnd::Limit)],
        // Only the run's end.
        vec![limit_over().into()],
    ] {
        let end = end_of("brisk-copper-moth.1", &ended(events));
        assert_eq!(
            end.how,
            OneOffHow::UsageLimit {
                lifts_at: Some(std::time::UNIX_EPOCH + std::time::Duration::from_secs(3600)),
            }
        );
        assert_eq!(end.answer, "");
    }
}

#[test]
fn a_limit_with_no_time_says_none() {
    let mut over = ended(vec![turn(TurnEnd::Limit)]);
    over.over.detail = "the provider's limit".into();
    assert_eq!(
        end_of("r", &over).how,
        OneOffHow::UsageLimit { lifts_at: None }
    );
}
