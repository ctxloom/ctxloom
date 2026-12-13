//! A run's library intents and facts (design 5, S13). A run is allowed NONE of
//! the four messages that would bind it to an intent (`RecordStepDone`,
//! `RecordStepFailed`, `RecordTreeObserved`, `AbandonIntent`): each is refused at
//! the gate by the allowlist, and `test_a_run_is_refused_each_of_the_four_at_the_gate`
//! pins it, so a widening is deliberate.
//!
//! Below that line the tests hold the BINDING MACHINERY a deliberate widening
//! switches on, with a fixture whose record lists the two step facts: the
//! per-run derivation of intent ids, the stamped writer, the grant-path check of
//! an observed path, and the refusals forced through `stamp` and `owns`, the
//! re-check the listener makes, answered with the code and class the runner
//! acts on.

use std::sync::Arc;

use angzarr_coordinator::{Arrival, BodyKind, Credential, Gate};
use angzarr_embedded::markup::DomainMessage;
use angzarr_embedded::v1::{command_page, CommandBook, CommandPage, Cover, Fact, FactOrigin, Uuid};
use angzarr_embedded::{Domain, Payload};
use library_tree::{tree_root, LIBRARY_DOMAIN};
use run_ports::{Bearer, Token, TokenSource};
use runs::{Footprint, GrantAccess, GrantOp, TreeGrant};
use sessions::LaunchChild;

use crate::footprint::DenialClass;
use crate::gate::url;
use crate::run_gate::{ChildEvidence, ChildPlans, RunFacts, RunGate, RunRecord};
use crate::{Identity, MemoryRunRecords, RunRecords, Runner};

/// The step facts a deliberate widening would list on a run's record: the
/// fixture's own, never what the store derives.
fn step_fact_urls() -> Vec<String> {
    vec![
        url::<library_tree::RecordStepDone>(),
        url::<library_tree::RecordStepFailed>(),
    ]
}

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
    admitted_as(1, footprint())
}

/// A run whose id is `byte` repeated, enqueued with `footprint`.
fn admitted_as(byte: u8, footprint: Footprint) -> (RunGate, Runner) {
    let (gate, principal) = admitted_listing(byte, footprint, step_fact_urls());
    assert!(
        step_fact_urls().iter().all(|fact| principal
            .allowlist()
            .permits_body(BodyKind::Fact, fact)
            .is_ok()),
        "the fixture's list admits each step fact"
    );
    (gate, principal.identity().clone())
}

/// A run whose record lists `fact_urls`.
fn admitted_listing(
    byte: u8,
    footprint: Footprint,
    fact_urls: Vec<String>,
) -> (RunGate, angzarr_coordinator::Principal<Runner>) {
    let store = Arc::new(MemoryRunRecords::default());
    store.launched(
        RUN,
        RunRecord {
            facts: RunFacts {
                identity: Identity {
                    run: Uuid::from_bytes([byte; 16]),
                    session: Uuid::from_bytes([2; 16]),
                    incarnation: 1,
                    harp: "owl".to_string(),
                    depth: 0,
                },
                project_id: "calm-otter".to_string(),
            },
            delegation_limit: 3,
            fact_urls,
            bootstrap: Token::from_bytes([42; 32]).digest(),
            attach: Some(key().digest()),
            footprint: Some(footprint),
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
    (gate, principal)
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

/// What the listener lets through after the stamp.
fn owned_after_stamp(book: CommandBook) -> bool {
    let (gate, runner) = admitted();
    let stamped = gate.stamp(&runner, book);
    gate.owns(&runner, &stamped.cover.expect("addressed"))
}

/// A run is refused each of the four at the gate: the step's record, its failure, the tree's observation and the abandon of an intent are on no run's list, whatever its footprint, so a later widening is a deliberate edit of the allowlist and not a side effect. The gate here is given a record that lists none, as the store's records of a write-granted run do (`a_run_with_a_write_grant_is_listed_no_library_fact` holds that half).
#[test]
fn test_a_run_is_refused_each_of_the_four_at_the_gate() {
    let (_, principal) = admitted_listing(1, footprint(), Vec::new());
    for fact in [
        url::<library_tree::RecordStepDone>(),
        url::<library_tree::RecordStepFailed>(),
        url::<library_tree::RecordTreeObserved>(),
    ] {
        assert!(
            principal
                .allowlist()
                .permits_body(BodyKind::Fact, &fact)
                .is_err(),
            "{fact}"
        );
    }
    let abandon = url::<library_tree::AbandonIntent>();
    assert!(
        principal
            .allowlist()
            .permits_body(BodyKind::Command, &abandon)
            .is_err(),
        "{abandon}"
    );
}

/// Each library fact on the run's own writable tree is owned: the stamp leaves its cover.
#[test]
fn test_each_library_fact_on_a_write_tree_is_owned() {
    for fact in [step_done(), step_failed()] {
        assert!(owned_after_stamp(fact_on(OWN, fact, "k")));
    }
}

/// A fact on a tree outside the footprint, and each on a tree the footprint only reads, is refused: no stream is left for it.
#[test]
fn test_a_library_fact_off_the_footprint_or_on_a_read_tree_is_refused() {
    for tree in [ELSEWHERE, HOME] {
        for fact in [step_done(), step_failed()] {
            assert!(!owned_after_stamp(fact_on(tree, fact, "k")), "{tree}");
        }
    }
}

/// The refusal says why: a stable code and the class a runner acts on, for each of the three.
#[test]
fn test_a_refused_library_fact_carries_its_code_and_says_ask() {
    use coded_diagnostic::Diagnostic;
    let (gate, runner) = admitted();
    for (tree, fact) in [(ELSEWHERE, step_done()), (HOME, step_failed())] {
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

/// The library commands a run may send are exactly these five, read from every command the library handles: its writes, never the abandon of an intent.
#[test]
fn test_the_run_list_of_library_commands_is_exactly_the_five() {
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
    ];
    permitted.sort();
    wanted.sort();
    assert_eq!(permitted, wanted);
}

fn library_command_book(
    tree: &str,
    command: library_tree::LibraryCommand,
    id: Option<Uuid>,
) -> CommandBook {
    CommandBook {
        cover: Some(Cover {
            domain: LIBRARY_DOMAIN.to_string(),
            root: Some(tree_root(tree)),
            edition: None,
        }),
        page: Some(CommandPage {
            command_id: id,
            body: Some(command_page::Body::Command(angzarr_embedded::v1::Command {
                payload: Some(command.to_any()),
                handling: None,
            })),
            ..CommandPage::default()
        }),
    }
}

const GIVEN: &str = "5f0c7a52-aaaa-5aaa-8aaa-000000000001";

fn given() -> Uuid {
    Uuid::from_bytes(*uuid::Uuid::parse_str(GIVEN).unwrap().as_bytes())
}

fn replace_command(path: &str) -> library_tree::LibraryCommand {
    library_tree::ReplaceFile {
        name: OWN.to_string(),
        path: path.to_string(),
        base_oid: "b".to_string(),
        new_oid: "n".to_string(),
        ..library_tree::ReplaceFile::default()
    }
    .into()
}

/// The command id the gate sends a run's command on: its intent's request id.
fn command_id_of(book: &CommandBook) -> String {
    let id = book.page.as_ref().and_then(|page| page.command_id.clone());
    uuid::Uuid::from_slice(&id.expect("a command id").value)
        .unwrap()
        .to_string()
}

fn decoded_fact<M: prost::Message + Default>(book: &CommandBook) -> M {
    let Some(command_page::Body::Fact(fact)) =
        book.page.as_ref().and_then(|page| page.body.as_ref())
    else {
        panic!("a fact")
    };
    prost::Message::decode(fact.payload.as_ref().unwrap().value.as_ref()).unwrap()
}

fn step_done_for(request: &str, observed: &[&str]) -> angzarr_embedded::Any {
    packed(library_tree::RecordStepDone {
        request_id: request.to_string(),
        step: 0,
        observed: observed
            .iter()
            .map(|path| library_tree::DirtyPath {
                path: path.to_string(),
                oid: "oid".to_string(),
            })
            .collect(),
        commit: String::new(),
        revision_failed: String::new(),
    })
}

/// Two runs sending the same command id make two intents: the gate sends each on an id of its own run's, the same every time, so a run can name no intent it did not make.
#[test]
fn test_a_runs_intent_ids_are_its_own() {
    let (a, runner_a) = admitted_as(1, footprint());
    let (b, runner_b) = admitted_as(3, footprint());
    let send = |gate: &RunGate, runner: &Runner| {
        command_id_of(&gate.stamp(
            runner,
            library_command_book(OWN, replace_command("content/a.md"), Some(given())),
        ))
    };
    let by_a = send(&a, &runner_a);
    assert_ne!(by_a, GIVEN, "the id is the run's own, not the one it sent");
    assert_ne!(by_a, send(&b, &runner_b), "another run's is another id");
    assert_eq!(by_a, send(&a, &runner_a), "the same id every time");
}

/// A step fact names an intent by the same mapping as the command that made it: the run's own id, and not another run's.
#[test]
fn test_a_step_fact_names_only_its_runs_own_intents() {
    let (a, runner_a) = admitted_as(1, footprint());
    let (b, runner_b) = admitted_as(3, footprint());
    let intent = command_id_of(&a.stamp(
        &runner_a,
        library_command_book(OWN, replace_command("content/a.md"), Some(given())),
    ));
    let request_of = |gate: &RunGate, runner: &Runner, fact: angzarr_embedded::Any| {
        let stamped = gate.stamp(runner, fact_on(OWN, fact, "k"));
        decoded_fact::<<library_tree::RecordStepDone as DomainMessage>::Wire>(&stamped).request_id
    };
    assert_eq!(request_of(&a, &runner_a, step_done_for(GIVEN, &[])), intent);
    assert_ne!(
        request_of(&b, &runner_b, step_done_for(GIVEN, &[])),
        intent,
        "another run naming the same id names an intent of its own"
    );
}

/// A step done records only paths its run's grant covers: a path outside the grant is refused with its code, a path inside is not, and a path that is not plain is never.
#[test]
fn test_a_step_done_observing_a_path_outside_the_grant_is_refused() {
    use coded_diagnostic::Diagnostic;
    let mut limited = footprint();
    limited.trees[0].paths = vec!["docs/".to_string()];
    let (gate, runner) = admitted_as(1, limited);
    let denial = |path: &str| {
        gate.denial(&runner, &fact_on(OWN, step_done_for(GIVEN, &[path]), "k"))
            .map(|denied| denied.code().to_string())
    };
    assert_eq!(denial("docs/a.md"), None);
    assert_eq!(
        denial("src/x.rs").as_deref(),
        Some("runs-application-footprint-path-outside")
    );
    assert_eq!(
        denial("../x").as_deref(),
        Some("runs-application-footprint-path-not-normal")
    );
    assert!(!owned_after_stamp_as(
        &gate,
        &runner,
        fact_on(OWN, step_done_for(GIVEN, &["src/x.rs"]), "k")
    ));
}

fn owned_after_stamp_as(gate: &RunGate, runner: &Runner, book: CommandBook) -> bool {
    let stamped = gate.stamp(runner, book);
    gate.owns(runner, &stamped.cover.expect("addressed"))
}

/// A run's abandon names an intent of its own namespace, and the gate says who decides: the run, whatever writer the command carried, so a run cannot pass an empty or another writer's generation as evidence.
#[test]
fn test_an_abandon_is_stamped_with_the_run_and_names_only_its_own_intent() {
    let (a, runner_a) = admitted_as(1, footprint());
    let (b, runner_b) = admitted_as(3, footprint());
    let abandon = |writer: &str| {
        let command: library_tree::LibraryCommand = library_tree::AbandonIntent {
            name: OWN.to_string(),
            request_id: GIVEN.to_string(),
            by_cause: "c".to_string(),
            writer: writer.to_string(),
        }
        .into();
        library_command_book(OWN, command, None)
    };
    let stamped = |gate: &RunGate, runner: &Runner, writer: &str| {
        let book = gate.stamp(runner, abandon(writer));
        let Some(command_page::Body::Command(command)) = book.page.and_then(|p| p.body) else {
            panic!("a command")
        };
        let Some(Ok(library_tree::LibraryCommand::AbandonIntent(abandon))) = command
            .payload
            .as_ref()
            .map(library_tree::LibraryCommand::from_any)
        else {
            panic!("an abandon")
        };
        abandon
    };
    let by_a = stamped(&a, &runner_a, "");
    assert!(!by_a.writer.is_empty(), "an empty writer is no evidence");
    assert_eq!(
        stamped(&a, &runner_a, "someone-elses-generation").writer,
        by_a.writer
    );
    assert_ne!(stamped(&b, &runner_b, "").writer, by_a.writer);
    assert_ne!(by_a.request_id, GIVEN, "the id is the run's own");
    assert_ne!(stamped(&b, &runner_b, "").request_id, by_a.request_id);
}
