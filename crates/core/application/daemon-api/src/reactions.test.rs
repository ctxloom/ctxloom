//! Step 10c U13: a change reacted to: a watcher's notice, and what a
//! session is owed, collected.

/// A recorded library change becomes a thin notice (tree, cause, request, paths and statuses, instant), intended or external, and only a watcher of its tree, by parent prefix, is sent it.
#[test]
fn a_recorded_change_is_a_thin_notice_to_a_watcher_of_its_tree() {
    use super::{notice_of, watches};
    let recorded = library_checkout::Recorded {
        at: 3,
        tree: "projects/p/checkouts/c/library".to_string(),
        sequence: 7,
        cause: "cmd".to_string(),
        intended: Some(("r-1".to_string(), "fragment create".to_string())),
        changes: vec![library_checkout::Changed {
            path: "content/bundles/v2/demo/fragments/rules.md".to_string(),
            status: "added".to_string(),
        }],
        recorded_at: (100, 5),
    };
    let notice = notice_of(&recorded);
    assert_eq!(notice.tree, recorded.tree);
    assert_eq!(
        notice.cause,
        daemon_proto::v1::library_change::Cause::Intended as i32
    );
    assert_eq!(
        (notice.request_id.as_str(), notice.verb.as_str()),
        ("r-1", "fragment create")
    );
    assert_eq!(notice.sequence, 7);
    assert_eq!(notice.changes[0].path, recorded.changes[0].path);
    assert_eq!(notice.changes[0].status, "added");
    assert_eq!(
        notice.observed_at.map(|at| (at.seconds, at.nanos)),
        Some((100, 5))
    );
    let outside = notice_of(&library_checkout::Recorded {
        intended: None,
        ..recorded.clone()
    });
    assert_eq!(
        outside.cause,
        daemon_proto::v1::library_change::Cause::External as i32
    );
    assert!(outside.request_id.is_empty() && outside.verb.is_empty());
    assert!(watches("projects/p", &recorded.tree));
    assert!(!watches("projects/q", &recorded.tree));
    assert!(!watches("projects/p", "projects/pq/checkouts/c/library"));
    assert!(watches("users/me", "users/me/library"));
    assert!(!watches("users/me", &recorded.tree));
}

/// An engine that carries a context at every hook, as claude's
/// additionalContext does; it drives nothing.
struct Carries;

impl run_ports::Engine for Carries {
    fn name(&self) -> &str {
        "claude-code"
    }
    fn prepare(
        &self,
        _: &run_ports::PrepareRequest,
    ) -> Result<run_ports::Prepared, run_ports::EngineError> {
        unreachable!("a delivery prepares nothing")
    }
    fn drive_turn(
        &self,
        _: &run_ports::TurnRequest,
    ) -> Result<run_ports::TurnCommand, run_ports::EngineError> {
        unreachable!("a delivery drives nothing")
    }
    fn finish_turn(&self, _: &run_ports::TurnOutput) -> run_ports::TurnOutcome {
        unreachable!("a delivery drives nothing")
    }
    fn drive_interactive(
        &self,
        _: &run_ports::TurnRequest,
    ) -> Result<run_ports::TurnCommand, run_ports::EngineError> {
        unreachable!("a delivery drives nothing")
    }
    fn feed(&self) -> &dyn agent_feed_port::AgentFeed {
        self
    }
}

impl agent_feed_port::AgentFeed for Carries {
    fn carries_context(&self, _: &str) -> bool {
        true
    }

    fn hand_context(&self, _: agent_feed_port::Recorded, _: &str, context: &str) -> Option<String> {
        Some(context.to_string())
    }
}

/// An engine that carries a context at every hook and counts how many times
/// its LLM was handed one.
#[derive(Default)]
struct Counting {
    handed: std::sync::atomic::AtomicUsize,
}

impl Counting {
    fn handed(&self) -> usize {
        self.handed.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl agent_feed_port::AgentFeed for Counting {
    fn carries_context(&self, _: &str) -> bool {
        true
    }

    fn hand_context(&self, _: agent_feed_port::Recorded, _: &str, context: &str) -> Option<String> {
        self.handed
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Some(context.to_string())
    }
}

impl run_ports::Engine for Counting {
    fn name(&self) -> &str {
        "claude-code"
    }
    fn prepare(
        &self,
        _: &run_ports::PrepareRequest,
    ) -> Result<run_ports::Prepared, run_ports::EngineError> {
        unreachable!("a delivery prepares nothing")
    }
    fn drive_turn(
        &self,
        _: &run_ports::TurnRequest,
    ) -> Result<run_ports::TurnCommand, run_ports::EngineError> {
        unreachable!("a delivery drives nothing")
    }
    fn finish_turn(&self, _: &run_ports::TurnOutput) -> run_ports::TurnOutcome {
        unreachable!("a delivery drives nothing")
    }
    fn drive_interactive(
        &self,
        _: &run_ports::TurnRequest,
    ) -> Result<run_ports::TurnCommand, run_ports::EngineError> {
        unreachable!("a delivery drives nothing")
    }
    fn feed(&self) -> &dyn agent_feed_port::AgentFeed {
        self
    }
}

const TREE: &str = "projects/calm-quiet-heron/checkouts/c/library";

/// `fact` recorded on the session `harp`'s stream, keyed `key`.
async fn on_session<F: angzarr_embedded::markup::DomainMessage>(
    f: &crate::server::tests::Fixture,
    harp: &str,
    fact: &F,
    key: &str,
) {
    use run_ports::Edge as _;
    let name = format!("projects/calm-quiet-heron/sessions/{harp}");
    let cover = angzarr_embedded::v1::Cover {
        aggregate: sessions::SESSION_DOMAIN.to_string(),
        root: Some(sessions::SessionName::parse(&name).unwrap().root()),
        edition: None,
    };
    f.world
        .record(sessions::fact_book(cover, fact, key))
        .await
        .unwrap();
}

const A: &str = "content/bundles/v2/demo/fragments/a.md";

/// The loadout of the run, as it was assembled: `A` at id `v0`.
fn assembled() -> runs::Loadout {
    runs::Loadout {
        agent: "dev".to_string(),
        bundles: vec!["demo".to_string()],
        trees: vec![TREE.to_string()],
        files: vec![runs::LoadedFile {
            tree: TREE.to_string(),
            path: A.to_string(),
            content_id: "v0".to_string(),
        }],
        profiles: Vec::new(),
    }
}

fn file(path: &str, id: &str) -> sessions::LoadedFile {
    sessions::LoadedFile {
        tree: TREE.to_string(),
        path: path.to_string(),
        content_id: id.to_string(),
    }
}

/// `A` changed to `id`, told to the session with the loadout as it was
/// assembled (`v0`) as the evidence: owed.
async fn owed_to(f: &crate::server::tests::Fixture, id: &str) {
    let fact = sessions::RecordContentChanged {
        tree: TREE.to_string(),
        changed: vec![file(A, id)],
        loaded: Some(sessions::Loadout {
            trees: vec![TREE.to_string()],
            bundles: vec!["demo".to_string()],
            files: vec![file(A, "v0")],
            agent: String::new(),
            profiles: Vec::new(),
        }),
    };
    // Each telling is its own fact, as each announcement's is (the kernel
    // keys a policy's fact by the event it answers).
    static TOLD: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let key = format!(
        "owed-test:{}",
        TOLD.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    on_session(f, "amber-swift-owl", &fact, &key).await;
}

/// The race forced: a file changed again while a context is being
/// re-assembled and handed is past the ids the delivery covers (read before
/// it was assembled), so it stays owed and the next hook collects it. A batch
/// handed again is a DUPLICATE, and with nothing owed nothing is collected.
#[tokio::test]
async fn test_a_change_recorded_while_a_context_is_handed_stays_owed() {
    let f = crate::server::tests::fixture();
    f.mint("amber-swift-owl").await;
    f.loaded("amber-swift-owl", assembled()).await;
    owed_to(&f, "v1").await;
    f.catch_up().await;
    let record = || f.index.index().find("amber-swift-owl").unwrap();
    let before = record();
    let collected = f
        .api
        .collect(
            &before,
            (&Carries, "PostToolUse", run_launcher::HOOK_CONTEXT_BUDGET),
            || async {
                // Mid-delivery: the file changes again, owed to the session.
                owed_to(&f, "v2").await;
                f.catch_up().await;
                Ok("the context".to_string())
            },
            |_| async { Vec::new() },
        )
        .await
        .unwrap();
    let (text, changed) = collected.expect("delivered");
    assert!(text.contains("the context"), "{text}");
    assert_eq!(changed, ["demo"]);
    f.catch_up().await;
    let handed = record().context.unwrap();
    assert_eq!(
        handed.owed_files(),
        [file(A, "v2")],
        "the change recorded mid-delivery stays owed"
    );
    // The run's loadout was recorded again with what was delivered.
    let held = record().loadout.unwrap();
    assert_eq!(held.files, [file(A, "v1")]);
    // The same batch handed again (a second hook that read it first): a
    // DUPLICATE, nothing handed.
    let again = f
        .api
        .collect(
            &before,
            (&Carries, "PostToolUse", run_launcher::HOOK_CONTEXT_BUDGET),
            || async { Ok("the context".to_string()) },
            |_| async { Vec::new() },
        )
        .await
        .unwrap();
    assert_eq!(again, None);
    // The next hook collects the change left owed, and then nothing is.
    let next = f
        .api
        .collect(
            &record(),
            (
                &Carries,
                "UserPromptSubmit",
                run_launcher::HOOK_CONTEXT_BUDGET,
            ),
            || async { Ok("the context, again".to_string()) },
            |_| async { Vec::new() },
        )
        .await
        .unwrap();
    assert!(next.is_some());
    f.catch_up().await;
    assert!(record().context.unwrap().owed.is_empty());
    let none = f
        .api
        .collect(
            &record(),
            (
                &Carries,
                "UserPromptSubmit",
                run_launcher::HOOK_CONTEXT_BUDGET,
            ),
            || async { panic!("nothing owed is never assembled") },
            |_| async { Vec::new() },
        )
        .await
        .unwrap();
    assert_eq!(none, None);
}

/// A loadout that cannot be recorded again after the delivery was recorded does not drop the
/// text: the context was recorded as delivered, so it is handed, the record tried once more, and the
/// failure said in the daemon's log (a loadout left older than the context owes the same files a
/// second time, which a repeat delivery repairs). Forced with a record naming an incarnation no run
/// exists for, whose loadout fact is a Bug.
#[tokio::test]
async fn test_a_loadout_epoch_that_cannot_be_recorded_still_hands_the_context_and_says_so() {
    let mut f = crate::server::tests::fixture();
    let log = std::sync::Arc::new(Kept::default());
    f.api.log = Some(std::sync::Arc::clone(&log) as std::sync::Arc<dyn crate::server::DaemonLog>);
    f.mint("amber-swift-owl").await;
    f.loaded("amber-swift-owl", assembled()).await;
    owed_to(&f, "v1").await;
    f.catch_up().await;
    let mut record = f.index.index().find("amber-swift-owl").unwrap();
    record.incarnation += 8;
    let engine = Counting::default();
    let collected = f
        .api
        .collect(
            &record,
            (&engine, "PostToolUse", run_launcher::HOOK_CONTEXT_BUDGET),
            || async { Ok("the context".to_string()) },
            |_| async { Vec::new() },
        )
        .await
        .unwrap();
    assert!(collected.is_some(), "the text is handed over");
    assert_eq!(engine.handed(), 1);
    let said = log.0.lock().unwrap().clone();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("amber-swift-owl"), "{said:?}");
    assert!(said[0].contains("loadout"), "{said:?}");
}

/// A daemon's log, kept.
#[derive(Default)]
struct Kept(std::sync::Mutex<Vec<String>>);

impl crate::server::DaemonLog for Kept {
    fn say(&self, line: &str) {
        self.0.lock().unwrap().push(line.to_string());
    }
}

/// A file that goes v1, v2 and back to v1 is owed and handed each time: a
/// delivery is keyed by what it covers AND where the session's deliveries
/// stand, so the second delivery of v1 is not the first's DUPLICATE, and the
/// index does not take v1 for given because it was delivered once.
#[tokio::test]
async fn test_a_file_changed_and_changed_back_is_delivered_each_time() {
    let f = crate::server::tests::fixture();
    f.mint("amber-swift-owl").await;
    f.loaded("amber-swift-owl", assembled()).await;
    let engine = Counting::default();
    for id in ["v1", "v2", "v1"] {
        owed_to(&f, id).await;
        f.catch_up().await;
        let record = f.index.index().find("amber-swift-owl").unwrap();
        let handed = f
            .api
            .collect(
                &record,
                (&engine, "PostToolUse", run_launcher::HOOK_CONTEXT_BUDGET),
                || async { Ok("the context".to_string()) },
                |_| async { Vec::new() },
            )
            .await
            .unwrap();
        assert!(handed.is_some(), "{id} is owed and handed");
        f.catch_up().await;
    }
    assert_eq!(engine.handed(), 3);
}

/// Rule 6: the engine's LLM is handed a context only after the delivery was
/// recorded, and a DUPLICATE (the same batch, collected by a second hook) never
/// reaches it: not a render thrown away, a feed that did not happen.
#[tokio::test]
async fn test_a_duplicate_delivery_never_reaches_the_engines_feed() {
    let f = crate::server::tests::fixture();
    f.mint("amber-swift-owl").await;
    f.loaded("amber-swift-owl", assembled()).await;
    owed_to(&f, "v1").await;
    f.catch_up().await;
    let record = f.index.index().find("amber-swift-owl").unwrap();
    let engine = Counting::default();
    let budget = run_launcher::HOOK_CONTEXT_BUDGET;
    for _ in 0..2 {
        f.api
            .collect(
                &record,
                (&engine, "PostToolUse", budget),
                || async { Ok("the context".to_string()) },
                |_| async { Vec::new() },
            )
            .await
            .unwrap();
    }
    assert_eq!(engine.handed(), 1, "the second batch is a DUPLICATE");
}

/// Over the hook's budget a delivery is only the fragments that changed, each
/// whole, asked of the library only then (by the owed paths), and recorded as
/// what was handed.
#[tokio::test]
async fn test_a_delivery_over_its_budget_gives_the_changed_fragments_alone() {
    let f = crate::server::tests::fixture();
    f.mint("amber-swift-owl").await;
    f.loaded("amber-swift-owl", assembled()).await;
    owed_to(&f, "v1").await;
    f.catch_up().await;
    let record = f.index.index().find("amber-swift-owl").unwrap();
    let asked = std::sync::Mutex::new(Vec::new());
    let unchanged: String = std::iter::repeat_n('#', 2_000).collect();
    let (text, _) = f
        .api
        .collect(
            &record,
            (&Carries, "PostToolUse", 1_000),
            || async { Ok(unchanged.clone()) },
            |owed| {
                asked.lock().unwrap().extend(owed);
                async {
                    vec![run_launcher::ChangedFragment {
                        name: "projects/calm-quiet-heron/bundles/demo/fragments/a".to_string(),
                        body: "the new a".to_string(),
                    }]
                }
            },
        )
        .await
        .unwrap()
        .expect("delivered");
    assert!(text.chars().count() <= 1_000, "{text}");
    assert!(!text.contains('#'), "{text}");
    assert!(text.contains("the new a"), "{text}");
    assert_eq!(*asked.lock().unwrap(), [(TREE.to_string(), A.to_string())]);
    // Within the budget, whole, and the library is never asked.
    f.catch_up().await;
    owed_to(&f, "v2").await;
    f.catch_up().await;
    let record = f.index.index().find("amber-swift-owl").unwrap();
    let whole = f
        .api
        .collect(
            &record,
            (&Carries, "PostToolUse", 10_000),
            || async { Ok("small".to_string()) },
            |_| async { panic!("the library is not asked") },
        )
        .await
        .unwrap()
        .expect("delivered");
    assert!(whole.0.ends_with("\n\nsmall"), "{}", whole.0);
    // No room even for a pointer: nothing handed, still owed.
    f.catch_up().await;
    owed_to(&f, "v3").await;
    f.catch_up().await;
    let record = f.index.index().find("amber-swift-owl").unwrap();
    let none = f
        .api
        .collect(
            &record,
            (&Carries, "PostToolUse", 5),
            || async { Ok(unchanged.clone()) },
            |_| async { Vec::new() },
        )
        .await
        .unwrap();
    assert_eq!(none, None);
    f.catch_up().await;
    assert!(!f
        .index
        .index()
        .find("amber-swift-owl")
        .unwrap()
        .context
        .unwrap()
        .owed
        .is_empty());
}

/// A request's budget: 0 is the whole hook budget; less is what it says;
/// more is the hook budget still.
#[test]
fn test_a_requests_budget_is_at_most_the_hooks() {
    use super::budget_of;
    assert_eq!(budget_of(0), 10_000);
    assert_eq!(budget_of(2_500), 2_500);
    assert_eq!(budget_of(10_001), 10_000);
}

/// A listing of `tree` recorded through the fixture's kernel, which folds
/// the checkouts inline.
async fn listed(world: &crate::server::tests::World, tree: &library_tree::TreeName, oid: &str) {
    use run_ports::Edge as _;
    let fact = library_tree::RecordTreeListed {
        name: tree.to_string(),
        base_cause: world
            .checkouts
            .checkouts()
            .tree(&tree.root())
            .map(|held| held.last_cause.clone())
            .unwrap_or_default(),
        files: vec![library_tree::DirtyPath {
            path: "config.yaml".to_string(),
            oid: oid.to_string(),
        }],
    };
    world
        .record(library_tree::listing_book(tree, &fact))
        .await
        .unwrap();
}

/// A watcher reads the checkout model's log from its cursor, awaiting the
/// model's position: a change recorded in a tree it watches is told once; a
/// change of a tree it does not watch tells it nothing and does not end its
/// wait; a watcher dropped leaves nothing behind.
#[tokio::test]
async fn test_a_watcher_is_told_each_change_its_trees_record() {
    use std::sync::Arc;
    use std::time::Duration;
    let f = crate::server::tests::fixture();
    let world = Arc::clone(&f.world);
    let gits = Arc::new(crate::server::tests::Gits::default());
    let api = f
        .api
        .observing(crate::server::tests::observing(&world, &gits));
    let mut tail = api
        .watch_library(&daemon_proto::v1::WatchLibraryRequest {
            parent: "projects/calm-quiet-heron".to_string(),
            ..daemon_proto::v1::WatchLibraryRequest::default()
        })
        .unwrap();
    let waiting = tokio::time::timeout(Duration::from_millis(100), tail.next_changes()).await;
    assert!(waiting.is_err(), "nothing recorded: the watch waits");
    let checkout = library_tree::TreeName::checkout(
        sessions::ProjectName::new("calm-quiet-heron").unwrap(),
        "brisk-copper-moth",
    )
    .unwrap();
    listed(&world, &checkout, "a").await;
    let told = tokio::time::timeout(Duration::from_secs(5), tail.next_changes())
        .await
        .expect("the change wakes the watch")
        .unwrap();
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].tree, checkout.to_string());
    let home = library_tree::TreeName::home("brisk-copper-moth").unwrap();
    listed(&world, &home, "h").await;
    let none = tokio::time::timeout(Duration::from_millis(100), tail.next_changes()).await;
    assert!(none.is_err(), "the home's change is not this watcher's");
    listed(&world, &checkout, "b").await;
    let told = tokio::time::timeout(Duration::from_secs(5), tail.next_changes())
        .await
        .expect("the next change")
        .unwrap();
    assert_eq!(told.len(), 1, "{told:?}");
}

/// viewless-porridge: a watch is awaited on a task of the edge's, so the read
/// it makes of the checkout model each time it wakes takes the model's lock on
/// the blocking side, never on the async worker that polls it.
#[tokio::test(flavor = "multi_thread")]
async fn a_library_watch_reads_the_checkout_model_on_the_blocking_side() {
    let mut tail = super::LibraryTail {
        checkouts: library_checkout::LibraryCheckouts::default(),
        parent: "users/me".to_string(),
        cursor: 0,
    };
    let joined = tokio::spawn(async move {
        tokio::time::timeout(std::time::Duration::from_millis(100), tail.next_changes())
            .await
            .is_err()
    })
    .await;
    assert!(
        joined.expect("the read took no lock on a worker"),
        "no change: it waits"
    );
}
