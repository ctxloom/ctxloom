//! A read model held in memory on angzarr-embedded's projector port, run
//! BOTH ways at once (S32, T16): registered in the kernel's registry
//! (`Registry::projector_handler`), so a `HandleSync` waits for it and
//! answers its view, and caught up from the store by a `CatchUp`, which
//! hands it what another process committed. Both drive ONE instance
//! ([`Held`] is a shared handle), so there is one fold per read model, and
//! each page reaches the fold once:
//!
//! - a page at or past where the fold is on its stream is folded; one before
//!   it was folded already (the other driver handed it) and is passed over;
//! - a book holding a tombstone (a purge's `StreamClosed`) at or past where
//!   the fold is restarts the stream there: the pages before it are deleted
//!   and none is owed, the model is handed the book from the tombstone on, and
//!   resets at it (sequences never restart, so nothing else says a stream
//!   was purged);
//! - a book that starts past where the fold is (the kernel's inline book of
//!   a stream another process wrote meanwhile) is a gap: the pages between
//!   are read through [`Fill`], when one is given, and folded first; with
//!   none the book waits for the catch-up, which hands the stream in order;
//!   a read that FAILS is said, [`GapUnfilled`], as the handler's error (the
//!   kernel reports it), the model unchanged, the stream's next book asking
//!   again.
//!
//! What a [`Model`] answers for a book's stream ([`Model::view`]) is the
//! projection (`Projection.projection`): the resource message a `Get` of it
//! returns (daemon.proto's header).

pub mod blocking_side;
pub mod holding;
mod stored;

use std::collections::BTreeMap;
use std::ops::Deref;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use angzarr_embedded::angzarr_ports::tombstone;
use angzarr_embedded::angzarr_ports::BoxFuture;
use angzarr_embedded::angzarr_router::cpb::{ProjectRequest, ProjectResponse};
use angzarr_embedded::angzarr_router::error::CodedError;
use angzarr_embedded::angzarr_router::router::{DynProjectorHandler, PositionKeeper};
use angzarr_embedded::v1::{Cover, EventBook, EventPage};
use angzarr_embedded::{Any, PayloadError, ProjectorHandler, StoreError, Timestamp};
use projection_ports::{Commit, Doc, Op, Projection, ProjectionError, Shape, StreamMark};

/// A read model a [`Held`] folds: its fold, one stream's book at a time as
/// the projector port hands it, and its view of a stream.
pub trait Model: Default + Send + 'static {
    /// The projector's name: what a `HandleSync` names it by.
    const NAME: &'static str;

    /// Fold `book`, one stream's events after the last folded of it. A
    /// tombstone page in it closes the stream: the model resets that stream
    /// there, and what follows starts afresh.
    fn project(&mut self, book: &EventBook) -> Result<(), PayloadError>;

    /// What the model answers for `cover`'s stream as it stands: the
    /// resource message, packed; `None` where it has none for it.
    fn view(&self, cover: &Cover) -> Option<Any>;

    /// A count the model moves whenever its rows change: what a view of all
    /// of them shows, as against every fold (a model may fold much that no
    /// row shows). A fold that leaves it wakes [`Held::changed`] but not
    /// [`Held::revised`]. A model that keeps no such count leaves it at 0.
    fn revision(&self) -> u64 {
        0
    }

    /// The declaration of the model's own database; `None` (the default)
    /// holds the model in memory only. With one, a [`Held::stored`] model keeps its
    /// rows, and where it is on each stream, in its projection (the stored
    /// data is derived: a changed shape clears it and the model refolds).
    const SHAPE: Option<Shape> = None;

    /// The rows that changed since the last [`Model::rows_saved`], as the
    /// projection's operations: a document put for what stands, deleted for
    /// what the fold removed. Read after each fold, committed with the
    /// stream's mark.
    fn row_changes(&self) -> Vec<Op> {
        Vec::new()
    }

    /// The operations of [`Model::row_changes`] were committed: forget them. A
    /// commit that failed is not settled, so the next fold's carries them.
    fn rows_saved(&mut self) {}

    /// Rebuild the model from the documents its projection holds (a start
    /// over a kept projection); the marks restore where it is on each stream.
    fn rows_restore(&mut self, docs: Vec<Doc>) -> Result<(), ProjectionError> {
        let _ = docs;
        Ok(())
    }
}

/// The pages of a stream between two sequences, read from the store: what a
/// [`Held`] folds first when a book starts past where it is.
pub trait Fill: Send + Sync {
    /// `cover`'s pages from `from` up to, not including, `to`, oldest first.
    fn pages<'a>(
        &'a self,
        cover: &'a Cover,
        from: u64,
        to: u64,
    ) -> BoxFuture<'a, Result<Vec<EventPage>, StoreError>>;
}

/// Each read model's generated descriptor, by its component name: what a hand-written projector
/// registers against (angzarr R9, spec 14.146). The declaration is `proto/ctxloom/readmodels`.
pub mod descriptors {
    include!(concat!(env!("OUT_DIR"), "/angzarr-descriptors.rs"));
}

/// The generated descriptor of the read model named `name` (its `Model::NAME`), a projector
/// declared in `proto/ctxloom/readmodels/v1/readmodels.proto`.
///
/// # Panics
///
/// For a name that file does not declare: a bug of the caller, found by the first start.
pub fn declared(name: &str) -> angzarr_embedded::v1::ComponentDescriptor {
    use angzarr_embedded::GeneratedDescriptors as _;
    descriptors::DESCRIPTORS
        .descriptor(name)
        .unwrap_or_else(|failure| panic!("the read model {name} is declared: {failure:?}"))
}

/// The position a page was recorded at in its stream.
fn sequence_of(page: &EventPage) -> u64 {
    page.sequence.map(|at| at.sequence).unwrap_or_default()
}

/// A stream as the fold tells streams apart: aggregate, root and edition.
type Key = (String, Vec<u8>, Option<String>);

fn key(cover: &Cover) -> Key {
    (
        cover.aggregate.clone(),
        cover
            .root
            .as_ref()
            .map(|root| root.value.to_vec())
            .unwrap_or_default(),
        cover.edition.clone(),
    )
}

/// Where the fold is on one stream: the next sequence it is owed.
#[derive(Clone, Debug)]
struct Seen {
    next: u64,
    /// The newest `recorded_at` of the pages folded on the stream.
    at: Option<Timestamp>,
}

/// The later of two instants.
fn later(a: Option<Timestamp>, b: Option<Timestamp>) -> Option<Timestamp> {
    match (a, b) {
        (Some(a), Some(b)) => Some(if (b.seconds, b.nanos) > (a.seconds, a.nanos) {
            b
        } else {
            a
        }),
        (a, b) => a.or(b),
    }
}

/// What admitting a book came to.
#[derive(Debug, PartialEq)]
enum Admitted {
    /// Folded (all, some or none of it, being owed nothing).
    Folded,
    /// It starts past where the fold is: the pages `from..to` are owed first.
    Gap { from: u64, to: u64 },
}

/// The model and where it is on each stream.
#[derive(Default)]
struct Guarded<M> {
    model: M,
    seen: BTreeMap<Key, Seen>,
    /// How many times the model has been handed a book: what a watcher is
    /// woken by, so a book the fold passed over wakes nobody.
    folds: u64,
    /// The streams a failed gap fill left the fold behind on: the missing
    /// range, until a fold passes it. State of the fold, so it is as true
    /// for every holder of the handle as the model itself.
    behind: BTreeMap<Key, Range>,
    /// Why the last commit to the projection failed; none when the last
    /// succeeded (or the model is held in memory only).
    unpersisted: Option<String>,
}

/// A missing range `from..to` of one stream.
type Range = (u64, u64);

impl<M: Model> Guarded<M> {
    /// Fold what of `book` the model is owed, as the module says.
    fn admit(
        &mut self,
        book: &EventBook,
        store: Option<&dyn Projection>,
    ) -> Result<Admitted, PayloadError> {
        let cover = book.cover.clone().unwrap_or_default();
        let key = key(&cover);
        let held = self.seen.get(&key).map_or(0, |seen| seen.next);
        // The last tombstone not yet folded restarts the stream: what was
        // below it is deleted, so nothing before it is owed.
        let closed = book
            .pages
            .iter()
            .rposition(|page| sequence_of(page) >= held && tombstone::is(page));
        let owed: Vec<EventPage> = match closed {
            Some(at) => book.pages[at..].to_vec(),
            None => {
                let Some(first) = book.pages.first() else {
                    return Ok(Admitted::Folded);
                };
                if sequence_of(first) > held {
                    return Ok(Admitted::Gap {
                        from: held,
                        to: sequence_of(first),
                    });
                }
                book.pages
                    .iter()
                    .filter(|page| sequence_of(page) >= held)
                    .cloned()
                    .collect()
            }
        };
        let Some(last) = owed.last().map(sequence_of) else {
            return Ok(Admitted::Folded);
        };
        let newest = owed
            .iter()
            .filter_map(|page| page.meta.as_ref().and_then(|meta| meta.recorded_at))
            .fold(None, |newest, at| later(newest, Some(at)));
        let trimmed = EventBook {
            cover: book.cover.clone(),
            pages: owed,
            snapshot: None,
            next_sequence: book.next_sequence,
        };
        self.model.project(&trimmed)?;
        self.folds += 1;
        // A fold that reached the end of the missing range, or restarted the
        // stream at a tombstone, has caught the stream up.
        if closed.is_some() || self.behind.get(&key).is_some_and(|&(_, to)| last + 1 >= to) {
            self.behind.remove(&key);
        }
        let before = self.seen.get(&key).and_then(|seen| seen.at);
        // After a tombstone the stream starts afresh; what is newest is the
        // newest folded since, but never earlier than before (time only
        // moves on).
        let at = later(before, newest);
        self.seen.insert(key.clone(), Seen { next: last + 1, at });
        if let Some(store) = store {
            self.persist(store, key, last + 1, at);
        }
        Ok(Admitted::Folded)
    }
}

impl<M: Model> Guarded<M> {
    /// Commit what the fold changed with the mark of the stream it folded. A
    /// failure is kept (the model has folded, and is right in memory): the
    /// changes stay unsettled, so the next commit carries them, and the mark
    /// never moves ahead of its rows.
    fn persist(&mut self, store: &dyn Projection, key: Key, next: u64, at: Option<Timestamp>) {
        let (domain, root, edition) = key;
        let commit = Commit {
            ops: self.model.row_changes(),
            mark: Some(StreamMark {
                domain,
                root,
                edition,
                next,
                at: at.map(|at| (at.seconds, at.nanos)),
            }),
        };
        match store.commit(commit) {
            Ok(()) => {
                self.model.rows_saved();
                self.unpersisted = None;
            }
            Err(failed) => self.unpersisted = Some(failed.to_string()),
        }
    }
}

/// The shared model: every clone is the same fold.
pub struct Held<M> {
    inner: Arc<Inner<M>>,
}

struct Inner<M> {
    guarded: Mutex<Guarded<M>>,
    fill: Option<Arc<dyn Fill>>,
    /// The model's own database, where it keeps one ([`Held::stored`]).
    store: Option<Arc<dyn Projection>>,
    /// The model's position and who awaits its change: a future's waker, so
    /// a watch is a task, not a thread parked on a channel.
    following: Mutex<Following>,
    /// The rows' position ([`Model::revision`]) and who awaits its change.
    revised: Mutex<Following>,
}

/// The model's position (how many times a change was announced: a fold that
/// changed it, or a [`Held::notify`]) and the tasks awaiting a change.
#[derive(Default)]
struct Following {
    position: u64,
    wakers: Vec<std::task::Waker>,
}

impl<M> Clone for Held<M> {
    fn clone(&self) -> Self {
        Held {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl<M: Model> Default for Held<M> {
    fn default() -> Self {
        Held::new(None)
    }
}

/// The model, locked: read as the model.
///
/// ONE LOCK AT A TIME: a thread holding a model's lock takes no other held
/// projection's (the daemon's board, the session index, the approvals ...),
/// nor its own again. Two threads taking two of them in opposite orders
/// deadlock for good (a daemon's loop and a `GetSession` once did), and no
/// order is held anywhere, so the rule is the absence of nesting: copy what
/// is needed out, drop the guard, then ask the next. EVERY build, release
/// included, makes the rule a panic naming both models at the second
/// acquisition, whatever the interleaving: every taking of a model's mutex
/// (`lock`, `try_lock`, a read, the projector fold) is tracked, so a nesting
/// fails the one call that made it rather than deadlocking for good. The
/// panic comes before the second mutex is touched, so nothing is poisoned.
pub struct Lock<'h, M> {
    guard: Guard<'h, M>,
}

/// The model's state locked, its registration as a hold, and its place in
/// this thread's nesting record. Field order is drop order: the mutex is let
/// go before the record is cleared.
struct Guard<'h, M> {
    guard: MutexGuard<'h, Guarded<M>>,
    _holding: holding::Holding,
    _entry: nesting::Entry,
}

impl<M> Deref for Guard<'_, M> {
    type Target = Guarded<M>;

    fn deref(&self) -> &Guarded<M> {
        &self.guard
    }
}

impl<M> std::ops::DerefMut for Guard<'_, M> {
    fn deref_mut(&mut self) -> &mut Guarded<M> {
        &mut self.guard
    }
}

impl<M> Deref for Lock<'_, M> {
    type Target = M;

    fn deref(&self) -> &M {
        &self.guard.model
    }
}

mod nesting {
    use std::cell::RefCell;

    thread_local! {
        /// The locks this thread holds: each model's identity and name.
        static HELD: RefCell<Vec<(usize, &'static str)>> = const { RefCell::new(Vec::new()) };
    }

    /// One lock held by this thread, let go with it.
    pub(super) struct Entry(usize);

    /// Record that this thread is about to lock `id`, a model named `name`,
    /// and refuse when it already holds a lock.
    pub(super) fn enter(id: usize, name: &'static str) -> Entry {
        let held = HELD.with(|held| held.borrow().first().copied());
        if let Some((_, other)) = held {
            panic!(
                "held-projection: `{name}` locked while this thread holds `{other}`: \
                 nested held projections deadlock when another thread takes them in \
                 the other order; copy what is needed out and drop the first guard"
            );
        }
        HELD.with(|held| held.borrow_mut().push((id, name)));
        Entry(id)
    }

    impl Drop for Entry {
        fn drop(&mut self) {
            HELD.with(|held| {
                let mut held = held.borrow_mut();
                if let Some(at) = held.iter().rposition(|(id, _)| *id == self.0) {
                    held.remove(at);
                }
            });
        }
    }
}

impl<M: Model> Held<M> {
    /// An empty model; `fill` reads what a gap is owed, where given.
    pub fn new(fill: Option<Arc<dyn Fill>>) -> Held<M> {
        Held {
            inner: Arc::new(Inner {
                guarded: Mutex::new(Guarded::default()),
                fill,
                store: None,
                following: Mutex::new(Following::default()),
                revised: Mutex::new(Following::default()),
            }),
        }
    }

    /// A model kept in `store`: its documents restored into it and the marks
    /// into where it is on each stream, so what it folded before is neither
    /// folded again nor asked of the event store again. Each later fold commits
    /// its changes with the stream's mark. `fill` reads what a gap is owed.
    ///
    /// Refused for a model that declares no [`Model::SHAPE`], and for a
    /// projection that cannot be read.
    pub fn stored(
        fill: Option<Arc<dyn Fill>>,
        store: Arc<dyn Projection>,
    ) -> Result<Held<M>, ProjectionError> {
        if M::SHAPE.is_none() {
            return Err(ProjectionError::Malformed {
                projection: M::NAME.to_string(),
                collection: String::new(),
                ext_err_txt: "the model declares no shape to keep".to_string(),
            });
        }
        let loaded = store.load()?;
        let mut guarded = Guarded::<M>::default();
        guarded.model.rows_restore(loaded.docs)?;
        for mark in loaded.marks {
            let key = (mark.domain, mark.root, mark.edition);
            let at = mark.at.map(|(seconds, nanos)| Timestamp { seconds, nanos });
            guarded.seen.insert(
                key,
                Seen {
                    next: mark.next,
                    at,
                },
            );
        }
        Ok(Held {
            inner: Arc::new(Inner {
                guarded: Mutex::new(guarded),
                fill,
                store: Some(store),
                following: Mutex::new(Following::default()),
                revised: Mutex::new(Following::default()),
            }),
        })
    }

    /// Where a catch-up of this model resumes: its own positions, listed through its keeper (its
    /// projection's marks). None for a model held in memory, which a catch-up folds from 0.
    pub fn positions(&self) -> Option<Arc<dyn angzarr_embedded::angzarr_bus::Positions>> {
        let handler: Arc<dyn DynProjectorHandler> = Arc::new(self.clone());
        let kept = angzarr_embedded::KeptPositions::of(handler)?;
        Some(Arc::new(kept))
    }

    /// The model's own database, where it keeps one: what a turn prep queries.
    pub fn projection(&self) -> Option<&Arc<dyn Projection>> {
        self.inner.store.as_ref()
    }

    /// Why the model's last commit to its projection failed; none when it
    /// succeeded or the model keeps no projection.
    pub fn unpersisted(&self) -> Option<String> {
        self.guarded().unpersisted.clone()
    }

    /// The model's state, locked: every taking of the lock, a read model's
    /// own folds and reads included, is registered while it is held
    /// ([`holding`]), so a hold that never ends names its holder, and is
    /// refused while this thread holds another ([`nesting`]).
    fn guarded(&self) -> Guard<'_, M> {
        blocking_side::refuse_on_worker(M::NAME);
        let entry = nesting::enter(self.identity(), M::NAME);
        let guard = self
            .inner
            .guarded
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        Guard {
            guard,
            _holding: holding::held(M::NAME),
            _entry: entry,
        }
    }

    fn identity(&self) -> usize {
        Arc::as_ptr(&self.inner) as usize
    }

    /// The model, locked.
    pub fn lock(&self) -> Lock<'_, M> {
        Lock {
            guard: self.guarded(),
        }
    }

    /// The model, locked if its lock is free; none while it is held. What a
    /// status read takes, so it never queues behind a fold or a long hold.
    pub fn try_lock(&self) -> Option<Lock<'_, M>> {
        let guard = holding::patiently(|| self.try_guard())?;
        Some(Lock { guard })
    }

    /// The state's lock, if it is free this instant. A try that finds it held
    /// waits on nothing and so cannot deadlock: the nesting is refused only
    /// when the lock is taken.
    fn try_guard(&self) -> Option<Guard<'_, M>> {
        blocking_side::refuse_on_worker(M::NAME);
        let guard = match self.inner.guarded.try_lock() {
            Ok(guard) => guard,
            Err(std::sync::TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return None,
        };
        Some(Guard {
            _entry: nesting::enter(self.identity(), M::NAME),
            guard,
            _holding: holding::held(M::NAME),
        })
    }

    /// Announce a change without a fold: what the model reads from beyond its
    /// events (a lock let go) has changed.
    pub fn notify(&self) {
        Self::wake(&self.inner.following);
        Self::wake(&self.inner.revised);
    }

    /// Move `following`'s position and wake every task awaiting it.
    fn wake(following: &Mutex<Following>) {
        let wakers = {
            let mut following = Self::followed(following);
            following.position += 1;
            std::mem::take(&mut following.wakers)
        };
        for waker in wakers {
            waker.wake();
        }
    }

    fn followed(following: &Mutex<Following>) -> MutexGuard<'_, Following> {
        following.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn following(&self) -> MutexGuard<'_, Following> {
        Self::followed(&self.inner.following)
    }

    /// The model's position: it moves each time a change is announced, never
    /// back. A reader that read the model at a position awaits
    /// [`Held::changed`] from it, so no change between its read and its wait
    /// is lost.
    pub fn position(&self) -> u64 {
        self.following().position
    }

    /// Resolves, with the new position, once the model's position is past
    /// `since`: at once when it already is. A future: nothing parks a thread
    /// on it, and a dropped one leaves nothing behind.
    pub fn changed(&self, since: u64) -> Changed<'_, M> {
        Changed::of(&self.inner.following, since)
    }

    /// The rows' position: it moves each time a fold changes the model's
    /// [`Model::revision`], or a change is announced ([`Held::notify`]),
    /// never back.
    pub fn revision_position(&self) -> u64 {
        Self::followed(&self.inner.revised).position
    }

    /// Resolves, with the new rows' position, once it is past `since`: what
    /// a view of the model's rows awaits, not woken by a fold that left them.
    pub fn revised(&self, since: u64) -> Changed<'_, M> {
        Changed::of(&self.inner.revised, since)
    }

    /// How many tasks await [`Held::changed`] now: what a test forces a
    /// parked watch by, never waiting for it to happen.
    pub fn awaiting(&self) -> usize {
        self.following().wakers.len()
    }

    /// Where this projector is BEHIND: each stream a gap fill failed on and
    /// no fold has since passed, with the range it is missing. Empty when it
    /// is caught up as far as it knows. Derived from the fold, so a read
    /// answered from the model can say the model may be out of date.
    pub fn behind(&self) -> Vec<Behind> {
        Self::behind_of(&self.guarded())
    }

    /// [`Held::behind`], or none when the model's lock stays held for
    /// [`holding::PATIENCE`] tries: a status read answers without queueing behind
    /// a long hold.
    pub fn try_behind(&self) -> Option<Vec<Behind>> {
        let guarded = holding::patiently(|| self.try_guard())?;
        Some(Self::behind_of(&guarded))
    }

    fn behind_of(guarded: &Guarded<M>) -> Vec<Behind> {
        guarded
            .behind
            .iter()
            .map(|((domain, root, edition), &(from, to))| Behind {
                projector: M::NAME,
                domain: domain.clone(),
                root: hex::encode(root),
                from,
                to,
                as_of: guarded
                    .seen
                    .get(&(domain.clone(), root.clone(), edition.clone()))
                    .and_then(|seen| seen.at),
            })
            .collect()
    }

    /// The newest `recorded_at` of the events folded on the stream
    /// `domain`/`root`: how current the model is on it. None for a stream it
    /// has folded nothing of, or whose events carry no instant.
    pub fn last_recorded(&self, domain: &str, root: &[u8]) -> Option<Timestamp> {
        self.guarded()
            .seen
            .iter()
            .filter(|((seen_domain, seen_root, _), _)| seen_domain == domain && seen_root == root)
            .fold(None, |newest, (_, seen)| later(newest, seen.at))
    }

    /// The next sequence the fold is owed on the stream `domain`/`root`
    /// (zero for one it has seen nothing of): where the model is on that
    /// stream, ordered, so a read that needs a stream's events up to a head
    /// compares its head with this.
    pub fn next_of(&self, domain: &str, root: &[u8]) -> u64 {
        self.guarded()
            .seen
            .iter()
            .filter(|((seen_domain, seen_root, _), _)| seen_domain == domain && seen_root == root)
            .map(|(_, seen)| seen.next)
            .max()
            .unwrap_or(0)
    }
}

/// [`Held::changed`]'s and [`Held::revised`]'s future.
pub struct Changed<'h, M> {
    following: &'h Mutex<Following>,
    since: u64,
    model: std::marker::PhantomData<fn() -> M>,
}

impl<'h, M> Changed<'h, M> {
    fn of(following: &'h Mutex<Following>, since: u64) -> Changed<'h, M> {
        Changed {
            following,
            since,
            model: std::marker::PhantomData,
        }
    }
}

impl<M: Model> std::future::Future for Changed<'_, M> {
    type Output = u64;

    fn poll(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<u64> {
        let mut following = Held::<M>::followed(self.following);
        if following.position > self.since {
            return std::task::Poll::Ready(following.position);
        }
        following.wakers.push(cx.waker().clone());
        std::task::Poll::Pending
    }
}

impl<M: Model> ProjectorHandler for Held<M> {
    fn name(&self) -> &str {
        M::NAME
    }

    /// A held model over a projection keeps its own position (decision 14.172): its marks are
    /// committed with its rows, so angzarr keeps none for it and asks ([`stored`]).
    fn keeper(&self) -> Option<&dyn PositionKeeper> {
        self.inner
            .store
            .as_ref()
            .map(|_| self as &dyn PositionKeeper)
    }

    async fn dispatch(&self, request: &ProjectRequest) -> Result<ProjectResponse, CodedError> {
        let book = request.events.clone().unwrap_or_default();
        let cover = book.cover.clone().unwrap_or_default();
        let owed = book.clone();
        let (before, revision, admitted) = self
            .off_worker(move |held| {
                let mut guarded = held.guarded();
                let revision = guarded.model.revision();
                (
                    guarded.folds,
                    revision,
                    guarded.admit(&owed, held.inner.store.as_deref()),
                )
            })
            .await;
        let admitted = admitted.map_err(|e| bug(&e))?;
        if let (Admitted::Gap { from, to }, Some(fill)) = (admitted, &self.inner.fill) {
            // A gap the store cannot fill is SAID, as the handler's error: the
            // kernel reports it and dead-letters the book, as any fold that
            // failed. The model keeps its state (nothing is folded out of
            // order) and the stream's next book asks the fill again.
            match fill.pages(&cover, from, to).await {
                Ok(mut pages) => {
                    pages.extend(book.pages.iter().cloned());
                    let whole = EventBook { pages, ..book };
                    self.off_worker(move |held| {
                        held.guarded().admit(&whole, held.inner.store.as_deref())
                    })
                    .await
                    .map_err(|e| bug(&e))?;
                }
                Err(error) => {
                    let behind = key(&cover);
                    self.off_worker(move |held| {
                        held.guarded().behind.insert(behind, (from, to));
                    })
                    .await;
                    return Err(GapUnfilled {
                        projector: M::NAME,
                        domain: cover.aggregate.clone(),
                        root: hex::encode(cover.root.as_ref().map_or(&[][..], |root| &root.value)),
                        from,
                        to,
                        ext_err_txt: error.to_string(),
                    }
                    .coded());
                }
            }
        }
        let viewed = cover.clone();
        let (folded, revised, projection) = self
            .off_worker(move |held| {
                let guarded = held.guarded();
                (
                    guarded.folds != before,
                    guarded.model.revision() != revision,
                    guarded.model.view(&viewed),
                )
            })
            .await;
        if folded {
            Self::wake(&self.inner.following);
        }
        if revised {
            Self::wake(&self.inner.revised);
        }
        Ok(ProjectResponse {
            projection,
            preview: None,
        })
    }
}

impl<M: Model> Held<M> {
    /// `read` given the model, locked on the blocking side ([`Held::lock`]
    /// there), for a caller that is a task: it waits on the lock off the
    /// async workers.
    pub async fn read_off_worker<R: Send + 'static>(
        &self,
        read: impl FnOnce(&M) -> R + Send + 'static,
    ) -> R {
        self.off_worker(move |held| read(&held.lock())).await
    }

    /// `section` run with the model's lock taken on the blocking side: the
    /// kernel hands a commit to the projector from whatever task made it, and
    /// a lock waited on from an async worker parks it. A thread already on
    /// the blocking side, and one outside any runtime, run it in place.
    async fn off_worker<R: Send + 'static>(
        &self,
        section: impl FnOnce(&Held<M>) -> R + Send + 'static,
    ) -> R {
        if blocking_side::on_blocking_side() || tokio::runtime::Handle::try_current().is_err() {
            return section(self);
        }
        let held = self.clone();
        match blocking_side::spawn_blocking(move || section(&held)).await {
            Ok(done) => done,
            Err(joined) => match joined.try_into_panic() {
                Ok(panic) => std::panic::resume_unwind(panic),
                // The runtime is shutting down: this task is dropped with it.
                Err(_) => std::future::pending().await,
            },
        }
    }
}

/// One stream a projector is behind on: its `from..to` pages were never
/// folded because the store could not give them.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Behind {
    /// The projector's name (`Model::NAME`).
    pub projector: &'static str,
    /// The stream's domain.
    pub domain: String,
    /// The stream's root, in hex.
    pub root: String,
    /// The first sequence missing.
    pub from: u64,
    /// The sequence after the last missing.
    pub to: u64,
    /// The newest instant folded on the stream: how current the model is on
    /// it. None when it folded nothing of the stream.
    pub as_of: Option<Timestamp>,
}

/// What a holder of a read model's handle asks to know whether it is
/// behind, without knowing the model's type: object safe, so a daemon keeps a
/// list of them.
pub trait Behindness: Send + Sync {
    /// Where the projector is behind, as [`Held::behind`] says.
    fn behind(&self) -> Vec<Behind>;
    /// [`Behindness::behind`], or none when the model's lock is held: what a
    /// status read asks, so it never queues behind a fold.
    fn try_behind(&self) -> Option<Vec<Behind>>;
}

impl<M: Model> Behindness for Held<M> {
    fn behind(&self) -> Vec<Behind> {
        Held::behind(self)
    }

    fn try_behind(&self) -> Option<Vec<Behind>> {
        Held::try_behind(self)
    }
}

/// A projector's gap fill failed: the store could not give the pages between
/// where the model is on a stream and where a book starts, so the model did
/// not fold the book. Said as the handler's error, never a panic: the model is
/// as it was and the stream's next book retries the fill.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct GapUnfilled {
    /// The projector's name (`Model::NAME`).
    pub projector: &'static str,
    /// The stream's domain.
    pub domain: String,
    /// The stream's root, in hex.
    pub root: String,
    /// The first sequence missing.
    pub from: u64,
    /// The sequence the book starts at, not missing.
    pub to: u64,
    /// The store's own text.
    pub ext_err_txt: String,
}

impl GapUnfilled {
    /// This as the projector port's bug: its code and args.
    fn coded(&self) -> CodedError {
        use angzarr_embedded::coded_diagnostic::{Arg, Diagnostic as _};
        let args = self.args().into_iter().filter_map(|(name, arg)| match arg {
            Arg::Str(value) => Some((name.to_string(), value)),
            _ => None,
        });
        CodedError::bug(self.code(), args)
    }
}

impl std::fmt::Display for GapUnfilled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl coded_diagnostic::Diagnostic for GapUnfilled {
    fn code(&self) -> &str {
        coded_diagnostic::code!("gap-unfilled")
    }

    fn args(&self) -> Vec<(&str, coded_diagnostic::Arg)> {
        vec![
            ("projector", self.projector.into()),
            ("domain", self.domain.as_str().into()),
            ("root", self.root.as_str().into()),
            ("from", self.from.to_string().as_str().into()),
            ("to", self.to.to_string().as_str().into()),
            ("ext_err_txt", self.ext_err_txt.as_str().into()),
        ]
    }
}

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// One value of every diagnostic, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn coded_diagnostic::Diagnostic>> {
    vec![Box::new(GapUnfilled {
        projector: "session-index",
        domain: "sessions".to_string(),
        root: "0123456789abcdef0123456789abcdef".to_string(),
        from: 3,
        to: 7,
        ext_err_txt: "the store is unavailable".to_string(),
    })]
}

/// `error`, an event the model cannot read, as the projector port's bug: its
/// code, and its text args (the type URL it names).
pub fn bug(error: &PayloadError) -> CodedError {
    use angzarr_embedded::coded_diagnostic::{Arg, Diagnostic as _};
    let args = error
        .args()
        .into_iter()
        .filter_map(|(name, arg)| match arg {
            Arg::Str(value) => Some((name.to_string(), value)),
            _ => None,
        });
    CodedError::bug(error.code(), args)
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
