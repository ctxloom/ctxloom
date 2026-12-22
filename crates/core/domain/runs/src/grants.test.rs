//! A run asking for more than its footprint (`RequestGrant`): held as an ask,
//! settled as every ask is, and extending the footprint only when answered
//! allow. A refusal is forced by sending the command it is about.

use crate::aggregate::tests::Run;
use crate::{
    AnswerRunAsk, AskStatus, GrantAccess, GrantOp, GrantRequest, OptionKind, RecordRunExited,
    RecordRunnerStarted, RequestGrant, RunAskSettled, RunAskSettledOutcome, RunEvent, TreeGrant,
};

const REQUEST: &str = "grant-1";
const HOME: &str = "users/me/library";
const OWN: &str = "projects/calm-otter/checkouts/amber-owl/library";

fn want(tree: &str, paths: &[&str], access: GrantAccess, ops: &[GrantOp]) -> GrantRequest {
    GrantRequest {
        want: TreeGrant {
            tree: tree.to_string(),
            paths: paths.iter().map(ToString::to_string).collect(),
            access,
            ops: ops.to_vec(),
            etag_required: false,
            max_changes: 0,
            origin: String::new(),
        },
        reason: "the distilled form lives in the home library".to_string(),
    }
}

fn home_write() -> GrantRequest {
    want(
        HOME,
        &["content/bundles/v2/notes.md"],
        GrantAccess::Write,
        &[GrantOp::ReplaceFile],
    )
}

fn request(id: &str, grant: GrantRequest) -> RequestGrant {
    RequestGrant {
        request_id: id.to_string(),
        grant,
        engine: "claude-code".to_string(),
    }
}

fn answer(id: &str, option: &str) -> AnswerRunAsk {
    AnswerRunAsk {
        request_id: id.to_string(),
        option: option.to_string(),
        message: String::new(),
    }
}

fn started_in(runtime: &str) -> RecordRunnerStarted {
    RecordRunnerStarted {
        runtime: runtime.to_string(),
        workspace: String::new(),
        pid: 7,
    }
}

fn footprint_trees(run: &Run) -> Vec<TreeGrant> {
    run.state()
        .grant
        .as_ref()
        .and_then(|grant| grant.footprint.as_ref())
        .map(|footprint| footprint.trees.clone())
        .unwrap_or_default()
}

/// A request is held as an ask the user answers: its grant on it, allow-once and deny offered, an alarm for its time.
#[test]
fn test_a_request_is_held_as_an_ask_carrying_its_grant() {
    let mut run = Run::enqueued();
    let events = run.command(request(REQUEST, home_write())).unwrap();
    let [RunEvent::RunAsked(asked)] = events.as_slice() else {
        panic!("{events:?}")
    };
    assert_eq!(asked.request_id, REQUEST);
    assert_eq!(asked.grant, Some(home_write()));
    let offered: Vec<&str> = asked.options.iter().map(|o| o.id.as_str()).collect();
    assert_eq!(offered, ["allow-once", "deny"]);
    let state = run.state();
    let ask = state.ask(REQUEST).expect("held");
    assert_eq!(ask.status, AskStatus::Waiting);
    assert!(
        !ask.alarm_id.is_empty(),
        "an ask with a time arms its alarm"
    );
}

/// The same request id sent twice is one ask: the second records nothing.
#[test]
fn test_a_resent_request_is_one_ask() {
    let mut run = Run::enqueued();
    run.command(request(REQUEST, home_write())).unwrap();
    let again = run.command(request(REQUEST, home_write())).unwrap();
    assert!(again.is_empty());
    assert_eq!(run.state().asks.len(), 1);
}

/// Answered allow, the ask extends the run's footprint by the grant, its origin the ask.
#[test]
fn test_an_allowed_ask_extends_the_footprint() {
    let mut run = Run::enqueued();
    run.command(request(REQUEST, home_write())).unwrap();
    let events = run.command(answer(REQUEST, "allow-once")).unwrap();
    assert!(matches!(
        events.as_slice(),
        [
            RunEvent::RunAskSettled(RunAskSettled {
                outcome: RunAskSettledOutcome::Answered(_),
                ..
            }),
            RunEvent::GrantExtended(_)
        ]
    ));
    let trees = footprint_trees(&run);
    assert_eq!(trees.len(), 1);
    assert_eq!(trees[0].tree, HOME);
    assert_eq!(trees[0].access, GrantAccess::Write);
    assert_eq!(trees[0].origin, format!("ask:{REQUEST}"));
}

/// Answered deny, or left to expire, the ask extends nothing.
#[test]
fn test_a_denied_ask_extends_nothing() {
    let mut run = Run::enqueued();
    run.command(request(REQUEST, home_write())).unwrap();
    let events = run.command(answer(REQUEST, "deny")).unwrap();
    assert!(
        matches!(events.as_slice(), [RunEvent::RunAskSettled(RunAskSettled { outcome: RunAskSettledOutcome::Answered(a), .. })] if a.kind == OptionKind::RejectOnce)
    );
    assert!(footprint_trees(&run).is_empty());
}

/// An answer to an ask that is no grant's extends nothing, and an allow of one a second time is refused as settled.
#[test]
fn test_an_ask_settles_once_and_extends_once() {
    let mut run = Run::enqueued();
    run.command(request(REQUEST, home_write())).unwrap();
    run.command(answer(REQUEST, "allow-once")).unwrap();
    let (code, _) = run.command(answer(REQUEST, "allow-once")).unwrap_err();
    assert_eq!(code, "runs-ask-settled");
    assert_eq!(footprint_trees(&run).len(), 1);
}

/// A request on an ended run is refused.
#[test]
fn test_a_request_on_an_ended_run_is_refused() {
    let mut run = Run::enqueued();
    run.fact(
        RecordRunExited {
            detail: String::new(),
            code: 0,
            signal: 0,
            diagnosis: Default::default(),
        },
        "exit",
    );
    let (code, _) = run.command(request(REQUEST, home_write())).unwrap_err();
    assert_eq!(code, "runs-ended");
}

/// A request that names nothing the gate could judge is refused as malformed, each way it can be.
#[test]
fn test_a_malformed_request_is_refused() {
    let write = [GrantOp::ReplaceFile];
    let cases = [
        (
            "no tree",
            want("", &["content/a"], GrantAccess::Write, &write),
        ),
        ("no path", want(HOME, &[], GrantAccess::Write, &write)),
        (
            "no operation",
            want(HOME, &["content/a"], GrantAccess::Write, &[]),
        ),
        (
            "escaping path",
            want(HOME, &["content/../x"], GrantAccess::Write, &write),
        ),
        (
            "absolute path",
            want(HOME, &["/etc/x"], GrantAccess::Write, &write),
        ),
    ];
    for (what, grant) in cases {
        let mut run = Run::enqueued();
        let (code, _) = run.command(request(REQUEST, grant)).unwrap_err();
        assert_eq!(code, "runs-grant-malformed", "{what}");
        assert!(run.state().asks.is_empty(), "{what}");
    }
}

/// A container runner's mounts are fixed at launch: a home-tree write is refused `needs-relaunch`, while a read, a project tree and a host runner are not.
#[test]
fn test_a_home_write_from_a_container_needs_a_relaunch() {
    let mut run = Run::enqueued();
    run.fact(started_in("container-rootless"), "started:1");
    let (code, args) = run.command(request(REQUEST, home_write())).unwrap_err();
    assert_eq!(code, "runs-needs-relaunch");
    assert_eq!(args["tree"], HOME);
    assert!(run.state().asks.is_empty());

    let project = want(
        OWN,
        &["content/"],
        GrantAccess::Write,
        &[GrantOp::ReplaceFile],
    );
    assert!(run.command(request("g-2", project)).is_ok());
    let read = want(HOME, &["content/"], GrantAccess::Read, &[]);
    assert!(run.command(request("g-3", read)).is_ok());

    let mut host = Run::enqueued();
    host.fact(started_in("host"), "started:1");
    assert!(host.command(request(REQUEST, home_write())).is_ok());
}
