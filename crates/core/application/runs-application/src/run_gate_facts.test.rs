//! A run's library FACTS (design 5, S13): the step's record, its failure
//! and the tree observed after a step, each on the
//! library stream of a tree the footprint WRITES, and nowhere else. Each
//! refusal is forced through `stamp` and `owns`, the re-check the listener
//! makes, and answered with the code and class the runner acts on.

use std::sync::Arc;

use angzarr_coordinator::{Arrival, BodyKind, Credential, Gate};
use angzarr_embedded::v1::{command_page, CommandBook, CommandPage, Cover, Fact, FactOrigin, Uuid};
use angzarr_embedded::{Domain, Payload};
use library_tree::{tree_root, LIBRARY_DOMAIN};
use run_ports::{Bearer, Token, TokenSource};
use runs::{Footprint, GrantAccess, GrantOp, TreeGrant};
use sessions::LaunchChild;

use crate::footprint::DenialClass;
use crate::gate::url;
use crate::run_gate::{ChildEvidence, ChildPlans, RunFacts, RunGate, RunRecord};
use crate::{library_fact_urls, Identity, MemoryRunRecords, RunRecords, Runner};

const RUN: &str = "5f0c7a52-1111-5111-8111-000000000001";
const OWN: &str = "projects/calm-otter/checkouts/amber-owl/library";
const HOME: &str = "users/me/library";
const ELSEWHERE: &str = "projects/other/checkouts/x/library";

fn key() -> Token {
    Token::from_bytes([77; 32])
}

struct NoPlans;

impl ChildPlans for NoPlans {
    fn plan(&self, _: &RunFacts, _: &LaunchChild) -> Option<ChildEvidence> {
        None
    }
}

struct Fixed;

impl TokenSource for Fixed {
    fn mint(&self) -> Token {
        key()
    }
}

fn grant(tree: &str, access: GrantAccess) -> TreeGrant {
    TreeGrant {
        tree: tree.to_string(),
        paths: vec!["content/".to_string()],
        access,
        ops: vec![GrantOp::ReplaceFile],
        etag_required: false,
        max_changes: 0,
        origin: "default".to_string(),
    }
}

/// Write on the run's own checkout, read on the home library.
fn footprint() -> Footprint {
    Footprint {
        trees: vec![
            grant(OWN, GrantAccess::Write),
            grant(HOME, GrantAccess::Read),
        ],
    }
}

fn admitted() -> (RunGate, Runner) {
    let store = Arc::new(MemoryRunRecords::default());
    store.launched(
        RUN,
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
            fact_urls: library_fact_urls(),
            bootstrap: Token::from_bytes([42; 32]).digest(),
            attach: Some(key().digest()),
            footprint: Some(footprint()),
        },
    );
    let gate = RunGate::new(
        Arc::clone(&store) as Arc<dyn RunRecords>,
        Arc::new(NoPlans),
        Arc::new(Fixed),
    );
    let credential = Credential::bearer(Bearer::compose(RUN, &key()).expose().as_bytes());
    let principal = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(gate.identify(Arrival::Loopback, Some(&credential)))
        .expect("admitted");
    assert!(
        library_fact_urls().iter().all(|fact| principal
            .allowlist()
            .permits_body(BodyKind::Fact, fact)
            .is_ok()),
        "the record's list admits each library fact"
    );
    (gate, principal.identity().clone())
}

fn fact_on(tree: &str, fact: angzarr_embedded::Any, id: &str) -> CommandBook {
    CommandBook {
        cover: Some(Cover {
            domain: LIBRARY_DOMAIN.to_string(),
            root: Some(tree_root(tree)),
            edition: None,
        }),
        page: Some(CommandPage {
            body: Some(command_page::Body::Fact(Fact {
                payload: Some(fact),
                origin: Some(FactOrigin {
                    external_id: id.to_string(),
                    description: String::new(),
                }),
            })),
            ..CommandPage::default()
        }),
    }
}

fn packed(fact: impl angzarr_embedded::markup::DomainMessage) -> angzarr_embedded::Any {
    angzarr_embedded::Any::from_msg(&fact.to_wire()).expect("a wire message encodes")
}

fn step_done() -> angzarr_embedded::Any {
    packed(library_tree::RecordStepDone::default())
}

fn step_failed() -> angzarr_embedded::Any {
    packed(library_tree::RecordStepFailed::default())
}

fn observed() -> angzarr_embedded::Any {
    packed(library_tree::RecordTreeObserved {
        name: String::new(),
        kind: library_tree::TreeKind::Checkout,
        base_cause: String::new(),
        head_before: String::new(),
        head_after: String::new(),
        tree_after: String::new(),
        changes: Vec::new(),
        dirty_after: Vec::new(),
        baseline: false,
    })
}

/// What the listener lets through after the stamp.
fn owned_after_stamp(book: CommandBook) -> bool {
    let (gate, runner) = admitted();
    let stamped = gate.stamp(&runner, book);
    gate.owns(&runner, &stamped.cover.expect("addressed"))
}

/// The library facts a run may record are exactly these three, and none is a session's or a run's fact.
#[test]
fn test_the_library_fact_list_is_exactly_the_three_and_adds_no_other_domain() {
    let mut listed = library_fact_urls();
    let mut wanted = vec![
        url::<library_tree::RecordStepDone>(),
        url::<library_tree::RecordStepFailed>(),
        url::<library_tree::RecordTreeObserved>(),
    ];
    listed.sort();
    wanted.sort();
    assert_eq!(listed, wanted);
    let others: Vec<String> = <sessions::SessionAggregate as Domain>::Fact::type_urls()
        .into_iter()
        .chain(<runs::RunAggregate as Domain>::Fact::type_urls())
        .collect();
    assert!(listed.iter().all(|fact| !others.contains(fact)));
}

/// Each library fact on the run's own writable tree is owned: the stamp leaves its cover.
#[test]
fn test_each_library_fact_on_a_write_tree_is_owned() {
    for fact in [step_done(), step_failed(), observed()] {
        assert!(owned_after_stamp(fact_on(OWN, fact, "k")));
    }
}

/// A fact on a tree outside the footprint, and each on a tree the footprint only reads, is refused: no stream is left for it.
#[test]
fn test_a_library_fact_off_the_footprint_or_on_a_read_tree_is_refused() {
    for tree in [ELSEWHERE, HOME] {
        for fact in [step_done(), step_failed(), observed()] {
            assert!(!owned_after_stamp(fact_on(tree, fact, "k")), "{tree}");
        }
    }
}

/// The refusal says why: a stable code and the class a runner acts on, for each of the three.
#[test]
fn test_a_refused_library_fact_carries_its_code_and_says_ask() {
    use coded_diagnostic::Diagnostic;
    let (gate, runner) = admitted();
    for (tree, fact) in [
        (ELSEWHERE, step_done()),
        (HOME, step_failed()),
        (HOME, observed()),
    ] {
        let denied = gate
            .denial(&runner, &fact_on(tree, fact, "k"))
            .expect("refused");
        assert_eq!(denied.code(), "runs-application-footprint-no-grant");
        assert_eq!(denied.class(), DenialClass::Ask);
    }
    assert!(gate
        .denial(&runner, &fact_on(OWN, step_done(), "k"))
        .is_none());
}

fn abandon_on(tree: &str) -> CommandBook {
    let command: library_tree::LibraryCommand = library_tree::AbandonIntent {
        name: tree.to_string(),
        request_id: "r1".to_string(),
        by_cause: "c".to_string(),
        writer: "w".to_string(),
    }
    .into();
    CommandBook {
        cover: Some(Cover {
            domain: LIBRARY_DOMAIN.to_string(),
            root: Some(tree_root(tree)),
            edition: None,
        }),
        page: Some(CommandPage {
            body: Some(command_page::Body::Command(angzarr_embedded::v1::Command {
                payload: Some(command.to_any()),
                handling: None,
            })),
            ..CommandPage::default()
        }),
    }
}

/// A run may abandon an intent of a tree its footprint writes, whatever path the intent was for: the command names no path.
#[test]
fn test_a_run_may_abandon_an_intent_on_a_tree_it_writes() {
    assert!(owned_after_stamp(abandon_on(OWN)));
}

/// An abandon on a tree the footprint only reads, or does not name, is refused as no grant, to be asked for.
#[test]
fn test_an_abandon_off_the_footprint_or_on_a_read_tree_is_refused() {
    use coded_diagnostic::Diagnostic;
    let (gate, runner) = admitted();
    for tree in [HOME, ELSEWHERE] {
        assert!(!owned_after_stamp(abandon_on(tree)), "{tree}");
        let denied = gate.denial(&runner, &abandon_on(tree)).expect("refused");
        assert_eq!(denied.code(), "runs-application-footprint-no-grant");
        assert_eq!(denied.class(), DenialClass::Ask);
    }
    assert!(gate.denial(&runner, &abandon_on(OWN)).is_none());
}

/// A command sent to another tree's stream than the one it names is still refused: the abandon is judged as every library command is.
#[test]
fn test_an_abandon_addressed_to_another_trees_stream_is_refused() {
    let mut book = abandon_on(OWN);
    book.cover = Some(Cover {
        domain: LIBRARY_DOMAIN.to_string(),
        root: Some(tree_root(HOME)),
        edition: None,
    });
    assert!(!owned_after_stamp(book));
}

/// The library commands a run may send are exactly these six, read from every command the library handles.
#[test]
fn test_the_run_list_of_library_commands_is_exactly_the_six() {
    let (_, runner) = admitted();
    let _ = runner;
    let list = crate::run_allowlist();
    let mut permitted: Vec<String> =
        <library_tree::LibraryAggregate as Domain>::Command::type_urls()
            .into_iter()
            .filter(|url| list.permits_body(BodyKind::Command, url).is_ok())
            .collect();
    let mut wanted = vec![
        url::<library_tree::ReplaceFile>(),
        url::<library_tree::CreateDirectory>(),
        url::<library_tree::TrashPath>(),
        url::<library_tree::MovePath>(),
        url::<library_tree::RunSequence>(),
        url::<library_tree::AbandonIntent>(),
    ];
    permitted.sort();
    wanted.sort();
    assert_eq!(permitted, wanted);
}
