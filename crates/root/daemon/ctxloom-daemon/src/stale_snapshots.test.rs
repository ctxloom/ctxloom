//! A snapshot stored under a state type the build does not declare is ignored: angzarr offers a
//! snapshot only when its type is the aggregate's declared state, so a fold change that bumps its
//! state package leaves the old snapshots unread and the stream replays from its events. Over the
//! real store under a temporary home; nothing is purged.

use std::sync::Arc;

use angzarr_embedded::angzarr_ports::{Append, EventStore as _, Write};
use angzarr_embedded::angzarr_proto::v1::Snapshot;
use angzarr_embedded::angzarr_store_sqlite::SqliteStore;
use angzarr_embedded::v1::{CommandBook, Cover, Uuid};
use angzarr_embedded::{Any, CommandBookExt as _, SnapshotStore as _, StreamRef};
use prost::Message as _;
use run_ports::Edge as _;

use crate::{InProcessCore, Projectors};

const HARP: &str = "amber-swift-owl";
const FROM_THE_SNAPSHOT: &str = "from-the-snapshot";

/// The state type the sessions aggregate declares, and the one an earlier build declared.
const CURRENT: &str = "/ctxloom.sessions.state.v1.SessionState";
const EARLIER: &str = "/ctxloom.sessions.v1.SessionState";

type Adapter = sessions::adapters::Session<sessions::SessionAggregate>;

fn cover() -> Cover {
    Cover {
        aggregate: sessions::SESSION_DOMAIN.to_string(),
        root: Some(Uuid::from_bytes([7; 16])),
        edition: None,
    }
}

/// The daemon's core over a real store under a temporary home, one session minted on it.
#[expect(
    clippy::disallowed_methods,
    reason = "a test store of its own, the one writer"
)]
async fn minted() -> (InProcessCore<SqliteStore>, Arc<file_system::Rooted>) {
    let fs = Arc::new(file_system::Rooted::temp().unwrap());
    let store = ctxloom_store_sqlite::Stores::new(fs.clone(), "/home/u")
        .open()
        .await
        .unwrap();
    let core = InProcessCore::start_with(store, Projectors::filled).await;
    let mint = sessions::MintSession {
        harp: HARP.to_string(),
        project_id: "calm-otter".to_string(),
        project_dir: "/w".to_string(),
        output_dir: "/o".to_string(),
        engine: "claude-code".to_string(),
        origin: sessions::Origin::Session,
        started_at: None,
        depth: 0,
        owner: None,
        workspace: String::new(),
        title: None,
        runtime: String::new(),
    };
    core.edge()
        .handle(CommandBook::command_of(
            cover(),
            &sessions::SessionCommand::from(mint),
        ))
        .await
        .unwrap_or_else(|failure| panic!("{failure:?}"));
    (core, fs)
}

/// The harp of the session as the kernel loads it now.
async fn loaded_harp(core: &InProcessCore<SqliteStore>) -> String {
    let shared = core.share();
    let (stream, _) = shared
        .kernel()
        .load::<Adapter, SqliteStore>(core.store(), &cover())
        .await
        .unwrap();
    stream.state().state().harp.clone()
}

/// The snapshot the core wrote at the mint, its state replaced by a session of another harp under
/// the type URL `url`.
async fn rewritten_as(core: &InProcessCore<SqliteStore>, url: &str) {
    let cover = cover();
    let stream = StreamRef::try_from(&cover).unwrap();
    let mut snapshot: Snapshot = core
        .store()
        .read_snapshot(stream)
        .await
        .unwrap()
        .expect("the mint was snapshotted");
    let mut state = sessions_proto::state::v1::SessionState::decode(
        snapshot
            .state
            .as_ref()
            .expect("the snapshot holds a state")
            .value
            .as_ref(),
    )
    .unwrap();
    state.harp = FROM_THE_SNAPSHOT.to_string();
    snapshot.state = Some(Any {
        type_url: url.to_string(),
        value: state.encode_to_vec().into(),
    });
    // A snapshot lands in a write of its stream's; this one appends no page.
    let head = core.store().read(stream, 0, None).await.unwrap();
    core.store()
        .write(Write {
            events: Some(Append {
                stream,
                expected: head.next_sequence,
                pages: &[],
                snapshot: Some(&snapshot),
            }),
            ..Write::by("a test")
        })
        .await
        .unwrap();
}

/// A snapshot under the declared state type is the state a load starts from; the same snapshot
/// under an earlier build's state type is skipped, and the stream's events fold instead.
#[tokio::test]
async fn a_snapshot_under_an_old_state_type_is_ignored_and_the_stream_replays() {
    let (core, _home) = minted().await;
    assert_eq!(
        loaded_harp(&core).await,
        HARP,
        "the events fold to the mint"
    );

    rewritten_as(&core, CURRENT).await;
    assert_eq!(
        loaded_harp(&core).await,
        FROM_THE_SNAPSHOT,
        "a snapshot of the declared state is used"
    );

    rewritten_as(&core, EARLIER).await;
    assert_eq!(
        loaded_harp(&core).await,
        HARP,
        "a snapshot of an earlier state type is skipped and the stream replays"
    );
}
