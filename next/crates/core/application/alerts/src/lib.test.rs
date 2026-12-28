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

#[test]
fn a_dead_letter_is_a_line_that_says_it_was_set_aside() {
    let line = said(Outcome::DeadLettered).expect("an alert");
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
    for outcome in [Outcome::Held { alert: true }, Outcome::DeadLettered] {
        let line = said(outcome).expect("an alert");
        assert!(!line.contains("test-secret-text"), "{line}");
    }
}
