use angzarr_embedded::angzarr_bus::{Failed, Outcome, Report as Told};
use angzarr_embedded::coded_diagnostic::Report as Cause;
use angzarr_embedded::v1::{Cover, Uuid};
use coded_diagnostic::catalog::check;

use super::*;

fn failed(outcome: Outcome) -> Failed {
    Failed {
        subscription: "policy-to-run".into(),
        stream: Cover {
            aggregate: "worker".into(),
            root: Some(Uuid {
                value: vec![7; 16].into(),
            }),
            ..Cover::default()
        },
        sequence: Some(3),
        // A cause's args may carry another party's text: they must never reach a line.
        cause: Cause::new("ANGZARR_REASON_HANDLER_UNAVAILABLE")
            .arg("ext_err_txt", "test-secret-text"),
        status: None,
        outcome,
    }
}

fn said(outcome: Outcome) -> Option<String> {
    let failed = failed(outcome);
    line(&Report::Served {
        store: "daemon",
        report: &Told::Failed(&failed),
    })
}

#[test]
fn the_catalog_has_a_message_for_every_alert_and_no_other() {
    let samples: Vec<Box<dyn Diagnostic>> = Alert::samples()
        .into_iter()
        .map(|a| Box::new(a) as Box<dyn Diagnostic>)
        .collect();
    assert_eq!(check(EN_US.0, EN_US.1, &samples), vec![]);
}

#[test]
fn a_held_event_whose_alert_is_raised_is_a_line_with_handler_stream_and_code() {
    let line = said(Outcome::Held { alert: true }).expect("an alert");
    assert!(line.contains("policy-to-run"), "{line}");
    assert!(
        line.contains("worker/07070707-0707-0707-0707-070707070707"),
        "{line}"
    );
    assert!(
        line.contains("ANGZARR_REASON_HANDLER_UNAVAILABLE"),
        "{line}"
    );
}

/// The alert is raised once the quick tries are spent: the event waited and is tried again. The line claims no state that lasts.
#[test]
fn the_line_of_a_held_event_claims_no_lasting_state() {
    let line = said(Outcome::Held { alert: true }).expect("an alert");
    assert!(!line.contains("holds"), "{line}");
    assert!(
        line.contains("had to wait") && line.contains("tried again"),
        "{line}"
    );
}

#[test]
fn a_dead_letter_is_a_line_that_says_it_was_set_aside() {
    let line = said(Outcome::DeadLettered { behind: false }).expect("an alert");
    assert!(line.contains("set aside"), "{line}");
    assert!(line.contains("policy-to-run"), "{line}");
}

#[test]
fn a_suspended_handler_is_a_line_with_its_name() {
    let line = line(&Report::Served {
        store: "daemon",
        report: &Told::Suspended {
            subscription: "feeder",
        },
    })
    .expect("an alert");
    assert!(
        line.contains("feeder") && line.contains("suspended"),
        "{line}"
    );
}

#[test]
fn a_try_and_a_hold_before_its_alert_are_no_line() {
    assert_eq!(said(Outcome::Tried), None);
    assert_eq!(said(Outcome::Held { alert: false }), None);
}

#[test]
fn what_a_cause_carries_never_reaches_a_line() {
    for outcome in [
        Outcome::Held { alert: true },
        Outcome::DeadLettered { behind: false },
    ] {
        let line = said(outcome).expect("an alert");
        assert!(!line.contains("test-secret-text"), "{line}");
    }
}

mod told_once {
    use std::sync::{Arc, Mutex};

    use super::*;

    fn told_by(failures: &[(&str, u64, Outcome)]) -> Vec<String> {
        let lines = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&lines);
        let hear = listener(move |line| sink.lock().unwrap().push(line.to_owned()));
        for (handler, sequence, outcome) in failures {
            let mut one = failed(*outcome);
            one.subscription = (*handler).to_owned();
            one.sequence = Some(*sequence);
            hear(&Report::Served {
                store: "daemon",
                report: &Told::Failed(&one),
            });
        }
        let told = lines.lock().unwrap().clone();
        told
    }

    /// angzarr raises the alert at each try once the quick ones are spent, and says nothing when the event is handled at last: one line
    /// for the event is what is told, whatever the number of tries.
    #[test]
    fn a_held_event_is_told_once_however_often_it_is_tried() {
        let held = Outcome::Held { alert: true };
        let told = told_by(&[("policy-to-run", 3, held); 50]);
        assert_eq!(told.len(), 1, "{told:?}");
    }

    #[test]
    fn another_event_another_handler_and_a_dead_letter_are_told_each() {
        let held = Outcome::Held { alert: true };
        let told = told_by(&[
            ("policy-to-run", 3, held),
            ("policy-to-run", 4, held),
            ("policy-to-run", 3, held),
            ("reactor-stop-to-run", 3, held),
            ("policy-to-run", 3, Outcome::DeadLettered { behind: false }),
        ]);
        assert_eq!(told.len(), 4, "{told:?}");
    }

    /// What is remembered is bounded: past `REMEMBERED` events the oldest are forgotten, and one of them is told again.
    #[test]
    fn what_is_remembered_is_bounded() {
        let held = Outcome::Held { alert: true };
        let mut all: Vec<(&str, u64, Outcome)> = Vec::new();
        for sequence in 0..=(REMEMBERED as u64) {
            all.push(("policy-to-run", sequence, held));
        }
        all.push(("policy-to-run", 0, held));
        let told = told_by(&all);
        assert_eq!(told.len(), REMEMBERED + 2, "the first is told again");
    }
}

mod catch_up {
    use angzarr_embedded::angzarr_proto_transport_distributed::v1::{
        CatchUpOutcome, StreamCatchUp,
    };
    use angzarr_embedded::CatchUpError;
    use angzarr_embedded_host::NotCaughtUp;

    use super::*;

    fn behind(handler: &str, outcome: CatchUpOutcome) -> (String, StreamCatchUp) {
        (
            handler.to_owned(),
            StreamCatchUp {
                cover: Some(Cover {
                    aggregate: "run".into(),
                    root: Some(Uuid {
                        value: vec![9; 16].into(),
                    }),
                    ..Cover::default()
                }),
                outcome: outcome.into(),
                ..StreamCatchUp::default()
            },
        )
    }

    #[test]
    fn each_handler_and_stream_left_behind_is_a_line_that_names_both() {
        let left = NotCaughtUp {
            caught_up: vec![behind("projector-list", CatchUpOutcome::CaughtUp)],
            behind: vec![
                behind("policy-to-run", CatchUpOutcome::Failed),
                behind("policy-to-run", CatchUpOutcome::Suspended),
                behind("reactor-stop", CatchUpOutcome::Failed),
            ],
            failed: vec![(
                "feeder".to_owned(),
                CatchUpError::ComponentNotFound {
                    component: "feeder-secret-text".into(),
                },
            )],
        };
        let lines = not_caught_up(&left);
        assert_eq!(lines.len(), 4, "{lines:?}");
        assert!(
            lines[0].contains("policy-to-run")
                && lines[0].contains("run/09090909-0909-0909-0909-090909090909")
                && lines[0].contains("OUTCOME_FAILED"),
            "{lines:?}"
        );
        assert!(lines[1].contains("OUTCOME_SUSPENDED"), "{lines:?}");
        assert!(lines[2].contains("reactor-stop"), "{lines:?}");
        assert!(lines[3].contains("feeder"), "{lines:?}");
        assert!(
            lines
                .iter()
                .all(|l| !l.contains("projector-list") && !l.contains("feeder-secret-text")),
            "what came through, and a cause's args, are no line: {lines:?}"
        );
    }

    #[test]
    fn a_catch_up_that_left_nothing_behind_is_no_line() {
        let left = NotCaughtUp {
            caught_up: vec![behind("projector-list", CatchUpOutcome::CaughtUp)],
            behind: Vec::new(),
            failed: Vec::new(),
        };
        assert_eq!(not_caught_up(&left), Vec::<String>::new());
    }
}
