//! When an attach to the daemon is made: a run client's with the welcome alone, a hosted
//! runner's once it has its launch context too.

use daemon_proto::runner::{attach_response, LaunchContext, Welcome};

use super::{settled, Awaiting, Settled, Unlinked};

fn welcome() -> Option<attach_response::Kind> {
    Some(attach_response::Kind::Welcome(Welcome {
        resume_after: 0,
        attach_key: "key".to_string(),
    }))
}

/// A terminal run's client is attached by the welcome: the daemon spawned no runner for the run,
/// so it offers no launch context, and waiting for one never ends.
#[test]
fn test_a_run_client_is_attached_by_the_welcome_alone() {
    let mut key = None;
    let made = settled(welcome(), &mut key, Awaiting::Welcome).unwrap();
    assert_eq!(made, Settled::Made(None));
    assert_eq!(key.as_deref(), Some("key"));
}

/// A hosted child's runner is attached by its launch context, after the welcome that gave it its
/// key; a launch context with no welcome before it is no link.
#[test]
fn test_a_hosted_runner_is_attached_by_its_launch_context_after_the_welcome() {
    let mut key = None;
    assert_eq!(
        settled(welcome(), &mut key, Awaiting::LaunchContext).unwrap(),
        Settled::Waiting
    );
    let context = Some(attach_response::Kind::LaunchContext(
        LaunchContext::default(),
    ));
    assert!(matches!(
        settled(context.clone(), &mut key, Awaiting::LaunchContext).unwrap(),
        Settled::Made(Some(_))
    ));
    assert!(matches!(
        settled(context, &mut None, Awaiting::LaunchContext),
        Err(Unlinked::NoWelcome)
    ));
}

/// A dismissal ends the attach for either kind, and anything else is waited through.
#[test]
fn test_a_dismissal_ends_an_attach_and_other_orders_are_waited_through() {
    let away = Some(attach_response::Kind::Dismiss(
        daemon_proto::runner::Dismiss { why: 3 },
    ));
    assert_eq!(
        settled(away, &mut None, Awaiting::Welcome).unwrap(),
        Settled::Away(3)
    );
    assert_eq!(
        settled(None, &mut None, Awaiting::Welcome).unwrap(),
        Settled::Waiting
    );
}
