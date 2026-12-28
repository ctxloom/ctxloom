//! How a request ended, from what its run recorded: the usage limit comes out whichever of the turn's end and the run's end
//! was recorded first.

use run::domain::{RunEvent, RunOver, TurnEnded};
use words::domain::{Ending, TurnEnd};
use worker_cli::OneOffHow;

use super::super::life::Ended;
use super::{end_of, why};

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

/// The ends that come of an upgrade, a record that cannot be opened and an old agent that cannot be ended are said, and are no answer.
#[test]
fn the_new_ends_are_said_in_words_of_their_own() {
    for (ending, said) in [
        (Ending::Upgrade, "upgraded"),
        (Ending::RecordDamaged, "run record cannot be opened"),
        (Ending::OldAgentRuns, "earlier agent still runs"),
    ] {
        let over = RunOver {
            ending,
            code: 0,
            signal: 0,
            detail: String::new(),
        };
        assert!(why(&over, &[]).contains(said), "{ending:?}");
    }
}
