//! The survey of the dead letters the store keeps.

use angzarr_embedded::testing::MemoryStore;
use angzarr_embedded::v1::{angzarr_dead_letter::Why, AngzarrDeadLetter, Cover, Diagnostic, Uuid};
use angzarr_embedded::EventStore;
use angzarr_embedded::{DeadLetter, DeadLetterAt, StreamRef, Write};

use super::{finding, harp_of, stuck_letter, survey};

fn letter(domain: &str, component: &str, root: u8, why: Why) -> DeadLetter {
    DeadLetter {
        stream: Cover {
            aggregate: domain.to_string(),
            root: Some(Uuid::from_bytes([root; 16])),
            edition: None,
        },
        at: DeadLetterAt::Sequence(3),
        letter: AngzarrDeadLetter {
            source_component: component.to_string(),
            why: Some(why),
            ..AngzarrDeadLetter::default()
        },
    }
}

fn reason(code: &str) -> Why {
    Why::Reason(Diagnostic {
        code: code.to_string(),
        typed_args: Vec::new(),
    })
}

async fn keep(store: &MemoryStore, letters: &[DeadLetter]) {
    let owner = letters[0].letter.source_component.clone();
    let write = Write {
        dead_letters: letters,
        ..Write::by(&owner)
    };
    store.write(write).await.expect("the letters are kept");
}

/// A store keeping no letter surveys as none.
#[tokio::test]
async fn an_empty_store_has_no_letters() {
    assert!(survey(&MemoryStore::new()).await.unwrap().is_empty());
}

/// Letters of different aggregates' streams are all surveyed.
#[tokio::test]
async fn letters_of_every_aggregate_are_surveyed() {
    let store = MemoryStore::new();
    keep(
        &store,
        &[letter("sessions", "session-index", 1, reason("A"))],
    )
    .await;
    keep(&store, &[letter("trust", "trust-index", 2, reason("B"))]).await;
    let found = survey(&store).await.unwrap();
    let mut components: Vec<_> = found
        .iter()
        .map(|l| l.letter.source_component.as_str())
        .collect();
    components.sort_unstable();
    assert_eq!(components, ["session-index", "trust-index"]);
}

/// A reason's why is its code; a refusal's is its type's name.
#[test]
fn the_why_is_the_reason_code_or_the_refusal_type() {
    let coded = letter("sessions", "c", 1, reason("ANGZARR_REASON_X"));
    assert_eq!(finding(&coded).why, "ANGZARR_REASON_X");
    let refusal = letter(
        "sessions",
        "c",
        1,
        Why::Refusal(angzarr_embedded::Any {
            type_url: "type.googleapis.com/ctxloom.sessions.v1.NoSession".to_string(),
            value: Default::default(),
        }),
    );
    assert_eq!(finding(&refusal).why, "ctxloom.sessions.v1.NoSession");
}

/// The finding names the component and the stream the letter is about.
#[test]
fn the_finding_names_component_and_stream() {
    let found = finding(&letter("sessions", "session-index", 1, reason("A")));
    assert_eq!(found.component, "session-index");
    assert!(found.stream.starts_with("sessions/"), "{}", found.stream);
    let _ = StreamRef::try_from(&letter("sessions", "c", 1, reason("A")).stream).unwrap();
}

/// The doctor source, asked from a worker of a multi-threaded runtime (as a served request is),
/// answers the findings of the letters the store keeps.
#[tokio::test(flavor = "multi_thread")]
async fn the_doctor_source_answers_from_a_runtime_worker() {
    let store = std::sync::Arc::new(MemoryStore::new());
    keep(
        &store,
        &[letter("sessions", "session-index", 1, reason("A"))],
    )
    .await;
    let ask = super::source(store, daemon_board::Boards::default());
    let found = ask().unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].component, "session-index");
}

/// A letter is told by its stream, its place, its component and its reason; a place is a sequence
/// or a command's id, so two letters of one stream differ.
#[test]
fn the_plans_letter_names_stream_place_component_and_reason() {
    let mut kept = letter("sessions", "session-index", 1, reason("WHY"));
    let told = stuck_letter(&kept);
    assert_eq!(told.aggregate, "sessions");
    assert_eq!(told.root, uuid::Uuid::from_bytes([1; 16]).to_string());
    assert_eq!(told.at, "seq:3");
    assert_eq!(told.component, "session-index");
    assert_eq!(told.why, "WHY");
    kept.at = DeadLetterAt::Command(uuid::Uuid::from_bytes([2; 16]));
    assert_eq!(
        stuck_letter(&kept).at,
        format!("command:{}", uuid::Uuid::from_bytes([2; 16]))
    );
}

/// The store's letters are the daemon's source for the plan, the same survey as doctor's.
#[tokio::test]
async fn the_store_is_the_plans_source_of_letters() {
    use daemon_application::StuckLetters as _;
    let store = std::sync::Arc::new(MemoryStore::new());
    keep(
        &store,
        &[letter("sessions", "session-index", 1, reason("A"))],
    )
    .await;
    let told = super::StoreLetters(store).survey().await.unwrap();
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].component, "session-index");
}

/// The session a letter is about, named by its harp: a session stream's own, and a run stream's
/// session's. A stream the board does not hold, and another aggregate's, name none.
#[test]
fn a_letter_names_the_session_harp_the_board_holds() {
    use angzarr_embedded::v1::{event_page, EventBook, EventPage};
    use angzarr_embedded::Payload as _;
    let session = "0c0c0c0c-0c0c-0c0c-0c0c-0c0c0c0c0c0c";
    let root = Uuid::from_bytes(*uuid::Uuid::parse_str(session).unwrap().as_bytes());
    let minted = sessions::SessionEvent::SessionMinted(sessions::SessionMinted {
        harp: "brisk-copper-moth".to_string(),
        project_id: "calm-otter".to_string(),
        project_dir: "/work".to_string(),
        output_dir: "/work/out".to_string(),
        engine: "claude-code".to_string(),
        origin: sessions::Origin::Agent,
        started_at: None,
        depth: 0,
        owner: None,
        workspace: "none".to_string(),
        title: None,
        runtime: String::new(),
    });
    let book = EventBook {
        cover: Some(Cover {
            aggregate: sessions::SESSION_DOMAIN.to_string(),
            root: Some(root.clone()),
            edition: None,
        }),
        pages: vec![EventPage {
            sequence: Some(angzarr_embedded::v1::Sequence::at(0)),
            body: Some(event_page::Body::Event(minted.to_any())),
            meta: None,
        }],
        next_sequence: Some(angzarr_embedded::v1::Sequence::at(1)),
        snapshot: None,
    };
    let mut board = daemon_board::Board::new();
    board.project(&book).unwrap();
    let on = |domain: &str, root: &Uuid| {
        let mut kept = letter(domain, "c", 1, reason("A"));
        kept.stream.root = Some(root.clone());
        kept
    };
    assert_eq!(
        harp_of(&board, &on("sessions", &root)).as_deref(),
        Some("brisk-copper-moth")
    );
    let unheld = Uuid::from_bytes([9; 16]);
    assert_eq!(harp_of(&board, &on("sessions", &unheld)), None);
    assert_eq!(harp_of(&board, &on("trust", &root)), None);
}
