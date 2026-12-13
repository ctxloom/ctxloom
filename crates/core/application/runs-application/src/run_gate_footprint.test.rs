//! The run gate's footprint check: a library command a runner sends is owned
//! only when its tree and path are inside the footprint the run was enqueued
//! with. Each refusal is forced by sending the command it is about through
//! `stamp` and asking `owns` of the result, the re-check the listener makes.

use std::sync::Arc;

use angzarr_coordinator::{Arrival, BodyKind, Credential, Gate};
use angzarr_embedded::v1::{command_page, Command, CommandBook, CommandPage, Cover, Uuid};
use angzarr_embedded::Payload;
use library_tree::{tree_root, LibraryCommand, ReplaceFile, LIBRARY_DOMAIN};
use run_ports::{Bearer, Token, TokenSource};
use runs::{Footprint, GrantAccess, GrantOp, TreeGrant};
use sessions::LaunchChild;

use crate::gate::url;
use crate::run_gate::{run_allowlist, ChildEvidence, ChildPlans, RunFacts, RunGate, RunRecord};
use crate::{Identity, MemoryRunRecords, RunRecords, Runner};

const RUN: &str = "5f0c7a52-1111-5111-8111-000000000001";
const OWN: &str = "projects/calm-otter/checkouts/amber-owl/library";
const HOME: &str = "users/me/library";

fn key() -> Token {
    Token::from_bytes([77; 32])
}

struct NoPlans;

impl ChildPlans for NoPlans {
    fn plan(&self, _: &RunFacts, _: &LaunchChild) -> Option<ChildEvidence> {
        None
    }

    fn owner_place(&self, _: &RunFacts) -> Option<crate::OwnerPlace> {
        None
    }
}

struct Fixed;

impl TokenSource for Fixed {
    fn mint(&self) -> Token {
        key()
    }
}

fn grant(tree: &str, paths: &[&str], access: GrantAccess, ops: &[GrantOp]) -> TreeGrant {
    TreeGrant {
        tree: tree.to_string(),
        paths: paths.iter().map(ToString::to_string).collect(),
        access,
        ops: ops.to_vec(),
        etag_required: false,
        max_changes: 0,
        origin: "default".to_string(),
    }
}

/// Own checkout writable under `content/`, the home library read-only.
fn footprint() -> Footprint {
    Footprint {
        trees: vec![
            grant(
                OWN,
                &["content/"],
                GrantAccess::Write,
                &[GrantOp::ReplaceFile],
            ),
            grant(HOME, &["content/"], GrantAccess::Read, &[]),
        ],
    }
}

fn record(footprint: Option<Footprint>) -> RunRecord {
    RunRecord {
        facts: RunFacts {
            identity: Identity {
                run: Uuid::from_bytes([1; 16]),
                session: Uuid::from_bytes([2; 16]),
                incarnation: 1,
                harp: "owl".to_string(),
                depth: 0,
            },
            project_id: "calm-otter".to_string(),
        },
        delegation_limit: 3,
        fact_urls: Vec::new(),
        bootstrap: Token::from_bytes([42; 32]).digest(),
        attach: Some(key().digest()),
        footprint,
    }
}

/// The identity a run holding `footprint` is admitted as.
fn admitted(footprint: Option<Footprint>) -> (RunGate, Runner) {
    let store = Arc::new(MemoryRunRecords::default());
    store.launched(RUN, record(footprint));
    let gate = RunGate::new(
        Arc::clone(&store) as Arc<dyn RunRecords>,
        Arc::new(NoPlans),
        Arc::new(Fixed),
    );
    let bearer = Bearer::compose(RUN, &key());
    let credential = Credential::bearer(bearer.expose().as_bytes());
    let runner = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(gate.identify(Arrival::Loopback, Some(&credential)))
        .expect("admitted")
        .identity()
        .clone();
    (gate, runner)
}

fn library_cover(tree: &str) -> Cover {
    Cover {
        domain: LIBRARY_DOMAIN.to_string(),
        root: Some(tree_root(tree)),
        edition: None,
    }
}

fn replace(tree: &str, path: &str) -> LibraryCommand {
    ReplaceFile {
        name: tree.to_string(),
        path: path.to_string(),
        base_oid: "b".to_string(),
        new_oid: "n".to_string(),
        ..ReplaceFile::default()
    }
    .into()
}

fn sent(command: &LibraryCommand, cover: Cover) -> CommandBook {
    CommandBook {
        cover: Some(cover),
        page: Some(CommandPage {
            body: Some(command_page::Body::Command(Command {
                payload: Some(command.to_any()),
                handling: None,
            })),
            ..CommandPage::default()
        }),
    }
}

/// Whether the listener, after the stamp, still lets the runner write the book.
fn owned_after_stamp(footprint: Option<Footprint>, command: &LibraryCommand, cover: Cover) -> bool {
    let (gate, runner) = admitted(footprint);
    let stamped = gate.stamp(&runner, sent(command, cover));
    gate.owns(&runner, &stamped.cover.expect("still addressed"))
}

/// A replace inside the run's own tree and path set is owned, and reaches the library stream of that tree.
#[test]
fn test_a_replace_inside_the_footprint_is_owned() {
    let command = replace(OWN, "content/bundles/v2/a.md");
    assert!(owned_after_stamp(
        Some(footprint()),
        &command,
        library_cover(OWN)
    ));
}

/// A path outside the set, a tree outside the footprint, a read-only tree and no footprint at all each leave the runner no stream: the re-check refuses.
#[test]
fn test_what_the_footprint_does_not_cover_is_not_owned() {
    let cases = [
        (
            "a path outside the set",
            Some(footprint()),
            replace(OWN, "remotes.yaml"),
            OWN,
        ),
        (
            "an escaping path",
            Some(footprint()),
            replace(OWN, "content/../remotes.yaml"),
            OWN,
        ),
        (
            "a tree outside the footprint",
            Some(footprint()),
            replace("projects/other/checkouts/x/library", "content/a.md"),
            "projects/other/checkouts/x/library",
        ),
        (
            "a read-only tree",
            Some(footprint()),
            replace(HOME, "content/a.md"),
            HOME,
        ),
        ("no footprint", None, replace(OWN, "content/a.md"), OWN),
    ];
    for (what, footprint, command, tree) in cases {
        assert!(
            !owned_after_stamp(footprint, &command, library_cover(tree)),
            "{what}"
        );
    }
}

/// A command whose cover names another tree than its own `name` is refused, so the footprint judged is the stream written.
#[test]
fn test_a_cover_that_is_not_the_commands_tree_is_not_owned() {
    let command = replace(OWN, "content/a.md");
    assert!(!owned_after_stamp(
        Some(footprint()),
        &command,
        library_cover(HOME)
    ));
}

/// A library stream is no runner's without a footprint tree of its root, whatever it sends.
#[test]
fn test_a_library_cover_is_owned_only_for_a_footprint_tree() {
    let (gate, runner) = admitted(Some(footprint()));
    assert!(gate.owns(&runner, &library_cover(OWN)));
    assert!(!gate.owns(
        &runner,
        &library_cover("projects/other/checkouts/x/library")
    ));
    let (gate, runner) = admitted(None);
    assert!(!gate.owns(&runner, &library_cover(OWN)));
}

/// The run's list admits its library intents and a grant request, and nothing of the user's, the janitor's or the run's own answers.
#[test]
fn test_the_allowlist_admits_library_intents_and_grant_requests_only() {
    let list = run_allowlist();
    for admitted in [
        url::<library_tree::ReplaceFile>(),
        url::<library_tree::CreateDirectory>(),
        url::<library_tree::TrashPath>(),
        url::<library_tree::MovePath>(),
        url::<library_tree::RunSequence>(),
        url::<runs::RequestGrant>(),
    ] {
        assert!(
            list.permits_body(BodyKind::Command, &admitted).is_ok(),
            "{admitted}"
        );
    }
    for refused in [
        url::<library_tree::PurgeTrash>(),
        url::<runs::AnswerRunAsk>(),
        url::<runs::EnqueueRun>(),
    ] {
        assert!(
            list.permits_body(BodyKind::Command, &refused).is_err(),
            "{refused}"
        );
    }
}

/// The code the gate gives a refused book, none for one it allows or one that is no library command.
fn denial_of(
    footprint: Option<Footprint>,
    command: &LibraryCommand,
    cover: Cover,
) -> Option<String> {
    let (gate, runner) = admitted(footprint);
    gate.denial(&runner, &sent(command, cover))
        .map(|denied| coded_diagnostic::Diagnostic::code(&denied).to_string())
}

/// Each refusal the gate makes says why by a stable code, so a runner can tell asking, re-planning and never apart; an allowed command has none.
#[test]
fn test_each_refusal_says_why_by_its_code() {
    let fp = || Some(footprint());
    let ok = replace(OWN, "content/a.md");
    assert_eq!(denial_of(fp(), &ok, library_cover(OWN)), None);
    let cases = [
        (
            "ask: a path outside the set",
            replace(OWN, "remotes.yaml"),
            OWN,
            "runs-application-footprint-path-outside",
        ),
        (
            "ask: a tree it holds no write on",
            replace(HOME, "content/a.md"),
            HOME,
            "runs-application-footprint-no-grant",
        ),
        (
            "never: a path that is not plain",
            replace(OWN, "content/../remotes.yaml"),
            OWN,
            "runs-application-footprint-path-not-normal",
        ),
        (
            "never: the stream of another tree",
            ok.clone(),
            HOME,
            "runs-application-footprint-wrong-stream",
        ),
    ];
    for (what, command, tree, code) in cases {
        let got = denial_of(fp(), &command, library_cover(tree));
        assert_eq!(got.as_deref(), Some(code), "{what}");
    }
}

/// A replace the grant requires a base for is refused with the code that says to plan again, and a command no run may send with the one that says never.
#[test]
fn test_replanning_and_never_are_told_apart() {
    let mut grant = grant(
        OWN,
        &["content/"],
        GrantAccess::Write,
        &[GrantOp::ReplaceFile],
    );
    grant.etag_required = true;
    let fp = Footprint { trees: vec![grant] };
    let unplanned = ReplaceFile {
        name: OWN.to_string(),
        path: "content/a.md".to_string(),
        ..ReplaceFile::default()
    };
    assert_eq!(
        denial_of(Some(fp), &unplanned.into(), library_cover(OWN)).as_deref(),
        Some("runs-application-footprint-base-oid-required")
    );
    let purge: LibraryCommand = library_tree::PurgeTrash {
        name: OWN.to_string(),
        request_id: "r".to_string(),
        age_days: 9,
        writer: String::new(),
    }
    .into();
    assert_eq!(
        denial_of(Some(footprint()), &purge, library_cover(OWN)).as_deref(),
        Some("runs-application-footprint-not-a-runs-command")
    );
}
