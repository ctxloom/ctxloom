//! Each session's HOLD on disk (s4-Q14, H1): run-ports' [`HeldFacts`] over
//! the file-system seam, `<home>/.ctxloom/held/<session root>.held`, in
//! `frame`'s format, behind two `file-lock` locks per session.
//!
//! - `<root>.lock`, the APPEND lock, short: taken by an append, an
//!   emptiness check, a take's snapshot, a settle's rewrite and a discard,
//!   each for its own call. A hook waits for it at most [`APPEND_WAIT`]
//!   (the wait, or the pause it is made of, is the constructor's: a test
//!   forces a held lock through it, never by sleeping).
//! - `<root>.flush.lock`, the FLUSH lock: a take holds it from its snapshot
//!   until its batch is settled or dropped, and it is NEVER waited for: of
//!   several processes taking one hold at once (the session's next hook, a
//!   CLI command, the frontend: any of an up-to-date version) exactly one
//!   gets the batch, the others `None`, and nothing cuts the hold twice.
//!
//! The two lock files do not outlive the hold: whichever call finds a root's
//! hold gone (a settle that empties it, a discard, a take or an emptiness
//! check of a root that holds nothing) removes them, each only while holding
//! its lock; a flush lock another holds is left to its holder. Every lock is
//! taken through `file-lock`, which re-checks, once granted, that the path
//! still names the file locked and takes the lock again if not, so a taker
//! that raced the removal locks the file made anew, never an orphan.
//!
//! `<root>.held.idx` is the hold's INDEX (`index`): where its live records
//! begin and end, how many there are, and the frame headers that say the
//! index belongs to this file. An append, a count, an emptiness check and a
//! take read the index and the bytes past what it covers, never the hold
//! whole; an index that is missing, torn or stale is not believed and the
//! hold is scanned whole once, as holds were before the index existed
//! (those files need no migration: the frames are unchanged).
//!
//! A settle that delivered a PREFIX of what it took moves the index's head
//! and rewrites nothing; any other cut, and one that leaves the cut bytes
//! outnumbering the live ones, rewrites the hold (a 0600 temporary renamed
//! over it) to the records kept, then whatever was appended after the
//! snapshot. It acts only when the hold still has the snapshot's first and
//! last frames where they were: a hold discarded (and held anew) meanwhile
//! is left as it is. A crash that loses a head move leaves the cut records
//! to be delivered again, each a DUPLICATE. A crash between delivering
//! and settling leaves the snapshot's records to be delivered again, each
//! a DUPLICATE by its external id.
//!
//! A torn tail (an append that crashed) is cut by the next append or take;
//! corruption has its valid prefix kept and the rest set aside as
//! `<root>.held.corrupt-<n>` (0600, never parsed again), so later appends
//! start clean. A settle's records the flusher sets aside (`Fate::SetAside`:
//! ones it can never deliver, s4-Q14 H3) go there too, their frames as
//! they were, one part a settle. A hold in a format this ctxloom does not know is never
//! touched. Every append is synced (`Fs::sync_file`) before it is answered, so a
//! kept record survives the machine's crash, not only the process's; a settle
//! and a creation go through `write_atomic`, which syncs too.
//!
//! Modes: the `held` directory is made and tightened 0700, a hold created
//! 0600 and tightened 0600, at every use, before any lock is taken, as the
//! store's opener tightens; a mode that cannot be set fails the call
//! (`run-ports-hold-restrict`). On Windows the seam sets no mode: the
//! profile's ACL holds them (M8).

mod frame;
mod index;

use std::collections::BTreeMap;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use file_lock::{LockError, Locked};
use file_system::{Fs, Open, Perms};
use os::Mode;
use prost::Message as _;
use run_ports::{
    Batch, Bound, Fate, GapWhy, Held, HeldBody, HeldCommand, HeldEntry, HeldFact, HeldFacts,
    HeldGap, HoldError, HoldSummary, Settle, Settled, APPEND_WAIT, GAP_SLACK, HELD_DIR, HOME_BOUND,
    SESSION_BOUND,
};
use uuid::Uuid;

use frame::{Scan, Tail, HEADER, MAGIC};
use index::{header_of, Index, Kind};

/// The holds' directory's mode: its owner's alone (os's own constant is
/// test support only, so the store's opener spells it too).
const PRIVATE_DIR: Mode = Mode::from_bits(0o700);

/// A lock's pause between tries while another holds it: `Ok` to try again,
/// an error to give up.
pub type Pause = Box<dyn FnMut() -> Result<(), LockError> + Send>;

/// What makes the append lock's pause for a lock path.
type Pauses = Arc<dyn Fn(&Path) -> Pause + Send + Sync>;

/// What [`Spool::set_aside_unknown`] moved: the holds that named a type the caller does not
/// know, where they went and how many records they kept.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SetAsideUnknown {
    /// The holds moved aside.
    pub files: u64,
    /// The facts and commands those holds kept (a gap is a hole, not a record).
    pub records: u64,
    /// Where each went, `<root>.held.unknown-<stamp>`, in the order of its root.
    pub moved: Vec<PathBuf>,
}

/// The holds of one ctxloom home.
#[derive(Clone)]
pub struct Spool {
    fs: Arc<dyn Fs>,
    dir: PathBuf,
    session_bound: u64,
    home_bound: u64,
    pauses: Pauses,
}

impl std::fmt::Debug for Spool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Spool")
            .field("dir", &self.dir)
            .finish_non_exhaustive()
    }
}

impl Spool {
    /// The holds of the ctxloom home `home` (absolute), at [`HELD_DIR`],
    /// with the rulings' bounds, waiting [`APPEND_WAIT`] for an append lock.
    pub fn at_home(fs: Arc<dyn Fs>, home: &Path) -> Spool {
        Spool {
            fs,
            dir: home.join(HELD_DIR),
            session_bound: SESSION_BOUND,
            home_bound: HOME_BOUND,
            pauses: Arc::new(|path| Box::new(file_lock::until(path, APPEND_WAIT))),
        }
    }

    /// Waiting up to `wait` for an append lock (a daemon's longer wait).
    pub fn waiting(self, wait: Duration) -> Spool {
        self.pausing(move |path| Box::new(file_lock::until(path, wait)))
    }

    /// Pausing as `pauses` makes each append lock's pause: the seam a test
    /// forces a held lock through.
    pub fn pausing(self, pauses: impl Fn(&Path) -> Pause + Send + Sync + 'static) -> Spool {
        Spool {
            pauses: Arc::new(pauses),
            ..self
        }
    }

    /// Bounded at `session` bytes a hold and `home` bytes in all.
    pub fn bounded(self, session: u64, home: u64) -> Spool {
        Spool {
            session_bound: session,
            home_bound: home,
            ..self
        }
    }

    /// The longest record a hold can have: none is framed past the
    /// session's bound and its gaps' slack, so a longer length is
    /// corruption.
    fn longest(&self) -> u64 {
        self.session_bound.saturating_add(GAP_SLACK)
    }

    /// Every hold whose records name a type `known` does not know (a record a build before the
    /// types moved wrote) moved aside whole, as the file it was, to `<root>.held.unknown-<stamp>`
    /// (the next free `-<n>` when that is taken: nothing is written over a file): never read,
    /// delivered or deleted again. A hold another process is taking is left for the next sweep, and
    /// a hold in a format this build does not read is never touched. `known` is asked each type's
    /// full name (`ctxloom.runs.v1.RecordPromptSubmitted`). A record whose book does not decode
    /// names no type, and a gap none: a hold of those stays, as the flush's own judgement of it
    /// stands.
    pub fn set_aside_unknown(
        &self,
        known: &dyn Fn(&str) -> bool,
        stamp: &str,
    ) -> Result<SetAsideUnknown, HoldError> {
        let mut done = SetAsideUnknown::default();
        for session in self.sessions()? {
            let Some(flush) = self.flush_lock(&session)? else {
                continue;
            };
            let append = self.append_lock(&session)?;
            let path = self.hold_path(&session);
            let Some(bytes) = self.read(&path)? else {
                self.reap(&session, &append, Some(&flush))?;
                continue;
            };
            let Ok(mut scan) = frame::scan(&bytes, self.longest()) else {
                continue;
            };
            self.skip_cut(&session, &path, bytes.len() as u64, &mut scan);
            let entries = scan.entries.iter().map(|(entry, _)| entry);
            if !entries.clone().any(|entry| names_unknown(entry, known)) {
                continue;
            }
            let records = entries
                .filter(|entry| !matches!(entry, HeldEntry::Gap(_)))
                .count() as u64;
            let aside = self.moved_aside(&session, &path, stamp)?;
            remove(&*self.fs, &self.index_path(&session))?;
            self.reap(&session, &append, Some(&flush))?;
            done.files += 1;
            done.records += records;
            done.moved.push(aside);
        }
        Ok(done)
    }

    /// `path`, `session`'s hold, renamed to the first free `<root>.held.unknown-<stamp>[-<n>]`,
    /// which is where it went.
    fn moved_aside(&self, session: &Uuid, path: &Path, stamp: &str) -> Result<PathBuf, HoldError> {
        for n in 0u32.. {
            let name = match n {
                0 => format!("{session}.held.unknown-{stamp}"),
                n => format!("{session}.held.unknown-{stamp}-{n}"),
            };
            let to = self.dir.join(name);
            match self.fs.rename_noreplace(path, &to) {
                Ok(()) => return Ok(to),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(io_error(&to, &e)),
            }
        }
        unreachable!("u32 set-aside names")
    }

    /// The holds' directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// `session`'s hold.
    pub fn hold_path(&self, session: &Uuid) -> PathBuf {
        self.dir.join(format!("{session}.held"))
    }

    /// `session`'s append lock.
    pub fn append_lock_path(&self, session: &Uuid) -> PathBuf {
        self.dir.join(format!("{session}.lock"))
    }

    /// `session`'s flush lock.
    pub fn flush_lock_path(&self, session: &Uuid) -> PathBuf {
        self.dir.join(format!("{session}.flush.lock"))
    }

    /// The directory, made and tightened 0700.
    fn private_dir(&self) -> Result<(), HoldError> {
        self.fs
            .create_dir_all(&self.dir, PRIVATE_DIR)
            .map_err(|e| io_error(&self.dir, &e))?;
        self.fs
            .set_permissions(&self.dir, PRIVATE_DIR)
            .map_err(|e| restrict_error(&self.dir, &e))
    }

    fn append_lock(&self, session: &Uuid) -> Result<Locked, HoldError> {
        let path = self.append_lock_path(session);
        let mut pause = (self.pauses)(&path);
        file_lock::lock(&*self.fs, &path, &mut pause).map_err(|e| lock_error(&path, &e))
    }

    /// The flush lock, at once; `None` when another holds it.
    fn flush_lock(&self, session: &Uuid) -> Result<Option<Locked>, HoldError> {
        let path = self.flush_lock_path(session);
        let shown = path.display().to_string();
        let mut at_once = || {
            Err(LockError::Timeout {
                path: shown.clone(),
                waited_ms: 0,
            })
        };
        match file_lock::lock(&*self.fs, &path, &mut at_once) {
            Ok(locked) => Ok(Some(locked)),
            Err(LockError::Timeout { .. }) => Ok(None),
            Err(e) => Err(lock_error(&path, &e)),
        }
    }

    /// Reaps the session's lock files once its hold is gone, so they do not
    /// pile up one pair per root forever. The caller holds `append` and has
    /// found (or made) the hold absent; no hold can appear before it lets go.
    ///
    /// A lock file is removed only while its lock is held, and every taker
    /// re-checks, once granted, that the path still names the file it locked
    /// and takes the lock again if not (`file-lock`'s LOCK_PROTOCOL 2), so a
    /// taker that opened the removed file meanwhile locks the file made
    /// anew, not an orphan. The flush lock is the caller's (`flush`) or taken
    /// at once here; one another holds is left, and its holder reaps it.
    fn reap(
        &self,
        session: &Uuid,
        _append: &Locked,
        flush: Option<&Locked>,
    ) -> Result<(), HoldError> {
        remove(&*self.fs, &self.index_path(session))?;
        remove(&*self.fs, &self.append_lock_path(session))?;
        let flush_path = self.flush_lock_path(session);
        if flush.is_some() || self.flush_lock(session)?.is_some() {
            remove(&*self.fs, &flush_path)?;
        }
        Ok(())
    }

    /// [`Spool::reap`] when the session's hold is not there.
    fn reap_unheld(
        &self,
        session: &Uuid,
        append: &Locked,
        flush: Option<&Locked>,
    ) -> Result<(), HoldError> {
        let held = self
            .fs
            .exists(&self.hold_path(session))
            .map_err(|e| io_error(&self.hold_path(session), &e))?;
        if held {
            return Ok(());
        }
        self.reap(session, append, flush)
    }

    /// The hold's bytes; none when there is none. An existing hold is
    /// tightened 0600 first.
    fn read(&self, path: &Path) -> Result<Option<Vec<u8>>, HoldError> {
        match self.fs.read(path) {
            Ok(bytes) => {
                self.fs
                    .set_permissions(path, Mode::PRIVATE_FILE)
                    .map_err(|e| restrict_error(path, &e))?;
                Ok(Some(bytes))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(io_error(path, &e)),
        }
    }

    fn scan(&self, path: &Path, bytes: &[u8]) -> Result<Scan, HoldError> {
        frame::scan(bytes, self.longest()).map_err(|_| HoldError::Format {
            path: path.display().to_string(),
        })
    }

    /// Under the append lock: the hold read WHOLE, its torn tail cut and its
    /// corruption set aside, so what is on disk is its valid prefix.
    /// `None` when there is no hold. The slow path: a hold with a believed
    /// index is [`Spool::live`]d without it.
    fn repair_whole(&self, session: &Uuid) -> Result<Option<(Vec<u8>, Scan)>, HoldError> {
        let path = self.hold_path(session);
        let Some(mut bytes) = self.read(&path)? else {
            return Ok(None);
        };
        let scan = self.scan(&path, &bytes)?;
        if scan.tail == Tail::Corrupt {
            self.set_aside(session, &bytes[scan.valid_end..])?;
        }
        if bytes.is_empty() {
            // An empty file is an empty hold whose creation tore.
            bytes = MAGIC.to_vec();
            self.write(&path, &bytes)?;
            return Ok(Some((bytes, scan)));
        }
        if scan.legacy {
            // An older format is made the current one before anything is
            // appended behind it: a reader of the older format would take a
            // newer record for corruption and set the rest aside. Each
            // record is framed anew, as the current format carries it.
            let frames: Vec<u8> = scan
                .entries
                .iter()
                .flat_map(|(entry, _)| frame::frame(entry))
                .collect();
            bytes = [&MAGIC[..], &frames].concat();
            self.write(&path, &bytes)?;
            let scan = self.scan(&path, &bytes)?;
            return Ok(Some((bytes, scan)));
        }
        if scan.tail != Tail::Clean {
            // The magic, then the whole frames: a valid prefix past the
            // magic starts with it, and one that tore before its magic was
            // whole (`valid_end` 0) has no frames, so it is the magic alone.
            let frames = bytes.get(MAGIC.len()..scan.valid_end).unwrap_or_default();
            bytes = [&MAGIC[..], frames].concat();
            self.write(&path, &bytes)?;
        }
        Ok(Some((bytes, scan)))
    }

    /// `rest`, the bytes past a hold's valid prefix, kept as the first free
    /// `<root>.held.corrupt-<n>`.
    fn set_aside(&self, session: &Uuid, rest: &[u8]) -> Result<(), HoldError> {
        for n in 1u32.. {
            let path = self.dir.join(format!("{session}.held.corrupt-{n}"));
            match self.fs.open(&path, Open::CreateNew(Mode::PRIVATE_FILE)) {
                Ok(mut file) => {
                    return file.write_all(rest).map_err(|e| io_error(&path, &e));
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(io_error(&path, &e)),
            }
        }
        unreachable!("u32 set-aside files")
    }

    fn write(&self, path: &Path, bytes: &[u8]) -> Result<(), HoldError> {
        self.fs
            .write_atomic(path, bytes, Perms::Exact(Mode::PRIVATE_FILE))
            .map_err(|e| io_error(path, &e))
    }

    /// `session`'s index, beside its hold.
    pub fn index_path(&self, session: &Uuid) -> PathBuf {
        self.dir.join(format!("{session}.held.idx"))
    }

    /// `len` bytes of `path` from `at`; none when the file does not have
    /// them (so a caller deciding whether to believe an index never fails
    /// on one).
    fn peek(&self, path: &Path, at: u64, len: usize) -> Option<Vec<u8>> {
        let mut file = self.fs.open(path, Open::Read).ok()?;
        file.seek(SeekFrom::Start(at)).ok()?;
        let mut bytes = vec![0; len];
        file.read_exact(&mut bytes).ok()?;
        Some(bytes)
    }

    /// As [`Spool::peek`], failing the call when the bytes are not there.
    fn read_at(&self, path: &Path, at: u64, len: usize) -> Result<Vec<u8>, HoldError> {
        self.peek(path, at, len).ok_or_else(|| {
            io_error(
                path,
                &io::Error::new(io::ErrorKind::UnexpectedEof, "hold shorter than read"),
            )
        })
    }

    /// The hold's index, when it is believed: whole, within the hold, and
    /// the frames it names are the hold's own (a hold rewritten behind it
    /// does not carry its two frame headers where it says). `len` is the
    /// hold's size.
    fn believed(&self, session: &Uuid, path: &Path, len: u64) -> Option<Index> {
        let bytes = self.fs.read(&self.index_path(session)).ok()?;
        let index = Index::decode(&bytes)?;
        if index.head < MAGIC.len() as u64 || index.head > index.end || index.end > len {
            return None;
        }
        if index.entries == 0 {
            return (index.head == index.end).then_some(index);
        }
        let names = |at: u64, header: &[u8; HEADER]| {
            at >= index.head
                && at + HEADER as u64 <= index.end
                && self.peek(path, at, HEADER).as_deref() == Some(&header[..])
        };
        (names(index.head, &index.head_hdr) && names(index.last_start, &index.last_hdr))
            .then_some(index)
    }

    /// The index of a hold it describes to its last byte: what a reader that
    /// takes no lock can answer from alone.
    fn believed_whole(&self, session: &Uuid, path: &Path) -> Option<Index> {
        let len = self.fs.metadata(path).ok()?.len;
        self.believed(session, path, len)
            .filter(|index| index.end == len)
    }

    /// Records `index`. The index is derived data: an append updates it with
    /// a plain overwrite (a torn one fails its CRC and the hold is scanned),
    /// a settle that moves `head` writes it atomically so a cut is not
    /// undone; one that cannot be written is removed, never left stale.
    fn write_index(&self, session: &Uuid, index: &Index, durable: bool) {
        let path = self.index_path(session);
        let bytes = index.encode();
        let wrote = if durable {
            self.fs
                .write_atomic(&path, &bytes, Perms::Exact(Mode::PRIVATE_FILE))
        } else {
            self.fs
                .open(&path, Open::Create(Mode::PRIVATE_FILE))
                .and_then(|mut file| file.write_all(&bytes))
        };
        if wrote.is_err() {
            // Best effort: a stale index is refused by `believed`, and with
            // none the hold is scanned whole.
            drop(remove(&*self.fs, &path));
        }
    }

    /// Under the append lock: the hold as it is, repaired, its index
    /// current. A believed index costs a stat, the index and the bytes
    /// appended since it was written; none costs one scan of the hold.
    fn live(&self, session: &Uuid) -> Result<Option<Live>, HoldError> {
        let path = self.hold_path(session);
        let len = match self.fs.metadata(&path) {
            Ok(meta) => meta.len,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(io_error(&path, &e)),
        };
        self.fs
            .set_permissions(&path, Mode::PRIVATE_FILE)
            .map_err(|e| restrict_error(&path, &e))?;
        match self.believed(session, &path, len) {
            Some(index) if index.end == len => Ok(Some(Live { index, len })),
            Some(index) => self.caught_up(session, &path, index, len).map(Some),
            None => self.rebuilt(session),
        }
    }

    /// `index`'s hold has bytes past what it covers: scan those alone, cut a
    /// torn tail, set corruption aside, and index what is whole.
    fn caught_up(
        &self,
        session: &Uuid,
        path: &Path,
        mut index: Index,
        len: u64,
    ) -> Result<Live, HoldError> {
        let past = self.read_at(path, index.end, (len - index.end) as usize)?;
        let scan = frame::scan_frames(&past, self.longest());
        if scan.tail == Tail::Corrupt {
            self.set_aside(session, &past[scan.valid_end..])?;
        }
        let valid = index.end + scan.valid_end as u64;
        if scan.tail != Tail::Clean {
            let file = self
                .fs
                .open(path, Open::Append(Mode::PRIVATE_FILE))
                .map_err(|e| io_error(path, &e))?;
            file.set_len(valid).map_err(|e| io_error(path, &e))?;
            self.fs
                .sync_file(&file, path)
                .map_err(|e| io_error(path, &e))?;
        }
        for (entry, range) in &scan.entries {
            index.push(index.end, &past[range.clone()], kind_of(entry));
        }
        self.write_index(session, &index, false);
        Ok(Live { index, len: valid })
    }

    /// No believed index: the hold read whole and repaired, then indexed.
    fn rebuilt(&self, session: &Uuid) -> Result<Option<Live>, HoldError> {
        let Some((bytes, scan)) = self.repair_whole(session)? else {
            return Ok(None);
        };
        let index = index_of(&bytes, &scan);
        self.write_index(session, &index, false);
        Ok(Some(Live {
            index,
            len: bytes.len() as u64,
        }))
    }

    /// `scan`, a hold read whole, without the records already cut off its
    /// front, when the hold's index says where they end.
    fn skip_cut(&self, session: &Uuid, path: &Path, len: u64, scan: &mut Scan) {
        if let Some(index) = self.believed(session, path, len) {
            scan.entries
                .retain(|(_, range)| range.start as u64 >= index.head);
        }
    }

    /// The hold and its index removed.
    fn remove_hold(&self, session: &Uuid) -> Result<(), HoldError> {
        remove(&*self.fs, &self.hold_path(session))?;
        remove(&*self.fs, &self.index_path(session))
    }

    /// `framed`, a record of `kind`, added to the hold `live` describes
    /// (none: it is made), and the index told.
    fn appended(
        &self,
        session: &Uuid,
        live: Option<Live>,
        framed: &[u8],
        kind: Kind,
    ) -> Result<(), HoldError> {
        let path = self.hold_path(session);
        self.append(&path, live.is_none(), framed)?;
        let (mut index, start) = live.map_or_else(
            || (Index::empty_at(MAGIC.len() as u64), MAGIC.len() as u64),
            |live| (live.index, live.len),
        );
        index.push(start, framed, kind);
        self.write_index(session, &index, false);
        Ok(())
    }

    /// The bytes every hold of the home takes but `session`'s.
    fn others_bytes(&self, session: &Uuid) -> Result<u64, HoldError> {
        let own = format!("{session}.held");
        let mut total = 0;
        for entry in self.entries()? {
            let name = entry.to_string_lossy();
            if name.ends_with(".held") && *name != own {
                match self.fs.metadata(&self.dir.join(&entry)) {
                    Ok(meta) => total += meta.len,
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(e) => return Err(io_error(&self.dir.join(&entry), &e)),
                }
            }
        }
        Ok(total)
    }

    /// The names in the holds' directory; none when there is none.
    fn entries(&self) -> Result<Vec<std::ffi::OsString>, HoldError> {
        match self.fs.read_dir(&self.dir) {
            Ok(entries) => Ok(entries.into_iter().map(|e| e.name).collect()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(io_error(&self.dir, &e)),
        }
    }

    /// The bound a record of `framed` bytes would pass if appended to
    /// `session`'s hold of `held` bytes; none when it fits.
    fn past_bound(
        &self,
        session: &Uuid,
        held: usize,
        framed: usize,
    ) -> Result<Option<Bound>, HoldError> {
        let size = held.max(MAGIC.len()) as u64 + framed as u64;
        Ok(if size > self.session_bound {
            Some(Bound::Session(self.session_bound))
        } else if self.others_bytes(session)? + size > self.home_bound {
            Some(Bound::Home(self.home_bound))
        } else {
            None
        })
    }

    /// `framed` added to the end of `path` (`creating`: it is made, its magic
    /// first).
    fn append(&self, path: &Path, creating: bool, framed: &[u8]) -> Result<(), HoldError> {
        if creating {
            let mut bytes = MAGIC.to_vec();
            bytes.extend_from_slice(framed);
            return self.write(path, &bytes);
        }
        let mut file = self
            .fs
            .open(path, Open::Append(Mode::PRIVATE_FILE))
            .map_err(|e| io_error(path, &e))?;
        file.write_all(framed).map_err(|e| io_error(path, &e))?;
        // A held record is answered "kept" only once it is on the disk (O8).
        self.fs
            .sync_file(&file, path)
            .map_err(|e| io_error(path, &e))
    }
}

impl HeldFacts for Spool {
    fn hold(&self, session: &Uuid, fact: HeldFact) -> Result<Held, HoldError> {
        self.private_dir()?;
        let append = self.append_lock(session)?;
        let live = self.live(session)?;
        let held = live.map_or(0, |live| live.size());
        let framed = frame::frame(&HeldEntry::Fact(fact.clone()));
        let Some(bound) = self.past_bound(session, held, framed.len())? else {
            self.appended(session, live, &framed, Kind::Fact)?;
            return Ok(Held::Kept);
        };
        let gap = frame::frame(&HeldEntry::Gap(HeldGap {
            stamp: fact.stamp,
            external_id: fact.external_id,
            held_at: fact.held_at,
            why: GapWhy::Bound.word().to_string(),
            incarnation: fact.incarnation,
        }));
        let room = held.max(MAGIC.len()) as u64 + gap.len() as u64 <= self.longest();
        if room {
            self.appended(session, live, &gap, Kind::Gap)?;
        }
        self.reap_unheld(session, &append, None)?;
        Ok(Held::Full { bound, gap: room })
    }

    fn hold_command(&self, session: &Uuid, command: HeldCommand) -> Result<Held, HoldError> {
        self.private_dir()?;
        let append = self.append_lock(session)?;
        let live = self.live(session)?;
        let held = live.map_or(0, |live| live.size());
        let framed = frame::frame(&HeldEntry::Command(command));
        let Some(bound) = self.past_bound(session, held, framed.len())? else {
            self.appended(session, live, &framed, Kind::Command)?;
            return Ok(Held::Kept);
        };
        // A command is never dropped for a gap: it is refused, whole, and
        // nothing is written.
        self.reap_unheld(session, &append, None)?;
        Ok(Held::Full { bound, gap: false })
    }

    fn count(&self, session: &Uuid) -> Result<u64, HoldError> {
        // Read as it is: no lock, no repair and no mode tightened, so the
        // asker (a status line, which may be of another user's process
        // view) changes nothing and waits for nothing. A torn tail in the
        // middle of an append is the valid prefix.
        let path = self.hold_path(session);
        if let Some(index) = self.believed_whole(session, &path) {
            return Ok(u64::from(index.awaiting));
        }
        let bytes = match self.fs.read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
            Err(e) => return Err(io_error(&path, &e)),
        };
        let mut scan = self.scan(&path, &bytes)?;
        self.skip_cut(session, &path, bytes.len() as u64, &mut scan);
        Ok(scan
            .entries
            .iter()
            .filter(|(entry, _)| !matches!(entry, HeldEntry::Gap(_)))
            .count() as u64)
    }

    fn holds_command(&self, session: &Uuid, prefix: &str) -> Result<bool, HoldError> {
        let path = self.hold_path(session);
        if self
            .believed_whole(session, &path)
            .is_some_and(|index| index.commands == 0)
        {
            return Ok(false);
        }
        let bytes = match self.fs.read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(io_error(&path, &e)),
        };
        let mut scan = self.scan(&path, &bytes)?;
        self.skip_cut(session, &path, bytes.len() as u64, &mut scan);
        Ok(scan.entries.iter().any(
            |(entry, _)| matches!(entry, HeldEntry::Command(command) if command.key.starts_with(prefix)),
        ))
    }

    fn is_empty(&self, session: &Uuid) -> Result<bool, HoldError> {
        self.private_dir()?;
        let append = self.append_lock(session)?;
        let path = self.hold_path(session);
        if let Some(index) = self.believed_whole(session, &path) {
            return Ok(index.entries == 0);
        }
        match self.read(&path)? {
            None => {
                self.reap(session, &append, None)?;
                Ok(true)
            }
            Some(bytes) => {
                let mut scan = self.scan(&path, &bytes)?;
                self.skip_cut(session, &path, bytes.len() as u64, &mut scan);
                Ok(scan.entries.is_empty())
            }
        }
    }

    fn sessions(&self) -> Result<Vec<Uuid>, HoldError> {
        let mut roots: Vec<Uuid> = self
            .entries()?
            .iter()
            .filter_map(|name| {
                let name = name.to_str()?;
                Uuid::parse_str(name.strip_suffix(".held")?).ok()
            })
            .collect();
        roots.sort();
        Ok(roots)
    }

    fn take(&self, session: &Uuid) -> Result<Option<Batch>, HoldError> {
        self.private_dir()?;
        let Some(flush) = self.flush_lock(session)? else {
            return Ok(None);
        };
        let taken = {
            let append = self.append_lock(session)?;
            match self.live(session)? {
                Some(live) => {
                    let path = self.hold_path(session);
                    let head = live.index.head;
                    let snapshot = self.read_at(&path, head, (live.len - head) as usize)?;
                    let scan = frame::scan_frames(&snapshot, self.longest());
                    Some((snapshot, scan, head))
                }
                None => {
                    self.reap(session, &append, Some(&flush))?;
                    None
                }
            }
        };
        let existed = taken.is_some();
        let (snapshot, scan, head) = taken.unwrap_or_else(|| (Vec::new(), no_records(), 0));
        let kinds = scan.entries.iter().map(|(e, _)| kind_of(e)).collect();
        let (entries, frames) = scan.entries.into_iter().unzip();
        Ok(Some(Batch::new(
            entries,
            Box::new(Settling {
                spool: self.clone(),
                session: *session,
                snapshot,
                frames,
                kinds,
                head,
                existed,
                _flush: flush,
            }),
        )))
    }

    fn discard(&self, session: &Uuid) -> Result<u64, HoldError> {
        self.private_dir()?;
        let append = self.append_lock(session)?;
        let path = self.hold_path(session);
        let facts = match self.read(&path)? {
            None => 0,
            Some(bytes) => match frame::scan(&bytes, self.longest()) {
                Ok(mut scan) => {
                    self.skip_cut(session, &path, bytes.len() as u64, &mut scan);
                    count_facts(&scan)
                }
                Err(_) => 0,
            },
        };
        let corrupt = format!("{session}.held.corrupt-");
        for name in self.entries()? {
            let name = name.to_string_lossy();
            if name.starts_with(&corrupt) {
                remove(&*self.fs, &self.dir.join(&*name))?;
            }
        }
        self.remove_hold(session)?;
        self.reap(session, &append, None)?;
        Ok(facts)
    }

    fn survey(&self) -> Result<Vec<HoldSummary>, HoldError> {
        let mut found: BTreeMap<Uuid, HoldSummary> = BTreeMap::new();
        let blank = |root| HoldSummary {
            root,
            session: None,
            facts: 0,
            gaps: 0,
            commands: 0,
            bytes: 0,
            stamps: Vec::new(),
            oldest: None,
            set_aside: 0,
            unreadable: false,
            bad_tail: false,
        };
        for name in self.entries()? {
            let Some(name) = name.to_str() else { continue };
            if let Some((root, _)) = name.split_once(".held.corrupt-") {
                if let Ok(root) = Uuid::parse_str(root) {
                    found.entry(root).or_insert_with(|| blank(root)).set_aside += 1;
                }
                continue;
            }
            let Some(root) = name
                .strip_suffix(".held")
                .and_then(|r| Uuid::parse_str(r).ok())
            else {
                continue;
            };
            let path = self.dir.join(name);
            let bytes = match self.fs.read(&path) {
                Ok(bytes) => bytes,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(io_error(&path, &e)),
            };
            let summary = found.entry(root).or_insert_with(|| blank(root));
            summary.bytes = bytes.len() as u64;
            let Ok(mut scan) = frame::scan(&bytes, self.longest()) else {
                summary.unreadable = true;
                continue;
            };
            self.skip_cut(&root, &path, bytes.len() as u64, &mut scan);
            summary.bad_tail = scan.tail != Tail::Clean;
            for (entry, _) in &scan.entries {
                let at = frame::held_at(entry);
                if at.is_some_and(|at| summary.oldest.is_none_or(|old| earlier(&at, &old))) {
                    summary.oldest = at;
                }
                match entry {
                    HeldEntry::Fact(fact) => {
                        summary.facts += 1;
                        summary.session.get_or_insert_with(|| fact.session.clone());
                        if !summary.stamps.contains(&fact.stamp) {
                            summary.stamps.push(fact.stamp.clone());
                        }
                    }
                    HeldEntry::Gap(_) => summary.gaps += 1,
                    HeldEntry::Command(_) => summary.commands += 1,
                }
            }
            summary.stamps.sort();
        }
        Ok(found.into_values().collect())
    }
}

/// A hold as it is under the append lock: its index, current, and its size.
#[derive(Clone, Copy)]
struct Live {
    index: Index,
    len: u64,
}

impl Live {
    /// The bytes the hold holds that are not cut: what its bounds count.
    fn size(&self) -> usize {
        (self.len - (self.index.head - MAGIC.len() as u64)) as usize
    }
}

/// A taken hold, waiting to be told what to keep; it holds the flush lock.
struct Settling {
    spool: Spool,
    session: Uuid,
    /// The hold's live bytes when taken, from `head`.
    snapshot: Vec<u8>,
    /// Each record's frame in the snapshot.
    frames: Vec<std::ops::Range<usize>>,
    kinds: Vec<Kind>,
    /// Where the snapshot began in the hold file.
    head: u64,
    /// There was a hold to take (an empty one is a hold).
    existed: bool,
    _flush: Locked,
}

impl Settle for Settling {
    fn settle(self: Box<Self>, fates: &[Fate]) -> Result<Settled, HoldError> {
        let spool = &self.spool;
        let append = spool.append_lock(&self.session)?;
        let path = spool.hold_path(&self.session);
        let len = match spool.fs.metadata(&path) {
            Ok(meta) => meta.len,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                spool.reap(&self.session, &append, Some(&self._flush))?;
                return Ok(if self.existed {
                    Settled::Replaced
                } else {
                    Settled::Emptied
                });
            }
            Err(e) => return Err(io_error(&path, &e)),
        };
        spool
            .fs
            .set_permissions(&path, Mode::PRIVATE_FILE)
            .map_err(|e| restrict_error(&path, &e))?;
        if !self.existed || !self.intact(&path, len) {
            return Ok(Settled::Replaced);
        }
        let after = self.head + self.snapshot.len() as u64;
        let kept = fates.iter().filter(|f| **f == Fate::Keep).count();
        let aside: Vec<u8> = self
            .frames
            .iter()
            .zip(fates)
            .filter(|(_, fate)| **fate == Fate::SetAside)
            .flat_map(|(frame, _)| self.snapshot[frame.clone()].iter().copied())
            .collect();
        if !aside.is_empty() {
            spool.set_aside(&self.session, &aside)?;
        }
        if kept == 0 && len == after {
            spool.remove_hold(&self.session)?;
            spool.reap(&self.session, &append, Some(&self._flush))?;
            return Ok(Settled::Emptied);
        }
        if !self.cut_prefix(&path, len, fates)? {
            self.rewrite(&path, after, fates)?;
        }
        Ok(Settled::Cut { kept })
    }
}

impl Settling {
    /// The hold still begins, at `head`, with the records taken: its first
    /// and last frame headers are where the snapshot has them.
    fn intact(&self, path: &Path, len: u64) -> bool {
        if len < self.head + self.snapshot.len() as u64 {
            return false;
        }
        let (Some(first), Some(last)) = (self.frames.first(), self.frames.last()) else {
            return true;
        };
        [first, last].into_iter().all(|frame| {
            self.spool
                .peek(path, self.head + frame.start as u64, HEADER)
                .as_deref()
                == Some(&self.snapshot[frame.start..frame.start + HEADER])
        })
    }

    /// When the fates cut a prefix of the snapshot and keep the rest, the
    /// cut is moving `head` in the index: nothing is rewritten. `false` when
    /// the cut is not a prefix, the index cannot say it, or the dead bytes
    /// before `head` have grown past the live ones (the hold is rewritten,
    /// which reclaims them).
    fn cut_prefix(&self, path: &Path, len: u64, fates: &[Fate]) -> Result<bool, HoldError> {
        let cut = fates
            .iter()
            .position(|f| *f == Fate::Keep)
            .unwrap_or(fates.len());
        if fates.len() != self.frames.len() || fates[cut..].iter().any(|f| *f != Fate::Keep) {
            return Ok(false);
        }
        if cut == 0 {
            return Ok(true);
        }
        let spool = &self.spool;
        let Some(mut index) = spool.believed(&self.session, path, len) else {
            return Ok(false);
        };
        let new_head = self.head + self.frames[cut - 1].end as u64;
        let dead = new_head - MAGIC.len() as u64;
        if index.head != self.head || dead > len - new_head {
            return Ok(false);
        }
        let next = match self.frames.get(cut) {
            Some(frame) => Some(header_of(&self.snapshot[frame.start..])),
            None if new_head < index.end => spool
                .peek(path, new_head, HEADER)
                .and_then(|bytes| bytes.try_into().ok()),
            None => None,
        };
        if next.is_none() && index.entries as usize > cut {
            return Ok(false);
        }
        index.cut(&self.kinds[..cut], new_head, next);
        spool
            .fs
            .write_atomic(
                &spool.index_path(&self.session),
                &index.encode(),
                Perms::Exact(Mode::PRIVATE_FILE),
            )
            .map_err(|e| io_error(&spool.index_path(&self.session), &e))?;
        Ok(true)
    }

    /// The hold rewritten to the records kept, then whatever was appended
    /// after the snapshot (from `after`), and indexed anew. The slow path of
    /// a cut that is no prefix, or that reclaims the cut bytes.
    fn rewrite(&self, path: &Path, after: u64, fates: &[Fate]) -> Result<(), HoldError> {
        let spool = &self.spool;
        let now = spool.read(path)?.unwrap_or_default();
        let mut rewritten = MAGIC.to_vec();
        for (frame, fate) in self.frames.iter().zip(fates) {
            if *fate == Fate::Keep {
                rewritten.extend_from_slice(&self.snapshot[frame.clone()]);
            }
        }
        rewritten.extend_from_slice(&now[after as usize..]);
        remove(&*spool.fs, &spool.index_path(&self.session))?;
        spool.write(path, &rewritten)?;
        if let Ok(scan) = frame::scan(&rewritten, spool.longest()) {
            spool.write_index(&self.session, &index_of(&rewritten, &scan), false);
        }
        Ok(())
    }
}

/// What a record counts as in the index.
fn kind_of(entry: &HeldEntry) -> Kind {
    match entry {
        HeldEntry::Fact(_) => Kind::Fact,
        HeldEntry::Gap(_) => Kind::Gap,
        HeldEntry::Command(_) => Kind::Command,
    }
}

/// The index of `bytes`, a hold whole as `scan` read it.
fn index_of(bytes: &[u8], scan: &Scan) -> Index {
    let floor = MAGIC.len() as u64;
    let mut index = Index::empty_at(floor);
    for (entry, range) in &scan.entries {
        index.push(range.start as u64, &bytes[range.clone()], kind_of(entry));
    }
    index.end = (scan.valid_end as u64).max(floor);
    index
}

/// What a take of no hold reads.
fn no_records() -> Scan {
    Scan {
        entries: Vec::new(),
        valid_end: 0,
        tail: Tail::Clean,
        legacy: false,
    }
}

fn count_facts(scan: &Scan) -> u64 {
    scan.entries
        .iter()
        .filter(|(entry, _)| matches!(entry, HeldEntry::Fact(_)))
        .count() as u64
}

fn earlier(
    a: &daemon_proto::google::protobuf::Timestamp,
    b: &daemon_proto::google::protobuf::Timestamp,
) -> bool {
    (a.seconds, a.nanos) < (b.seconds, b.nanos)
}

/// Whether `entry` names a type `known` does not know: its payload's, the page of its book or the
/// request's type URL.
fn names_unknown(entry: &HeldEntry, known: &dyn Fn(&str) -> bool) -> bool {
    let url = match entry {
        HeldEntry::Fact(fact) => fact
            .decode_book()
            .ok()
            .and_then(|book| book.page)
            .and_then(|page| page.payload)
            .map(|payload| payload.type_url),
        HeldEntry::Command(command) => match &command.body {
            HeldBody::Book(bytes) => angzarr_embedded::v1::CommandBook::decode(bytes.as_slice())
                .ok()
                .and_then(|book| book.page)
                .and_then(|page| page.payload)
                .map(|payload| payload.type_url),
            HeldBody::Request { type_url, .. } => Some(type_url.clone()),
        },
        HeldEntry::Gap(_) => None,
    };
    url.is_some_and(|url| !known(url.rsplit('/').next().unwrap_or(&url)))
}

fn remove(fs: &dyn Fs, path: &Path) -> Result<(), HoldError> {
    match fs.remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(io_error(path, &e)),
        _ => Ok(()),
    }
}

fn io_error(path: &Path, error: &io::Error) -> HoldError {
    HoldError::Io {
        path: path.display().to_string(),
        ext_err_txt: error.to_string(),
    }
}

fn restrict_error(path: &Path, error: &io::Error) -> HoldError {
    HoldError::Restrict {
        path: path.display().to_string(),
        ext_err_txt: error.to_string(),
    }
}

fn lock_error(path: &Path, error: &LockError) -> HoldError {
    HoldError::Lock {
        path: path.display().to_string(),
        ext_err_txt: error.to_string(),
    }
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
