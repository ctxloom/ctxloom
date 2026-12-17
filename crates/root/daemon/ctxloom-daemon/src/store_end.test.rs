//! The watch of a core's runtime conditions: which of them end the daemon.

use angzarr_embedded::angzarr_ports::runtime_readiness::RuntimeConditions;
use angzarr_embedded::v1::{Diagnostic as Cause, RuntimeCondition};
use coded_diagnostic::Diagnostic;

use super::{Drain, DrainChange, StoreEnd, StoreWatch};

fn failure(code: &str) -> Option<Cause> {
    Some(Cause {
        code: code.to_string(),
        typed_args: Vec::new(),
    })
}

/// STORE_LOST ends the daemon, naming the failure angzarr saw.
#[test]
fn a_store_lost_for_good_ends_the_daemon_with_its_coded_cause() {
    let conditions = RuntimeConditions::new();
    let watch = StoreWatch::of(conditions.clone());
    assert_eq!(watch.ended(), None);
    conditions.set(
        RuntimeCondition::StoreLost,
        failure("angzarr-ports-store-lost"),
    );
    let end = watch.ended().expect("the store is lost");
    assert_eq!(
        end,
        StoreEnd::Lost {
            cause: "angzarr-ports-store-lost".to_string()
        }
    );
    assert_eq!(end.code(), "ctxloom-daemon-store-lost");
}

/// WRITER_WEDGED ends the daemon too, with or without a failure kept.
#[test]
fn a_wedged_writer_ends_the_daemon_with_its_coded_cause() {
    let conditions = RuntimeConditions::new();
    let watch = StoreWatch::of(conditions.clone());
    conditions.set(RuntimeCondition::WriterWedged, None);
    let end = watch.ended().expect("the writer is wedged");
    assert_eq!(
        end,
        StoreEnd::Wedged {
            cause: "none".to_string()
        }
    );
    assert_eq!(end.code(), "ctxloom-daemon-store-wedged");
}

/// The conditions that only drain end nothing.
#[test]
fn a_store_locked_or_unwritable_runtime_does_not_end_the_daemon() {
    let conditions = RuntimeConditions::new();
    let watch = StoreWatch::of(conditions.clone());
    for condition in [
        RuntimeCondition::StoreLocked,
        RuntimeCondition::Unwritable,
        RuntimeCondition::Starting,
        RuntimeCondition::Stopping,
    ] {
        conditions.set(condition, None);
    }
    assert_eq!(watch.ended(), None);
}

/// A change after the watch's future was taken resolves it: awaited, not polled.
#[test]
fn a_change_of_the_conditions_wakes_the_watch() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("a runtime");
    runtime.block_on(async {
        let conditions = RuntimeConditions::new();
        let watch = StoreWatch::of(conditions.clone());
        let next = watch.next_change();
        conditions.set(RuntimeCondition::StoreLost, None);
        tokio::time::timeout(std::time::Duration::from_secs(5), next)
            .await
            .expect("the change woke it");
    });
}

/// Every end has its message with exactly its args.
#[test]
fn every_store_end_has_its_message_with_exactly_its_args() {
    let catalog = crate::project_move::EN_US.1;
    for sample in super::diagnostic_samples() {
        let line = catalog
            .lines()
            .find(|l| l.starts_with(&format!("{} =", sample.code())))
            .unwrap_or_else(|| panic!("{} has no message", sample.code()));
        assert!(line.contains("{ $cause }"), "{}", sample.code());
        let names: Vec<&str> = sample.args().into_iter().map(|(n, _)| n).collect();
        assert_eq!(names, ["cause"], "{}", sample.code());
    }
}

/// STORE_LOCKED and UNWRITABLE are logged when they start and when they clear, once each, and
/// change nothing else: the watch's end stays none.
#[test]
fn a_store_locked_or_unwritable_runtime_is_reported_starting_and_clearing_once() {
    let conditions = RuntimeConditions::new();
    let watch = StoreWatch::of(conditions.clone());
    assert_eq!(watch.drains(), Vec::new(), "nothing holds");

    conditions.set(
        RuntimeCondition::StoreLocked,
        failure("angzarr-ports-store-locked"),
    );
    assert_eq!(
        watch.drains(),
        vec![Drain::Locked(DrainChange::Started {
            cause: "angzarr-ports-store-locked".to_string()
        })]
    );
    assert_eq!(watch.drains(), Vec::new(), "said once while it holds");

    conditions.set(RuntimeCondition::Unwritable, None);
    assert_eq!(
        watch.drains(),
        vec![Drain::Unwritable(DrainChange::Started {
            cause: "none".to_string()
        })]
    );

    conditions.clear(RuntimeCondition::StoreLocked);
    conditions.clear(RuntimeCondition::Unwritable);
    assert_eq!(
        watch.drains(),
        vec![
            Drain::Locked(DrainChange::Cleared),
            Drain::Unwritable(DrainChange::Cleared)
        ]
    );
    assert_eq!(watch.drains(), Vec::new());
    assert_eq!(watch.ended(), None, "neither ends the daemon");
}

/// The line said names the condition and whether it started or cleared.
#[test]
fn a_drain_line_names_the_condition_and_what_it_did() {
    let started = Drain::Locked(DrainChange::Started {
        cause: "c".to_string(),
    });
    assert_eq!(started.to_string(), "store locked: started (cause c)");
    assert_eq!(
        Drain::Unwritable(DrainChange::Cleared).to_string(),
        "store unwritable: cleared"
    );
}
