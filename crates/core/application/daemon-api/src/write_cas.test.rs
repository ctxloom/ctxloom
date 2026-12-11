//! The served writes that are not a config layer, each a compare-and-swap on
//! the files its plan read: a remote's write (`remotes.yaml`), a pull (the
//! lock, the trees it takes away) and a clean (the cache trees). Each is
//! refused `PlanStale` when the file changed between the plan's read and the
//! write, leaves what is there as it is, and is made when nothing changed.

use std::sync::Arc;

use daemon_proto::v1;
use library_application::fakes::CONFIG;

use crate::deps_writes::{DepsAnswer, DepsAsk, DepsPlanned, DepsPlans};
use crate::{ApiError, Calls};

use super::harness::{writing, writing_with_a_cache, Recording, Writing};

fn oid(bytes: &[u8]) -> String {
    library_tree::content_id(bytes)
}

fn the_caller() -> Option<v1::Caller> {
    Some(v1::Caller {
        cwd: crate::server::tests::ROOT.to_string(),
        ..v1::Caller::default()
    })
}

/// A deps plan that is always `planned`.
struct Planned(DepsPlanned);

impl DepsPlans for Planned {
    fn plan(
        &self,
        _: (&str, &[(String, String)]),
        _: &client_args::Flags,
        _: &str,
        _: &DepsAsk,
    ) -> Result<DepsPlanned, ApiError> {
        Ok(self.0.clone())
    }
}

fn nothing_planned(answer: DepsAnswer) -> DepsPlanned {
    DepsPlanned {
        answer,
        registry: None,
        registry_base: String::new(),
        lock: None,
        lock_base: String::new(),
        installs: Vec::new(),
        removed: Vec::new(),
        foreign: Vec::new(),
    }
}

fn disk(operations: &Recording, path: &str) -> Option<Vec<u8>> {
    operations.files.lock().unwrap().get(path).cloned()
}

fn put(operations: &Recording, path: &str, bytes: &[u8]) {
    operations
        .files
        .lock()
        .unwrap()
        .insert(path.to_string(), bytes.to_vec());
}

/// Whether `error` is the refusal of a write planned on `path` as `read`
/// and found `found` there.
fn is_stale(error: &ApiError, path: &str, read: &[u8], found: &[u8]) -> bool {
    let expected = crate::library_refusal(&library_tree::LibraryTreeRejection::PlanStale {
        path: path.to_string(),
        expected: oid(read),
        found: oid(found),
    });
    matches!(error, ApiError::Refused(refusal) if *refusal == expected)
}

const REGISTRY: &str = "remotes.yaml";

fn create_remote(id: &str) -> v1::CreateRemoteRequest {
    v1::CreateRemoteRequest {
        parent: "projects/calm-quiet-heron".to_string(),
        remote_id: "origin".to_string(),
        remote: Some(v1::Remote {
            url: "https://example.test/a.git".to_string(),
            ..<v1::Remote as Default>::default()
        }),
        request_id: id.to_string(),
        caller: the_caller(),
        ..v1::CreateRemoteRequest::default()
    }
}

/// A daemon whose deps plan writes the registry `new` over the one read as
/// `read` (none: no registry file was there).
async fn registry_write(read: Option<&[u8]>, new: &[u8]) -> (Writing, Arc<dyn DepsPlans>) {
    let w = writing().await;
    if let Some(read) = read {
        put(&w.operations, REGISTRY, read);
    }
    let plan = DepsPlanned {
        registry: Some(new.to_vec()),
        registry_base: read.map(oid).unwrap_or_default(),
        ..nothing_planned(DepsAnswer::Created(v1::CreateRemoteResponse::default()))
    };
    (w, Arc::new(Planned(plan)))
}

/// A remote write is made when the registry is as its plan read it.
#[tokio::test]
async fn test_a_remote_write_is_made_over_the_registry_its_plan_read() {
    let (w, plan) = registry_write(Some(b"remotes: {}\n"), b"remotes: {origin: 1}\n").await;
    let api = w.api.writing_deps(plan);
    let id = "7a1f3c52-0d4e-4b6a-9f10-0123456789c0";
    api.create_remote(create_remote(id)).await.unwrap();
    let files = w.operations.files.lock().unwrap();
    assert_eq!(
        files.get(REGISTRY).map(Vec::as_slice),
        Some(&b"remotes: {origin: 1}\n"[..])
    );
}

/// A remote write is refused as a stale plan when the registry changed since the plan read it, and the hand edit is kept.
#[tokio::test]
async fn test_a_remote_write_over_a_registry_changed_since_it_was_read_is_refused_and_the_edit_kept(
) {
    let (w, plan) = registry_write(Some(b"remotes: {}\n"), b"remotes: {origin: 1}\n").await;
    let hand = b"remotes: {mine: 2}\n";
    w.edit_after_intent(REGISTRY, hand);
    let api = w.api.writing_deps(plan);
    let id = "7a1f3c52-0d4e-4b6a-9f10-0123456789c1";
    let refused = api
        .create_remote(create_remote(id))
        .await
        .expect_err("stale");
    assert!(
        is_stale(&refused, REGISTRY, b"remotes: {}\n", hand),
        "{refused:?}"
    );
    assert_eq!(
        w.operations
            .files
            .lock()
            .unwrap()
            .get(REGISTRY)
            .map(Vec::as_slice),
        Some(&hand[..]),
        "the hand edit is kept"
    );
}

/// A remote write planned over no registry file is refused as stale when a file appeared meanwhile, and that file is kept.
#[tokio::test]
async fn test_a_remote_write_where_no_registry_was_read_is_refused_when_one_appeared() {
    let (w, plan) = registry_write(None, b"remotes: {origin: 1}\n").await;
    let hand = b"remotes: {mine: 2}\n";
    w.edit_after_intent(REGISTRY, hand);
    let api = w.api.writing_deps(plan);
    let id = "7a1f3c52-0d4e-4b6a-9f10-0123456789c2";
    let refused = api
        .create_remote(create_remote(id))
        .await
        .expect_err("stale");
    // Read as no file: the etag of "no content at the path" against the
    // file that appeared.
    let none = library_tree::etag_of(&[library_tree::DirtyPath {
        path: REGISTRY.to_string(),
        oid: String::new(),
    }]);
    let expected = crate::library_refusal(&library_tree::LibraryTreeRejection::PlanStale {
        path: REGISTRY.to_string(),
        expected: none,
        found: oid(hand),
    });
    assert!(
        matches!(&refused, ApiError::Refused(refusal) if *refusal == expected),
        "{refused:?}"
    );
    assert_eq!(disk(&w.operations, REGISTRY).as_deref(), Some(&hand[..]));
}

fn pull(id: &str) -> v1::PullDependenciesRequest {
    v1::PullDependenciesRequest {
        parent: "projects/calm-quiet-heron".to_string(),
        request_id: id.to_string(),
        caller: the_caller(),
        ..v1::PullDependenciesRequest::default()
    }
}

const LOCK: &str = "lock.yaml";
const OLD_TREE: &str = "cache/bundles/example.test/r/demo/old";
const OLD_FILE: &str = "cache/bundles/example.test/r/demo/old/bundle.yaml";

/// A daemon whose pull plan writes the lock `new` over `lock.yaml` as read
/// and takes the cache tree `old` away as read.
async fn pull_write() -> (Writing, Arc<dyn DepsPlans>) {
    let w = writing().await;
    put(&w.operations, LOCK, b"lock: 1\n");
    put(&w.operations, OLD_FILE, b"old\n");
    let plan = DepsPlanned {
        lock: Some(b"lock: 2\n".to_vec()),
        lock_base: oid(b"lock: 1\n"),
        removed: vec![(
            OLD_TREE.to_string(),
            vec![ctxloom_ports::Base {
                path: OLD_FILE.to_string(),
                oid: oid(b"old\n"),
            }],
        )],
        ..nothing_planned(DepsAnswer::Pulled(v1::PullDependenciesResponse::default()))
    };
    (w, Arc::new(Planned(plan)))
}

/// A pull writes the new lock and takes away the cache trees its plan read.
#[tokio::test]
async fn test_a_pull_writes_the_lock_and_takes_the_trees_it_read() {
    let (w, plan) = pull_write().await;
    let api = w.api.writing_deps(plan);
    api.pull_dependencies(pull("7a1f3c52-0d4e-4b6a-9f10-0123456789c3"))
        .await
        .unwrap();
    assert_eq!(
        disk(&w.operations, LOCK).as_deref(),
        Some(&b"lock: 2\n"[..])
    );
    assert_eq!(disk(&w.operations, OLD_FILE), None, "the tree is taken");
}

/// A pull under a request id that is no UUID is refused with its own code and
/// makes nothing; under a UUID it is made once however often it is sent.
#[tokio::test]
async fn test_a_pull_under_a_request_id_that_is_no_uuid_is_refused_and_makes_nothing() {
    let (w, plan) = pull_write().await;
    let api = w.api.writing_deps(plan);
    let (_, invalid): (_, v1::RequestIdInvalid) =
        crate::server::tests::refused(api.pull_dependencies(pull("r-1")).await);
    assert_eq!(invalid.request_id, "r-1");
    assert_eq!(
        disk(&w.operations, LOCK).as_deref(),
        Some(&b"lock: 1\n"[..])
    );
    assert!(disk(&w.operations, OLD_FILE).is_some(), "nothing taken");
}

/// Retrying a pull under the same request id makes its writes once, not twice.
#[tokio::test]
async fn test_a_pull_retried_under_its_request_id_is_made_once() {
    let (w, plan) = pull_write().await;
    let api = w.api.writing_deps(plan);
    let id = "7a1f3c52-0d4e-4b6a-9f10-0123456789d1";
    api.pull_dependencies(pull(id)).await.unwrap();
    let made = w.operations.log.lock().unwrap().len();
    api.pull_dependencies(pull(id)).await.unwrap();
    assert_eq!(
        w.operations.log.lock().unwrap().len(),
        made,
        "not made twice"
    );
}

/// A pull is refused as stale when the lock changed since it was read; the hand edit is kept and nothing after the lock is made.
#[tokio::test]
async fn test_a_pull_over_a_lock_changed_since_it_was_read_is_refused_and_the_edit_kept() {
    let (w, plan) = pull_write().await;
    let hand = b"lock: by hand\n";
    w.edit_after_intent(LOCK, hand);
    let api = w.api.writing_deps(plan);
    let refused = api
        .pull_dependencies(pull("7a1f3c52-0d4e-4b6a-9f10-0123456789c4"))
        .await
        .expect_err("stale");
    assert!(is_stale(&refused, LOCK, b"lock: 1\n", hand), "{refused:?}");
    assert_eq!(disk(&w.operations, LOCK).as_deref(), Some(&hand[..]));
    assert!(
        disk(&w.operations, OLD_FILE).is_some(),
        "nothing after it was made"
    );
}

/// A pull does not take away a cache tree that gained a file since it was read, so the hand-made file is kept.
#[tokio::test]
async fn test_a_pull_over_a_tree_that_gained_a_file_since_it_was_read_keeps_the_tree() {
    let (w, plan) = pull_write().await;
    // The lock is made first; the tree it takes away changed since it was read.
    w.operations
        .files
        .lock()
        .unwrap()
        .insert(format!("{OLD_TREE}/extra.md"), b"hand made\n".to_vec());
    let api = w.api.writing_deps(plan);
    let refused = api
        .pull_dependencies(pull("7a1f3c52-0d4e-4b6a-9f10-0123456789c5"))
        .await
        .expect_err("stale");
    assert!(matches!(refused, ApiError::Refused(_)), "{refused:?}");
    assert_eq!(
        disk(&w.operations, &format!("{OLD_TREE}/extra.md")).as_deref(),
        Some(&b"hand made\n"[..])
    );
    assert!(disk(&w.operations, OLD_FILE).is_some());
}

const CACHED: &str = "cache/context/index.bin";

fn clean(id: &str) -> v1::CleanRequest {
    v1::CleanRequest {
        project: "projects/calm-quiet-heron".to_string(),
        request_id: id.to_string(),
        caller: the_caller(),
        ..v1::CleanRequest::default()
    }
}

/// A clean takes the cache trees it read and answers that it applied.
#[tokio::test]
async fn test_a_clean_takes_the_cache_trees_it_read() {
    let w = writing_with_a_cache().await;
    put(&w.operations, CACHED, b"cache\n");
    let answered = w
        .api
        .clean(clean("7a1f3c52-0d4e-4b6a-9f10-0123456789c6"))
        .await
        .unwrap();
    assert!(answered.applied);
    assert_eq!(disk(&w.operations, CACHED), None, "the cache tree is taken");
}

/// A clean is refused when a cache file changed since it was read, and the changed file is kept.
#[tokio::test]
async fn test_a_clean_over_a_cache_file_changed_since_it_was_read_is_refused_and_the_file_kept() {
    let w = writing_with_a_cache().await;
    put(&w.operations, CACHED, b"cache\n");
    w.edit_after_intent(CACHED, b"rewritten meanwhile\n");
    let refused = w
        .api
        .clean(clean("7a1f3c52-0d4e-4b6a-9f10-0123456789c7"))
        .await
        .expect_err("stale");
    assert!(matches!(refused, ApiError::Refused(_)), "{refused:?}");
    assert_eq!(
        disk(&w.operations, CACHED).as_deref(),
        Some(&b"rewritten meanwhile\n"[..])
    );
}

/// The fixtures agree: the library the plan reads holds the same config text the disk was seeded with.
#[tokio::test]
async fn test_the_config_the_plan_read_is_the_one_the_writer_judges() {
    // A guard on the fixtures these tests rest on: the plan's library holds
    // `CONFIG`, and the disk was seeded with the same text.
    let w = writing().await;
    assert_eq!(
        disk(&w.operations, "config.yaml").as_deref(),
        Some(CONFIG.as_bytes())
    );
}
