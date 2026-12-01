//! A library write carried out for real, over fakes at its edges: the
//! operations a write makes its change through (recorded, and applied to an
//! in-memory tree), the scanner that sees that tree, and a library the plans
//! are made over. What a test drives is `Calls` as the gRPC edge does; what it
//! reads back is the kernel's record of the write and the files left.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use ctxloom_ports::{Failure, LibraryScanner, Operated, Operation, Operations, Point};
use library_application::fakes::{Setup, CONFIG, ENVELOPE};
use library_application::Library;

use crate::server::tests::{fixture_folding, resolve, Fixture, NoCaches, OneHarp, COMMIT};
use crate::{Api, ApiError, Libraries, Observing};

/// The files of the tree (its `.ctxloom`): path to bytes.
pub(crate) type Files = Arc<Mutex<BTreeMap<String, Vec<u8>>>>;

/// What the operations were asked, each as `<tree>|<request id>|<operation>`.
pub(crate) type Log = Arc<Mutex<Vec<String>>>;

/// Operations applied to an in-memory tree; with `exists` set, each is
/// answered `Operated::Exists` (nothing changed).
#[derive(Default)]
pub(crate) struct Recording {
    pub(crate) files: Files,
    pub(crate) log: Log,
    pub(crate) exists: Mutex<bool>,
}

impl Operations for Recording {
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
            Operation::Replace(put) => {
                files.insert(put.path.clone(), put.bytes.clone());
            }
            Operation::CreateDir { path, files: puts } => {
                for put in puts {
                    files.insert(format!("{path}/{}", put.path), put.bytes.clone());
                }
            }
            Operation::Trash { path } => {
                files.remove(path);
                at(Point::Trashed);
            }
            _ => {}
        }
        Ok(Operated::Done)
    }

    fn sweep_staging(&self, _: &str) -> Result<(), Failure> {
        Ok(())
    }

    fn purge_slot(&self, _: &str, _: &str) -> Result<(), Failure> {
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

impl library_api::Observers for Seeing {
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
    /// The files outside the trees the library's user files hold.
    mems: Arc<Mutex<Vec<Arc<library_application::fakes::Mem>>>>,
}

impl Writing {
    /// The files made outside ctxloom's trees, through any library read.
    pub(crate) fn outside(&self) -> Vec<String> {
        self.mems
            .lock()
            .unwrap()
            .iter()
            .flat_map(|mem| mem.user_paths())
            .collect()
    }

    /// The kill point stops killing: the retry on the daemon that follows.
    pub(crate) fn revive(&self) {
        *self.killing.lock().unwrap() = None;
    }
}

pub(crate) async fn writing() -> Writing {
    writing_killed_at("").await
}

/// As [`writing`], the point `at` panicking (a daemon killed there) until
/// [`Writing::revive`].
pub(crate) async fn writing_killed_at(at: &str) -> Writing {
    let f = fixture_folding(vec!["calm-quiet-heron"]);
    f.api.resolve_project(resolve(COMMIT, "")).await.unwrap();
    f.catch_up().await;
    let mems = Arc::new(Mutex::new(Vec::new()));
    let operations = Arc::new(Recording::default());
    let points = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&points);
    let killing = Arc::new(Mutex::new((!at.is_empty()).then(|| at.to_string())));
    let kill = Arc::clone(&killing);
    let observing = Observing {
        checkouts: f.world.checkouts.clone(),
        harps: Arc::new(OneHarp),
        observers: Arc::new(Seeing(Arc::clone(&operations.files))),
        operations: Arc::clone(&operations) as Arc<dyn Operations>,
        clock: Arc::new(|| 0),
        caches: Arc::new(NoCaches),
        sealing: None,
    };
    let api = f
        .restarted()
        .await
        .reading(Arc::new(Opens(Arc::clone(&mems))))
        .observing(observing)
        .dying_at_writes(Arc::new(move |point: &str| {
            sink.lock().unwrap().push(point.to_string());
            if kill.lock().unwrap().as_deref() == Some(point) {
                panic!("killed at {point}");
            }
        }));
    Writing {
        _f: f,
        api,
        operations,
        points,
        killing,
        mems,
    }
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
