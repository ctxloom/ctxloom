//! A library write carried out for real, over fakes at its edges: the
//! operations a write makes its change through (recorded, and applied to an
//! in-memory tree), the scanner that sees that tree, and a library the plans
//! are made over. What a test drives is `Calls` as the gRPC edge does; what it
//! reads back is the kernel's record of the write and the files left.

use std::collections::BTreeMap;
use std::sync::{Arc, Condvar, Mutex};

use ctxloom_ports::{
    Base, Checkout, Commit, Failure, Integrated, LibraryScanner, LibraryVcs, Operated, Operation,
    Operations, Point, Revision, WriteHold,
};
use library_application::fakes::{Setup, CONFIG, ENVELOPE};
use library_application::Library;

use crate::server::tests::{fixture_folding, resolve, Fixture, NoCaches, OneHarp, COMMIT};
use crate::{Api, ApiError, Libraries, Observing};

/// The files of the tree (its `.ctxloom`): path to bytes.
pub(crate) type Files = Arc<Mutex<BTreeMap<String, Vec<u8>>>>;

/// What runs once, at the moment a write has been intended.
type OnIntended = Arc<Mutex<Option<Box<dyn FnOnce() + Send>>>>;

/// What the operations were asked, each as `<tree>|<request id>|<operation>`.
pub(crate) type Log = Arc<Mutex<Vec<String>>>;

/// The content id of `bytes`, as the library keeps it.
fn oid(bytes: &[u8]) -> String {
    library_tree::content_id(bytes)
}

/// The files at or below `path` in `files`, each at its id, in path order.
fn listing(files: &BTreeMap<String, Vec<u8>>, path: &str) -> Vec<Base> {
    let under = format!("{}/", path.trim_end_matches('/'));
    files
        .iter()
        .filter(|(key, _)| key.as_str() == path || key.starts_with(&under))
        .map(|(key, bytes)| Base {
            path: key.clone(),
            oid: oid(bytes),
        })
        .collect()
}

/// The etag of a set of files, as the writer names it in a stale refusal.
fn etag(files: &[Base]) -> String {
    let dirty: Vec<library_tree::DirtyPath> = files
        .iter()
        .map(|file| library_tree::DirtyPath {
            path: file.path.clone(),
            oid: file.oid.clone(),
        })
        .collect();
    library_tree::etag_of(&dirty)
}

/// The refusal of a removal whose files are not those its plan read, else
/// none: what the real writer answers (`TreeOperations`).
fn changed_since(
    files: &BTreeMap<String, Vec<u8>>,
    path: &str,
    bases: &[Base],
) -> Option<Operated> {
    let found = listing(files, path);
    let mut expected = bases.to_vec();
    expected.sort_by(|a, b| a.path.cmp(&b.path));
    (found != expected).then(|| Operated::Stale {
        path: path.to_string(),
        expected: etag(&expected),
        found: etag(&found),
    })
}

/// Operations applied to an in-memory tree, each a compare-and-swap as the
/// writer's is: a file replaced or a path taken away is refused `Stale`
/// (nothing changed) when what is there is not what the plan read. With
/// `exists` set, each is answered `Operated::Exists` (nothing changed).
#[derive(Default)]
pub(crate) struct Recording {
    pub(crate) files: Files,
    pub(crate) log: Log,
    pub(crate) exists: Mutex<bool>,
    /// The tree's write lock as the port promises it: one holder at a time.
    gate: Arc<(Mutex<bool>, Condvar)>,
    /// `hold` and `release` as the lock was taken and let go, and each kill
    /// point a write reached as `<point>@<held>` (how many holds were up).
    pub(crate) trace: Log,
}

/// A held tree lock: let go when it drops.
struct Held {
    gate: Arc<(Mutex<bool>, Condvar)>,
    trace: Log,
}

impl Drop for Held {
    fn drop(&mut self) {
        self.trace.lock().unwrap().push("release".to_string());
        *self.gate.0.lock().unwrap() = false;
        self.gate.1.notify_all();
    }
}

impl Recording {
    /// A kill point reached, with whether the tree's lock was held then.
    pub(crate) fn reached(&self, point: &str) {
        let held = u8::from(*self.gate.0.lock().unwrap());
        self.trace.lock().unwrap().push(format!("{point}@{held}"));
    }
}

impl Operations for Recording {
    fn hold(&self, _: &str) -> Result<WriteHold, Failure> {
        let mut taken = self.gate.0.lock().unwrap();
        while *taken {
            taken = self.gate.1.wait(taken).unwrap();
        }
        *taken = true;
        self.trace.lock().unwrap().push("hold".to_string());
        Ok(WriteHold::over(Held {
            gate: Arc::clone(&self.gate),
            trace: Arc::clone(&self.trace),
        }))
    }

    fn operate(
        &self,
        tree: &str,
        request_id: &str,
        operation: &Operation,
        at: &dyn Fn(Point),
    ) -> Result<Operated, Failure> {
        self.log
            .lock()
            .unwrap()
            .push(format!("{tree}|{request_id}|{operation:?}"));
        if *self.exists.lock().unwrap() {
            return Ok(Operated::Exists {
                path: "taken".to_string(),
            });
        }
        at(Point::Staged);
        let mut files = self.files.lock().unwrap();
        match operation {
            Operation::Replace {
                put,
                base_oid,
                new_oid,
            } => {
                assert_eq!(&oid(&put.bytes), new_oid, "the bytes are the intent's");
                let found = files.get(&put.path).map(|bytes| oid(bytes));
                if found.as_deref().unwrap_or("") != base_oid {
                    return Ok(Operated::Stale {
                        path: put.path.clone(),
                        expected: etag(&[Base {
                            path: put.path.clone(),
                            oid: base_oid.clone(),
                        }]),
                        found: etag(&[Base {
                            path: put.path.clone(),
                            oid: found.unwrap_or_default(),
                        }]),
                    });
                }
                files.insert(put.path.clone(), put.bytes.clone());
            }
            Operation::CreateDir { path, files: puts } => {
                for put in puts {
                    files.insert(format!("{path}/{}", put.path), put.bytes.clone());
                }
            }
            Operation::Trash { path, bases } => {
                if let Some(stale) = bases
                    .as_deref()
                    .and_then(|bases| changed_since(&files, path, bases))
                {
                    return Ok(stale);
                }
                let under = format!("{path}/");
                files.retain(|key, _| key != path && !key.starts_with(&under));
                at(Point::Trashed);
            }
            _ => {}
        }
        Ok(Operated::Done)
    }

    fn sweep_staging(&self, _: &str, _: &[String]) -> Result<(), Failure> {
        Ok(())
    }

    fn purge_slot(&self, _: &str, _: &str) -> Result<(), Failure> {
        Ok(())
    }
}

/// A version control that records each change asked of it into the operations' log, as
/// `commit|<tree>|<request id>`, and names each revision `rev-<n>`.
pub(crate) struct Versioned {
    pub(crate) log: Log,
    pub(crate) commits: Mutex<Vec<(String, Commit)>>,
    /// Every commit asked of it fails, as git does with a lock held or a rebase under way.
    pub(crate) failing: bool,
}

impl LibraryVcs for Versioned {
    fn open(&self, _: &str, _: Option<&Revision>) -> Result<Option<Checkout>, Failure> {
        Ok(None)
    }

    fn list(&self, _: &str, _: Option<&Revision>) -> Result<Vec<Base>, Failure> {
        Ok(Vec::new())
    }

    fn commit(&self, tree: &str, change: &Commit) -> Result<Option<Revision>, Failure> {
        if self.failing {
            return Err(Box::new(
                library_tree::LibraryTreeRejection::NoSuchResource {
                    path: "index.lock".to_string(),
                },
            ));
        }
        let mut commits = self.commits.lock().unwrap();
        commits.push((tree.to_string(), change.clone()));
        self.log
            .lock()
            .unwrap()
            .push(format!("commit|{tree}|{}", change.request_id));
        Ok(Some(Revision::new(format!("rev-{}", commits.len()))))
    }

    fn integrate(&self, _: &str, _: &Revision) -> Result<Integrated, Failure> {
        Ok(Integrated::Unreachable)
    }

    fn advance(&self, _: &str, to: &Revision) -> Result<Revision, Failure> {
        Ok(to.clone())
    }

    fn diff(&self, _: &str, _: &Revision, _: &Revision) -> Result<Vec<Base>, Failure> {
        Ok(Vec::new())
    }

    fn show(&self, _: &str, _: &Revision, _: &str) -> Result<Option<Vec<u8>>, Failure> {
        Ok(None)
    }

    fn release(&self, _: &str) -> Result<(), Failure> {
        Ok(())
    }
}

/// A scanner that sees the in-memory tree.
pub(crate) struct Tree(pub(crate) Files);

impl LibraryScanner for Tree {
    fn scan(&self, _: &str) -> Result<BTreeMap<String, String>, Failure> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .iter()
            .map(|(path, bytes)| (path.clone(), library_tree::content_id(bytes)))
            .collect())
    }

    fn content_ids(&self, _: &str, paths: &[&str]) -> Result<BTreeMap<String, String>, Failure> {
        let files = self.0.lock().unwrap();
        Ok(paths
            .iter()
            .filter_map(|path| {
                files
                    .get(*path)
                    .map(|bytes| ((*path).to_string(), library_tree::content_id(bytes)))
            })
            .collect())
    }

    fn forget(&self) {}
}

struct Seeing(Files);

impl library_station::Observers for Seeing {
    fn scanner(&self) -> Arc<dyn LibraryScanner> {
        Arc::new(Tree(Arc::clone(&self.0)))
    }

    fn home_tree(&self) -> Option<String> {
        None
    }
}

/// Every directory is its own project's root; the library read is `CONFIG`
/// alone.
/// Opens a library afresh for each read, keeping each one's world.
struct Opens(Arc<Mutex<Vec<Arc<library_application::fakes::Mem>>>>);

impl Libraries for Opens {
    fn root(&self, dir: &str, _: &[(String, String)]) -> Option<String> {
        Some(dir.to_string())
    }

    fn read(
        &self,
        _: &str,
        _: &[(String, String)],
        read: &mut dyn FnMut(&Library),
    ) -> Result<(), ApiError> {
        let (library, mem) = Setup {
            bundles: &[("demo", &[ENVELOPE])],
            layers: &[CONFIG],
            ..Setup::default()
        }
        .fixture();
        self.0.lock().unwrap().push(mem);
        read(&library);
        Ok(())
    }

    fn read_deps(
        &self,
        _: &str,
        _: &[(String, String)],
        read: &mut dyn FnMut(&deps_application::Deps),
    ) -> Result<(), ApiError> {
        let fx = deps_application::fakes::Fixture::new();
        read(&fx.deps);
        Ok(())
    }
}

/// A daemon that writes: its project registered, its operations
/// `operations`, and each kill point a write reaches told to `points`.
pub(crate) struct Writing {
    _f: Fixture,
    pub(crate) api: Api<crate::server::tests::World>,
    pub(crate) operations: Arc<Recording>,
    pub(crate) points: Arc<Mutex<Vec<String>>>,
    /// Whether the kill point still kills.
    killing: Arc<Mutex<Option<String>>>,
    /// What runs when a write reaches its `intended` point: the file
    /// changing on disk between the plan's read and the write.
    after_intent: OnIntended,
    /// The files outside the trees the library's user files hold.
    mems: Arc<Mutex<Vec<Arc<library_application::fakes::Mem>>>>,
    /// The version control the writes record their changes in, when it has one.
    pub(crate) versioned: Option<Arc<Versioned>>,
    caches: Arc<dyn crate::Caches>,
    now: i64,
    /// What the API said in the daemon's log.
    pub(crate) said: Said,
}

/// The lines the API said in the daemon's log.
pub(crate) type Said = Arc<Mutex<Vec<String>>>;

struct Logged(Said);

impl crate::server::DaemonLog for Logged {
    fn say(&self, line: &str) {
        self.0.lock().unwrap().push(line.to_string());
    }
}

impl Writing {
    /// The daemon restarted: a new API of generation `generation` on the same kernel, files and
    /// kill point, what the daemon before it left pending left pending.
    pub(crate) async fn restart(&mut self, generation: &str) {
        let api = api_of(
            &self._f,
            &Wiring {
                operations: &self.operations,
                mems: &self.mems,
                versioned: self.versioned.as_ref(),
                caches: &self.caches,
                now: self.now,
                points: &self.points,
                killing: &self.killing,
                after_intent: &self.after_intent,
                said: &self.said,
            },
        )
        .await;
        self.api = api.in_generation(generation);
    }

    /// The kill point set to `at` (empty: none), as a daemon about to be killed there.
    pub(crate) fn kill_at(&self, at: &str) {
        *self.killing.lock().unwrap() = (!at.is_empty()).then(|| at.to_string());
    }

    /// The events of the stream `cover` names, as the kernel holds them.
    pub(crate) async fn events(
        &self,
        cover: &angzarr_embedded::v1::Cover,
    ) -> Vec<angzarr_embedded::v1::EventPage> {
        use run_ports::Edge as _;
        self._f.world.events(cover, 0).await.unwrap()
    }

    /// The files made outside ctxloom's trees, through any library read.
    pub(crate) fn outside(&self) -> Vec<String> {
        self.mems
            .lock()
            .unwrap()
            .iter()
            .flat_map(|mem| mem.user_paths())
            .collect()
    }

    /// `bytes` become the file `path` on disk the moment a write has been
    /// intended: a hand edit landing after the plan read the file and
    /// before the writer makes the change.
    pub(crate) fn edit_after_intent(&self, path: &str, bytes: &[u8]) {
        let files = Arc::clone(&self.operations.files);
        let (path, bytes) = (path.to_string(), bytes.to_vec());
        *self.after_intent.lock().unwrap() = Some(Box::new(move || {
            files.lock().unwrap().insert(path, bytes);
        }));
    }

    /// The kill point stops killing: the retry on the daemon that follows.
    pub(crate) fn revive(&self) {
        *self.killing.lock().unwrap() = None;
    }
}

pub(crate) async fn writing() -> Writing {
    writing_killed_at("").await
}

/// As [`writing`], its trees under version control.
pub(crate) async fn writing_versioned() -> Writing {
    built("", |_| Arc::new(NoCaches), Some(false), 0).await
}

/// As [`writing_versioned`], its version control failing every commit.
pub(crate) async fn writing_versioned_failing() -> Writing {
    built("", |_| Arc::new(NoCaches), Some(true), 0).await
}

/// As [`writing`], the point `at` panicking (a daemon killed there) until
/// [`Writing::revive`].
pub(crate) async fn writing_killed_at(at: &str) -> Writing {
    built(at, |_| Arc::new(NoCaches), None, 0).await
}

/// As [`writing`], its project cache the files of the in-memory tree below
/// `cache/`: what a clean measures, reads and takes.
pub(crate) async fn writing_with_a_cache() -> Writing {
    built("", |files| Arc::new(DiskCaches(Arc::clone(files))), None, 0).await
}

/// The project cache of the in-memory tree.
struct DiskCaches(Files);

impl crate::Caches for DiskCaches {
    fn cache(&self, _: &str) -> Arc<dyn ctxloom_ports::ProjectCache> {
        Arc::new(DiskCache(Arc::clone(&self.0)))
    }
}

struct DiskCache(Files);

impl ctxloom_ports::ProjectCache for DiskCache {
    fn app_dir(&self) -> String {
        "/p/.ctxloom".to_string()
    }

    fn measure(&self, rel: &str) -> Result<Option<u64>, Failure> {
        let found = listing(&self.0.lock().unwrap(), rel);
        Ok((!found.is_empty()).then_some(found.len() as u64))
    }

    fn identify(&self, rel: &str) -> Result<Vec<Base>, Failure> {
        Ok(listing(&self.0.lock().unwrap(), rel))
    }

    fn remove(&self, _: &str) -> Result<(), Failure> {
        Ok(())
    }
}

async fn built(
    at: &str,
    caches: impl FnOnce(&Files) -> Arc<dyn crate::Caches>,
    versioned: Option<bool>,
    now: i64,
) -> Writing {
    let f = fixture_folding(vec!["calm-quiet-heron"]);
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    f.catch_up().await;
    let mems = Arc::new(Mutex::new(Vec::new()));
    let operations = Arc::new(Recording::default());
    // The disk holds what the library the plans are made over holds: the
    // layer and the demo bundle's manifest.
    {
        let mut files = operations.files.lock().unwrap();
        files.insert("config.yaml".to_string(), CONFIG.as_bytes().to_vec());
        files.insert(
            format!("content/bundles/v2/demo/{}", ENVELOPE.0),
            ENVELOPE.1.as_bytes().to_vec(),
        );
    }
    let points = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&points);
    let killing = Arc::new(Mutex::new((!at.is_empty()).then(|| at.to_string())));
    let kill = Arc::clone(&killing);
    let after_intent: OnIntended = Arc::default();
    let edit = Arc::clone(&after_intent);
    let versioned = versioned.map(|failing| {
        Arc::new(Versioned {
            log: Arc::clone(&operations.log),
            commits: Mutex::default(),
            failing,
        })
    });
    let said: Said = Arc::default();
    let caches = caches(&operations.files);
    let api = api_of(
        &f,
        &Wiring {
            operations: &operations,
            mems: &mems,
            versioned: versioned.as_ref(),
            caches: &caches,
            now,
            points: &sink,
            killing: &kill,
            after_intent: &edit,
            said: &said,
        },
    )
    .await;
    Writing {
        _f: f,
        api,
        operations,
        points,
        killing,
        after_intent,
        mems,
        versioned,
        caches,
        now,
        said,
    }
}

/// What a daemon's API is wired over, in a test.
struct Wiring<'a> {
    operations: &'a Arc<Recording>,
    mems: &'a Arc<Mutex<Vec<Arc<library_application::fakes::Mem>>>>,
    versioned: Option<&'a Arc<Versioned>>,
    caches: &'a Arc<dyn crate::Caches>,
    now: i64,
    points: &'a Arc<Mutex<Vec<String>>>,
    killing: &'a Arc<Mutex<Option<String>>>,
    after_intent: &'a OnIntended,
    said: &'a Said,
}

/// A daemon's API over `wiring`, on `f`'s kernel: a daemon (re)started.
async fn api_of(f: &Fixture, wiring: &Wiring<'_>) -> Api<crate::server::tests::World> {
    let (sink, kill, edit) = (
        Arc::clone(wiring.points),
        Arc::clone(wiring.killing),
        Arc::clone(wiring.after_intent),
    );
    let now = wiring.now;
    let reached = Arc::clone(wiring.operations);
    let observing = Observing {
        versioning: wiring
            .versioned
            .map(|vcs| Arc::clone(vcs) as Arc<dyn LibraryVcs>),
        checkouts: f.world.checkouts.clone(),
        harps: Arc::new(OneHarp),
        observers: Arc::new(Seeing(Arc::clone(&wiring.operations.files))),
        operations: Arc::clone(wiring.operations) as Arc<dyn Operations>,
        clock: Arc::new(move || now),
        caches: Arc::clone(wiring.caches),
    };
    f.restarted()
        .await
        .reading(Arc::new(Opens(Arc::clone(wiring.mems))))
        .observing(observing)
        .logging(Arc::new(Logged(Arc::clone(wiring.said))))
        .dying_at_writes(Arc::new(move |point: &str| {
            sink.lock().unwrap().push(point.to_string());
            reached.reached(point);
            if point == "intended" {
                if let Some(edit) = edit.lock().unwrap().take() {
                    edit();
                }
            }
            if kill.lock().unwrap().as_deref() == Some(point) {
                panic!("killed at {point}");
            }
        }))
}

/// `future` polled to its end, or to the panic it ends in.
pub(crate) async fn dying<T>(future: impl std::future::Future<Output = T>) -> Option<T> {
    let mut future = Box::pin(future);
    std::future::poll_fn(|cx| {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| future.as_mut().poll(cx))) {
            Ok(std::task::Poll::Ready(done)) => std::task::Poll::Ready(Some(done)),
            Ok(std::task::Poll::Pending) => std::task::Poll::Pending,
            Err(_) => std::task::Poll::Ready(None),
        }
    })
    .await
}
