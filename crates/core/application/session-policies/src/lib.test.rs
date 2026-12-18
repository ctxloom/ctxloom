//! The daemon's policies as pure functions (D28). NEW-DESIGN. The races (two
//! policies on one stream, a redelivery) are forced by sending what the
//! policies answer through the session aggregate in the race's order.

use sessions::{Child, Delivery, SessionClosed, SessionRef};

use crate::{
    child_ended, destroy, drain_guidance, is_daemon_message, launch_failed, session_cover,
    DRAIN_GUIDANCE,
};

const OWNER: &str = "0a0a0a0a-0a0a-0a0a-0a0a-0a0a0a0a0a0a";
const CHILD: &str = "0c0c0c0c-0c0c-0c0c-0c0c-0c0c0c0c0c0c";
const OTHER: &str = "0d0d0d0d-0d0d-0d0d-0d0d-0d0d0d0d0d0d";

fn at(session: &str) -> SessionRef {
    SessionRef {
        project_id: "calm-otter".to_string(),
        session: session.to_string(),
    }
}

fn children(of: &[&str]) -> Vec<Child> {
    of.iter()
        .map(|session| Child {
            session: Some(at(session)),
            root: format!("/w/{session}"),
        })
        .collect()
}

/// A child's close is told to its owner as the child ending, keyed by owner and child and carrying
/// the cause.
#[test]
fn a_childs_close_ends_it_on_its_owner() {
    let end = child_ended(
        &at(CHILD),
        &at(OWNER),
        &SessionClosed {
            cause: "owner-closed".to_string(),
            requester: None,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(end.key, format!("child-ended:{OWNER}:{CHILD}"));
    assert_eq!(end.cover, session_cover(OWNER).unwrap());
    assert_eq!(end.command.child, Some(at(CHILD)));
    assert_eq!(end.command.cause, "owner-closed");
}

// ------------------------------------------------------------- the drain

/// A draining daemon steers a busy child with the approved guidance as a steer keyed by child and
/// run, and gives none to an engine that takes no steer.
#[test]
fn the_drains_guidance_is_a_steer_to_the_child_keyed_by_its_run() {
    let every = [Delivery::Wake, Delivery::Steer, Delivery::Interrupt];
    let sent = drain_guidance(&at(CHILD), 2, &every).unwrap();
    assert_eq!(sent.key, format!("drain:{CHILD}:2"));
    assert_eq!(sent.command.message_id, sent.key);
    assert_eq!(sent.command.delivery, Delivery::Steer);
    assert_eq!(sent.command.text, DRAIN_GUIDANCE);
    assert_eq!(
        DRAIN_GUIDANCE,
        "ctxloom is being upgraded: finish the step you are on and end your turn; \
         you will be resumed in this conversation."
    );
    assert_eq!(sent.command.requester, None);
    assert_eq!(sent.cover, session_cover(CHILD).unwrap());
    assert_eq!(sent.project_id, "calm-otter");
    assert_eq!(
        drain_guidance(&at(CHILD), 2, &[Delivery::Wake, Delivery::Interrupt]),
        None,
        "an engine that takes no steer is given none"
    );
}

// ---------------------------------------------------------------- launch

/// A refused launch is recorded on the owner's stream keyed by owner and child, carrying the child
/// and the refusal reason.
#[test]
fn a_refused_launch_is_recorded_on_the_owner_keyed_by_both() {
    let refusal = sessions::CodedNotice::of(&sessions::SessionRejection::SessionExists {
        harp: "brisk-copper-moth".to_string(),
    });
    let failed = launch_failed(&at(OWNER), (&at(CHILD), "brisk-copper-moth"), &refusal).unwrap();
    assert_eq!(failed.external_id, format!("launch-failed:{OWNER}:{CHILD}"));
    assert_eq!(failed.cover, session_cover(OWNER).unwrap());
    assert_eq!(failed.fact.child, Some(at(CHILD)));
    assert_eq!(failed.fact.notice, Some(refusal));
    assert_eq!(failed.fact.child_harp, "brisk-copper-moth");
}

// --------------------------------------------------------------- destroy

/// A destroy closes each child under an owner-destroyed cause and tells the owner to forget the
/// destroyed session, and an unowned session has nothing to forget.
#[test]
fn a_destroy_closes_the_children_and_tells_the_owner_to_forget() {
    let plan = destroy(&at(CHILD), Some(&at(OWNER)), &children(&[OTHER]));
    assert_eq!(plan.close.len(), 1);
    assert_eq!(
        plan.close[0].key,
        format!("owner-destroyed:{CHILD}:{OTHER}")
    );
    assert_eq!(plan.close[0].command.cause, "owner-destroyed");
    let forget = plan.forget.unwrap();
    assert_eq!(forget.key, format!("destroy:{CHILD}"));
    assert_eq!(forget.cover, session_cover(OWNER).unwrap());
    assert_eq!(forget.command.child, Some(at(CHILD)));
    assert_eq!(destroy(&at(OWNER), None, &[]).forget, None);
}

// ------------------------------------------------- who a message is from

/// A message the daemon minted (a notice or the drain's guidance) is recognised by its id prefix,
/// and ids a user could send are not.
#[test]
fn a_message_the_daemon_minted_is_told_by_its_id() {
    let every = [Delivery::Wake, Delivery::Steer, Delivery::Interrupt];
    let notice_id = format!("notice:{CHILD}:3");
    let drain_id = drain_guidance(&at(CHILD), 2, &every)
        .unwrap()
        .command
        .message_id;
    assert!(is_daemon_message(&notice_id), "{notice_id}");
    assert!(is_daemon_message(&drain_id), "{drain_id}");
    assert!(is_daemon_message("notice:a:1:rehost-budget"));
    for user in [
        "",
        "m1",
        "notices",
        "xnotice:a",
        "NOTICE:a",
        "drains:a",
        " drain:a",
    ] {
        assert!(!is_daemon_message(user), "{user:?}");
    }
}
