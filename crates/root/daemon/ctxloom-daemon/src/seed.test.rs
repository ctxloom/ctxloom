//! The seed the acceptance tests plant sessions with, and the sessions use
//! cases it plants them for: what it writes is what the commands then read.

use std::time::{Duration, SystemTime};

use crate::fixtures::fs;
use crate::seed::Seed;
use crate::store_tests::Harness;
use crate::TestError;
use ctxloom_compose::fixtures::World;

const HARP: &str = "jolly-mute-magma";

fn seed() -> Seed {
    Seed {
        harp: HARP.to_string(),
        started_ago: 7200,
        ended_ago: Some(3600),
        idle_ago: None,
        lock_free: true,
        transcript: true,
        native: Some(("native-1".to_string(), "/t/native-1.jsonl".to_string())),
        other_files: vec!["notes/plan.md".to_string()],
        ..Seed::default()
    }
}

/// The id of the project the seed planted into.
fn project_id(world: &World) -> String {
    use ports::ProjectIdentity;
    let wiring = world.wiring();
    ctxloom_compose::registry(wiring.fs(), wiring.environment(), harp_names::HarpNames)
        .for_read(None)
        .ok()
        .flatten()
        .map(|known| known.id)
        .expect("the seed registered its project")
}

/// The seeded session's directory: in the ctxloom home, under its project.
fn session_dir(world: &World) -> std::path::PathBuf {
    let wiring = world.wiring();
    session_ports::session_dir(wiring.home(), &project_id(world), HARP)
}

fn ago(secs: u64) -> SystemTime {
    SystemTime::now() - Duration::from_secs(secs)
}

fn near(at: SystemTime, expected: SystemTime) {
    let off = at.duration_since(expected).unwrap_or_else(|e| e.duration());
    assert!(
        off < Duration::from_secs(120),
        "{at:?} is not near {expected:?}"
    );
}

/// The seed writes the authored files and the lock beside the session, each backdated to the
/// session's end, and no transcript file since the transcript is its events (ruling 87a; landlock
/// design 8A).
#[test]
fn the_seed_plants_the_sessions_files_backdated_to_its_end() {
    let world = World::new("seed-files");
    Harness(&world.wiring()).seed_session(&seed()).unwrap();
    let dir = session_dir(&world);
    assert!(!fs().exists(&dir.join("transcripts")).unwrap());
    assert_eq!(
        fs().read_to_string(&dir.join("notes/plan.md")).unwrap(),
        "authored\n"
    );
    // The lock is beside the sessions, in the ctxloom home, not in the
    // session's directory (landlock design 8A).
    let wiring = world.wiring();
    let lock = session_ports::lock_path(wiring.home(), &project_id(&world), HARP);
    assert!(fs().exists(&lock).unwrap());
    for path in [dir.join("notes/plan.md"), lock] {
        near(fs().metadata(&path).unwrap().modified, ago(3600));
    }
}

/// A seeded session has a directory even when no files were planted, since the worktrees and show
/// commands know a session by it.
#[test]
fn a_seeded_session_has_its_directory_with_no_files_planted() {
    let world = World::new("seed-dir");
    let bare = Seed {
        other_files: Vec::new(),
        lock_free: false,
        ..seed()
    };
    Harness(&world.wiring()).seed_session(&bare).unwrap();
    assert!(fs().metadata(&session_dir(&world)).unwrap().kind == file_system::Kind::Dir);
}

/// A session that never ended keeps its files at their write time rather than backdated.
#[test]
fn a_session_that_never_ended_keeps_its_files_as_they_were_written() {
    let world = World::new("seed-live");
    let live = Seed {
        ended_ago: None,
        idle_ago: None,
        ..seed()
    };
    Harness(&world.wiring()).seed_session(&live).unwrap();
    let authored = session_dir(&world).join("notes/plan.md");
    near(
        fs().metadata(&authored).unwrap().modified,
        SystemTime::now(),
    );
}

/// A live seeded session with no transcript, asked for a run, has its first run enqueued, so the
/// capture facts its engine's hooks send have a run to be recorded on, and the run records nothing
/// else of what the engine did.
#[test]
fn a_live_seed_asked_for_a_run_has_its_first_run_enqueued_and_nothing_captured() {
    let world = World::new("seed-run");
    let wiring = world.wiring();
    let live = Seed {
        ended_ago: None,
        idle_ago: None,
        transcript: false,
        run: true,
        ..seed()
    };
    Harness(&wiring).seed_session(&live).unwrap();
    let events = Harness(&wiring).session_events(HARP, Some(1)).unwrap();
    let kinds: Vec<&str> = events
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|row| row["type"].as_str())
        .collect();
    assert!(kinds.contains(&"RunEnqueued"), "{events}");
    assert!(!kinds.contains(&"PromptSubmitted"), "{events}");
    assert!(
        !kinds.contains(&"RunEnded"),
        "a live run stays open: {events}"
    );
}

/// Seeding a name already claimed is refused as a seed error with a detail.
#[test]
fn a_name_already_claimed_is_refused_as_a_seed_error() {
    let world = World::new("seed-claimed");
    let wiring = world.wiring();
    Harness(&wiring).seed_session(&seed()).unwrap();
    match Harness(&wiring).seed_session(&seed()) {
        Err(TestError::Seed { detail }) => assert!(!detail.is_empty()),
        other => panic!("{other:?}"),
    }
}

/// A session seeded on a profile records its loadout on its run, as the daemon assembled it, so the
/// index's record carries it (step 10c U13 harness).
#[test]
fn a_seed_with_a_loadout_records_it_on_the_run() {
    let world = World::new("seed-profile");
    let wiring = world.wiring();
    let loadout = runs::Loadout {
        agent: String::new(),
        profiles: vec!["dev".to_string()],
        bundles: vec!["demo".to_string()],
        ..runs::Loadout::default()
    };
    let on_profile = Seed {
        loadout: Some(loadout.clone()),
        ..seed()
    };
    Harness(&wiring).seed_session(&on_profile).unwrap();
    let events = Harness(&wiring).session_events(HARP, Some(1)).unwrap();
    let recorded: Vec<&serde_json::Value> = events
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["type"] == "LoadoutRecorded")
        .collect();
    assert_eq!(recorded.len(), 1, "{events}");
    assert_eq!(recorded[0]["bundles"], serde_json::json!(["demo"]));
    assert_eq!(recorded[0]["profiles"], serde_json::json!(["dev"]));
}

fn types(events: &serde_json::Value) -> Vec<String> {
    events
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["type"].as_str().unwrap().to_string())
        .collect()
}

/// The seed answers the minted session's UUID, and the session's stream holds its mint and its
/// engine binding, and its first run's the prompt from its fixture transcript, as its hooks would
/// deliver them.
#[test]
fn a_seeded_session_is_minted_bound_and_captured_on_its_stream() {
    let world = World::new("seed-events");
    let wiring = world.wiring();
    let id = Harness(&wiring).seed_session(&seed()).unwrap();
    assert!(uuid::Uuid::parse_str(&id).is_ok(), "{id}");
    let name = Harness(&wiring).session_resource(HARP).unwrap();
    assert_eq!(
        sessions::SessionName::parse(&name)
            .unwrap()
            .id()
            .to_string(),
        id
    );
    let seen = types(&Harness(&wiring).session_events(HARP, None).unwrap());
    for expected in ["SessionMinted", "EngineSessionBound"] {
        assert!(seen.iter().any(|t| t == expected), "{expected} in {seen:?}");
    }
    let run = types(&Harness(&wiring).session_events(HARP, Some(1)).unwrap());
    assert!(
        run.iter().any(|t| t == "PromptSubmitted"),
        "PromptSubmitted in {run:?}"
    );
}

/// How many events the name `harp` holds on its claim stream.
#[expect(
    clippy::disallowed_methods,
    reason = "the daemon crate's test-support reads the store as the daemon's composition does, before any daemon serves"
)]
async fn claims_held(wiring: &ctxloom_compose::Wiring, harp: &str) -> usize {
    use angzarr_embedded::v1::Cover;
    use angzarr_embedded::{EventStore, StreamRef};
    use session_ports::ProjectStores;
    let harness = Harness(wiring);
    let (project, project_harp) = harness.named(None).await.unwrap();
    let mut stores = harness.stores();
    let store = stores.open(&project).await.unwrap();
    let name = sessions::SessionName::new(&project_harp, harp).unwrap();
    let cover = Cover {
        aggregate: sessions::NAMES_DOMAIN.to_string(),
        root: Some(name.root()),
        edition: None,
    };
    let slice = store
        .read(StreamRef::try_from(&cover).unwrap(), 0, None)
        .await
        .unwrap();
    stores.close().await.unwrap();
    slice.pages.len()
}

/// The seed claims the session's name first, as the real mint does, so the name's claim stream
/// holds the claim.
#[test]
fn a_seeded_session_has_claimed_its_name() {
    let world = World::new("seed-claims");
    let wiring = world.wiring();
    let held = || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(claims_held(&wiring, HARP))
    };
    assert_eq!(held(), 0);
    Harness(&wiring).seed_session(&seed()).unwrap();
    assert_eq!(held(), 1);
}

/// A project is born under its one id: named for the first time it is named
/// by its own id, so nothing of it is ever keyed by a second id for a daemon's
/// start to move.
#[test]
fn a_new_project_is_named_by_its_own_id() {
    let world = World::new("seed-names-by-id");
    let wiring = world.wiring();
    Harness(&wiring).seed_session(&seed()).unwrap();
    let (project, harp) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(Harness(&wiring).named(None))
        .unwrap();
    assert_eq!(harp, project.id);
}
