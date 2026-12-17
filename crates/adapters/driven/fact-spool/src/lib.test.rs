//! The hold on disk (s4-Q14, H1): append and take in order, the cut, the
//! bounds and their gap, a torn tail and corruption, the modes, and each
//! race of the design's §4 FORCED through the locks (a lock the test holds,
//! the append lock's pause seam), never waited for.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::Arc;
use std::thread;

use file_system::{Call, Fs, Open, Recording, Rooted};
use os::Mode;
use run_ports::{
    Bound, Fate, Held, HeldBody, HeldCommand, HeldEntry, HeldFact, HeldFacts, HoldError, Settled,
};
use uuid::Uuid;

use super::frame::{self, Tail, MAGIC};
use super::{Pause, Spool};

fn home() -> PathBuf {
    PathBuf::from(os::host().flavor().from_top("/home/a"))
}

fn spool() -> (Arc<Rooted>, Spool) {
    let fs = Arc::new(Rooted::temp().unwrap());
    let spool = Spool::at_home(fs.clone(), &home());
    (fs, spool)
}

fn root(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn fact(id: &str) -> HeldFact {
    HeldFact {
        offer: None,
        stamp: "v0.2.0-abcdef0".to_string(),
        session: "projects/p/sessions/brisk-copper-moth".to_string(),
        external_id: id.to_string(),
        book: id.as_bytes().repeat(4),
        held_at: None,
        incarnation: 0,
    }
}

fn ids(entries: &[HeldEntry]) -> Vec<String> {
    entries
        .iter()
        .map(|entry| match entry {
            HeldEntry::Fact(fact) => fact.external_id.clone(),
            HeldEntry::Gap(gap) => format!("gap:{}:{}", gap.external_id, gap.why),
            HeldEntry::Command(command) => format!("cmd:{}", command.key),
        })
        .collect()
}

/// What the session's hold holds, in order, taken and let go.
fn held(spool: &Spool, session: &Uuid) -> Vec<String> {
    let batch = spool.take(session).unwrap().expect("no other taker");
    ids(batch.entries())
}

fn hold_all(spool: &Spool, session: &Uuid, names: &[&str]) {
    for name in names {
        assert_eq!(
            spool.hold(session, fact(name)).unwrap(),
            Held::Kept,
            "{name}"
        );
    }
}

/// A hold gives its records back in the order they were held, whole, and a take changes nothing until it is settled.
#[test]
fn a_hold_is_taken_in_the_order_held() {
    let (_fs, spool) = spool();
    let s = root(1);
    hold_all(&spool, &s, &["a", "b", "c"]);
    assert_eq!(held(&spool, &s), ["a", "b", "c"]);
    // A take changes nothing until it is settled.
    assert_eq!(held(&spool, &s), ["a", "b", "c"]);
    let batch = spool.take(&s).unwrap().unwrap();
    assert_eq!(
        batch.entries()[0],
        HeldEntry::Fact(fact("a")),
        "the record whole"
    );
}

/// Each session's hold, append lock and flush lock sit in the home's `held` directory under the session root's id, and the hold starts with the magic.
#[test]
fn a_hold_lives_under_the_homes_held_directory_named_by_its_session_root() {
    let (fs, spool) = spool();
    let s = root(7);
    hold_all(&spool, &s, &["a"]);
    let dir = home().join("held");
    assert_eq!(spool.dir(), dir);
    assert_eq!(spool.hold_path(&s), dir.join(format!("{s}.held")));
    assert_eq!(spool.append_lock_path(&s), dir.join(format!("{s}.lock")));
    assert_eq!(
        spool.flush_lock_path(&s),
        dir.join(format!("{s}.flush.lock"))
    );
    let bytes = fs.read(&spool.hold_path(&s)).unwrap();
    assert!(bytes.starts_with(MAGIC));
}

/// Cutting a delivered prefix keeps the rest, and cutting everything removes the hold file so the session is empty.
#[test]
fn a_cut_removes_the_delivered_prefix_and_a_whole_cut_the_hold() {
    let (fs, spool) = spool();
    let s = root(1);
    hold_all(&spool, &s, &["a", "b", "c"]);
    let batch = spool.take(&s).unwrap().unwrap();
    assert_eq!(batch.cut(2).unwrap(), Settled::Cut { kept: 1 });
    assert_eq!(held(&spool, &s), ["c"]);
    let batch = spool.take(&s).unwrap().unwrap();
    assert_eq!(batch.cut(1).unwrap(), Settled::Emptied);
    assert!(!fs.exists(&spool.hold_path(&s)).unwrap());
    assert!(spool.is_empty(&s).unwrap());
}

/// A settle drops the records that were delivered, wherever they sit, and keeps the others in their original order.
#[test]
fn a_settle_keeps_what_was_not_delivered_in_its_place() {
    let (_fs, spool) = spool();
    let s = root(1);
    hold_all(&spool, &s, &["a", "b", "c", "d"]);
    let batch = spool.take(&s).unwrap().unwrap();
    assert_eq!(
        batch.settle(|i| i == 1 || i == 3).unwrap(),
        Settled::Cut { kept: 2 }
    );
    assert_eq!(held(&spool, &s), ["b", "d"]);
}

/// A record the flusher sets aside is kept as its frames in the next free private `.held.corrupt-<n>` file, never taken again and counted by the survey, while the rest stays held.
#[test]
fn a_record_set_aside_goes_to_the_holds_set_aside_part() {
    let (fs, spool) = spool();
    let s = root(1);
    hold_all(&spool, &s, &["a", "b", "c", "d"]);
    let batch = spool.take(&s).unwrap().unwrap();
    let fates = [Fate::Cut, Fate::SetAside, Fate::Keep, Fate::SetAside];
    assert_eq!(
        batch.settle_fates(|i| fates[i]).unwrap(),
        Settled::Cut { kept: 1 }
    );
    assert_eq!(held(&spool, &s), ["c"]);
    let aside = spool.dir().join(format!("{s}.held.corrupt-1"));
    let bytes = fs.read(&aside).expect("the set-aside part");
    // Its frames as they were, so a person (or doctor) can read them.
    let scan = frame::scan(&[MAGIC, bytes.as_slice()].concat(), u64::MAX).unwrap();
    let entries: Vec<HeldEntry> = scan.entries.into_iter().map(|(e, _)| e).collect();
    assert_eq!(ids(&entries), ["b", "d"]);
    assert!(!fs
        .exists(&spool.dir().join(format!("{s}.held.corrupt-2")))
        .unwrap());
    if let Some(m) = mode(&fs, &aside) {
        assert_eq!(m & 0o777, 0o600, "{m:o}");
    }
    let survey = spool.survey().unwrap();
    assert_eq!(survey[0].set_aside, 1);
    assert_eq!(survey[0].facts, 1);
}

/// Settling with every record cut creates no set-aside file.
#[test]
fn a_settle_that_sets_nothing_aside_makes_no_set_aside_part() {
    let (fs, spool) = spool();
    let s = root(1);
    hold_all(&spool, &s, &["a", "b"]);
    let batch = spool.take(&s).unwrap().unwrap();
    batch.settle_fates(|_| Fate::Cut).unwrap();
    assert!(!names(&fs, spool.dir())
        .iter()
        .any(|n| n.contains("corrupt")));
}

/// A session with no hold file, or one holding only the magic, is empty and takes as an empty batch that settles to emptied.
#[test]
fn an_empty_hold_is_none_or_its_magic_alone() {
    let (fs, spool) = spool();
    let s = root(1);
    assert!(spool.is_empty(&s).unwrap());
    hold_all(&spool, &s, &["a"]);
    assert!(!spool.is_empty(&s).unwrap());
    fs.write_atomic(
        &spool.hold_path(&s),
        MAGIC,
        file_system::Perms::Exact(Mode::PRIVATE_FILE),
    )
    .unwrap();
    assert!(spool.is_empty(&s).unwrap());
    let batch = spool.take(&s).unwrap().unwrap();
    assert!(batch.entries().is_empty());
    assert_eq!(batch.cut(0).unwrap(), Settled::Emptied);
}

/// Taking a session that has no hold at all still succeeds, with no entries and a cut that reports emptied.
#[test]
fn taking_a_session_that_holds_nothing_takes_nothing() {
    let (_fs, spool) = spool();
    let batch = spool.take(&root(9)).unwrap().unwrap();
    assert!(batch.entries().is_empty());
    assert_eq!(batch.cut(0).unwrap(), Settled::Emptied);
}

/// The held sessions are the roots of the hold files, sorted, ignoring stray names and set-aside parts and answering none before the directory exists.
#[test]
fn the_sessions_are_the_holds_roots_sorted() {
    let (fs, spool) = spool();
    assert!(spool.sessions().unwrap().is_empty(), "no directory yet");
    hold_all(&spool, &root(3), &["a"]);
    hold_all(&spool, &root(1), &["a"]);
    fs.open(
        &spool.dir().join("not-a-root.held"),
        Open::Create(Mode::PRIVATE_FILE),
    )
    .unwrap();
    fs.open(
        &spool.dir().join(format!("{}.held.corrupt-1", root(5))),
        Open::Create(Mode::PRIVATE_FILE),
    )
    .unwrap();
    assert_eq!(spool.sessions().unwrap(), [root(1), root(3)]);
}

// --- modes ---------------------------------------------------------------

fn mode(fs: &Rooted, path: &Path) -> Option<u32> {
    fs.metadata(path).unwrap().mode.map(|m| m.bits())
}

/// The held directory is private to the owner (0700) and each hold file is 0600, including after a cut rewrites it.
#[test]
fn the_directory_is_0700_and_each_hold_0600() {
    let (fs, spool) = spool();
    let s = root(1);
    hold_all(&spool, &s, &["a"]);
    if let Some(dir) = mode(&fs, spool.dir()) {
        assert_eq!(dir, 0o700);
        assert_eq!(mode(&fs, &spool.hold_path(&s)), Some(0o600));
        let batch = spool.take(&s).unwrap().unwrap();
        hold_all(&spool, &s, &["b"]);
        batch.cut(1).unwrap();
        assert_eq!(mode(&fs, &spool.hold_path(&s)), Some(0o600), "rewritten");
    }
}

/// Loosened permissions on the directory or a hold are tightened again by the next append or take.
#[test]
fn an_open_hold_is_tightened_at_every_use() {
    let (fs, spool) = spool();
    let s = root(1);
    hold_all(&spool, &s, &["a"]);
    if mode(&fs, spool.dir()).is_none() {
        return; // Windows: the profile's ACL holds them (M8).
    }
    fs.set_permissions(spool.dir(), Mode::DIR).unwrap();
    fs.set_permissions(&spool.hold_path(&s), Mode::FILE)
        .unwrap();
    hold_all(&spool, &s, &["b"]);
    assert_eq!(mode(&fs, spool.dir()), Some(0o700));
    assert_eq!(mode(&fs, &spool.hold_path(&s)), Some(0o600));
    fs.set_permissions(spool.dir(), Mode::DIR).unwrap();
    fs.set_permissions(&spool.hold_path(&s), Mode::FILE)
        .unwrap();
    spool.take(&s).unwrap().unwrap();
    assert_eq!(mode(&fs, spool.dir()), Some(0o700));
    assert_eq!(mode(&fs, &spool.hold_path(&s)), Some(0o600));
}

// --- the bound and its gap -----------------------------------------------

fn framed(id: &str) -> u64 {
    frame::frame(&HeldEntry::Fact(fact(id))).len() as u64
}

/// Once a session's hold reaches its size bound the newest fact is dropped and a gap record naming it is kept, so the loss is visible.
#[test]
fn past_the_sessions_bound_the_newest_is_dropped_and_a_gap_kept() {
    let (_fs, spool) = spool();
    let one = framed("f0");
    let spool = spool.bounded(MAGIC.len() as u64 + 3 * one, u64::MAX);
    let s = root(1);
    hold_all(&spool, &s, &["f0", "f1", "f2"]);
    assert_eq!(
        spool.hold(&s, fact("f3")).unwrap(),
        Held::Full {
            bound: Bound::Session(MAGIC.len() as u64 + 3 * one),
            gap: true
        }
    );
    assert_eq!(held(&spool, &s), ["f0", "f1", "f2", "gap:f3:bound"]);
}

/// A single fact that alone exceeds the bound is never held, and only its gap is recorded.
#[test]
fn a_fact_larger_than_the_bound_is_never_held() {
    let (_fs, spool) = spool();
    let spool = spool.bounded(framed("x"), u64::MAX);
    let s = root(1);
    assert!(matches!(
        spool.hold(&s, fact("a-long-external-id")).unwrap(),
        Held::Full { gap: true, .. }
    ));
    assert_eq!(held(&spool, &s), ["gap:a-long-external-id:bound"]);
}

/// Gap records may exceed the bound by a fixed slack so drops stay recorded, but no further, so the hold stays bounded.
#[test]
fn gaps_pass_the_bound_by_their_slack_and_no_more() {
    let (_fs, spool) = spool();
    let spool = spool.bounded(MAGIC.len() as u64, u64::MAX);
    let s = root(1);
    let mut gaps = 0;
    loop {
        match spool.hold(&s, fact("f")).unwrap() {
            Held::Full { gap: true, .. } => gaps += 1,
            Held::Full { gap: false, .. } => break,
            Held::Kept => panic!("nothing fits"),
        }
        assert!(gaps < 10_000, "the slack bounds the gaps");
    }
    let size = spool.take(&s).unwrap().unwrap().entries().len();
    assert_eq!(size, gaps);
    assert!(gaps > 100, "64 KiB of gaps: {gaps}");
    let bytes: u64 = MAGIC.len() as u64 + gaps as u64 * frame::frame(&gap_entry()).len() as u64;
    assert!(
        bytes <= MAGIC.len() as u64 + run_ports::GAP_SLACK,
        "{bytes}"
    );
}

fn gap_entry() -> HeldEntry {
    HeldEntry::Gap(run_ports::HeldGap {
        stamp: "v0.2.0-abcdef0".to_string(),
        external_id: "f".to_string(),
        held_at: None,
        why: "bound".to_string(),
        incarnation: 0,
    })
}

/// When all holds together reach the home's bound, any session's newest fact is dropped with a gap, while the facts already held stay.
#[test]
fn past_the_homes_bound_every_session_drops_its_newest() {
    let (_fs, spool) = spool();
    let one = framed("f0");
    let file = MAGIC.len() as u64 + one;
    let spool = spool.bounded(u64::MAX / 4, 2 * file);
    hold_all(&spool, &root(1), &["f0"]);
    hold_all(&spool, &root(2), &["f0"]);
    assert_eq!(
        spool.hold(&root(3), fact("f0")).unwrap(),
        Held::Full {
            bound: Bound::Home(2 * file),
            gap: true
        }
    );
    assert_eq!(
        spool.hold(&root(1), fact("f1")).unwrap(),
        Held::Full {
            bound: Bound::Home(2 * file),
            gap: true
        }
    );
    assert_eq!(held(&spool, &root(1)), ["f0", "gap:f1:bound"]);
    assert_eq!(held(&spool, &root(2)), ["f0"]);
    assert_eq!(held(&spool, &root(3)), ["gap:f0:bound"]);
}

/// A new spool uses the standard session and home bounds.
#[test]
fn the_rulings_bounds_are_the_default() {
    let (_fs, spool) = spool();
    assert_eq!(spool.session_bound, run_ports::SESSION_BOUND);
    assert_eq!(spool.home_bound, run_ports::HOME_BOUND);
}

// --- a torn tail and corruption ------------------------------------------

fn append_raw(fs: &Rooted, path: &Path, bytes: &[u8]) {
    use std::io::Write;
    let mut file = fs.open(path, Open::Append(Mode::PRIVATE_FILE)).unwrap();
    file.write_all(bytes).unwrap();
}

fn names(fs: &Rooted, dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs
        .read_dir(dir)
        .unwrap()
        .into_iter()
        .map(|e| e.name.to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// A torn tail left by a crashed append is cut off on take, the whole records are kept, and nothing is set aside since it was never a complete record.
#[test]
fn a_torn_tail_is_cut_and_nothing_set_aside() {
    let (fs, spool) = spool();
    let s = root(1);
    hold_all(&spool, &s, &["a", "b"]);
    let whole = frame::frame(&HeldEntry::Fact(fact("c")));
    append_raw(&fs, &spool.hold_path(&s), &whole[..whole.len() / 2]);
    assert_eq!(held(&spool, &s), ["a", "b"]);
    let bytes = fs.read(&spool.hold_path(&s)).unwrap();
    assert_eq!(
        frame::scan(&bytes, u64::MAX).unwrap().tail,
        Tail::Clean,
        "cut"
    );
    assert!(!names(&fs, spool.dir())
        .iter()
        .any(|n| n.contains("corrupt")));
}

/// An append after a torn tail drops the torn bytes first, so the new record is whole and none is lost.
#[test]
fn an_append_after_a_torn_tail_starts_clean() {
    let (fs, spool) = spool();
    let s = root(1);
    hold_all(&spool, &s, &["a"]);
    append_raw(&fs, &spool.hold_path(&s), &[9, 0, 0]);
    hold_all(&spool, &s, &["b"]);
    assert_eq!(held(&spool, &s), ["a", "b"]);
}

/// A hold file whose creation tore inside the magic counts as empty and accepts new records.
#[test]
fn a_hold_whose_creation_tore_is_empty_and_held_anew() {
    let (fs, spool) = spool();
    let s = root(1);
    fs.create_dir_all(spool.dir(), super::PRIVATE_DIR).unwrap();
    append_raw(&fs, &spool.hold_path(&s), &MAGIC[..3]);
    hold_all(&spool, &s, &["a"]);
    assert_eq!(held(&spool, &s), ["a"]);
}

fn corrupt_after(fs: &Rooted, spool: &Spool, s: &Uuid, good: &[&str]) -> Vec<u8> {
    hold_all(spool, s, good);
    let mut bad = frame::frame(&HeldEntry::Fact(fact("bad")));
    let last = bad.len() - 1;
    bad[last] ^= 0xff;
    bad.extend(frame::frame(&HeldEntry::Fact(fact("after"))));
    append_raw(fs, &spool.hold_path(s), &bad);
    bad
}

/// On corruption the valid prefix is taken and the rest is set aside byte for byte in a private part file; later appends start clean behind the prefix and a second corruption gets its own part.
#[test]
fn a_corrupt_hold_gives_its_valid_prefix_and_sets_the_rest_aside() {
    let (fs, spool) = spool();
    let s = root(1);
    let rest = corrupt_after(&fs, &spool, &s, &["a", "b"]);
    assert_eq!(held(&spool, &s), ["a", "b"]);
    let aside = spool.dir().join(format!("{s}.held.corrupt-1"));
    assert_eq!(fs.read(&aside).unwrap(), rest, "the rest, kept as it was");
    if let Some(bits) = mode(&fs, &aside) {
        assert_eq!(bits, 0o600);
    }
    // Later appends start a clean hold behind the prefix.
    hold_all(&spool, &s, &["c"]);
    assert_eq!(held(&spool, &s), ["a", "b", "c"]);
    // A second corruption is set aside beside the first.
    corrupt_after(&fs, &spool, &s, &[]);
    assert_eq!(held(&spool, &s), ["a", "b", "c"]);
    assert!(fs
        .exists(&spool.dir().join(format!("{s}.held.corrupt-2")))
        .unwrap());
}

/// An append to a corrupt hold first sets the corrupt remainder aside, so the new record never follows bad bytes.
#[test]
fn an_append_to_a_corrupt_hold_sets_the_rest_aside_first() {
    let (fs, spool) = spool();
    let s = root(1);
    corrupt_after(&fs, &spool, &s, &["a"]);
    hold_all(&spool, &s, &["b"]);
    assert_eq!(held(&spool, &s), ["a", "b"]);
    assert!(fs
        .exists(&spool.dir().join(format!("{s}.held.corrupt-1")))
        .unwrap());
}

/// A hold of another format is refused with a format error by append, take and emptiness check, left byte for byte as it was, and nothing is set aside.
#[test]
fn a_hold_of_another_format_is_never_touched() {
    let (fs, spool) = spool();
    let s = root(1);
    fs.create_dir_all(spool.dir(), super::PRIVATE_DIR).unwrap();
    let mut future = MAGIC.to_vec();
    future[7] = 5;
    future.extend_from_slice(b"whatever a later ctxloom writes");
    append_raw(&fs, &spool.hold_path(&s), &future);
    let refused = |e: HoldError| assert!(matches!(e, HoldError::Format { .. }), "{e:?}");
    refused(spool.hold(&s, fact("a")).unwrap_err());
    refused(spool.take(&s).unwrap_err());
    refused(spool.is_empty(&s).unwrap_err());
    assert_eq!(fs.read(&spool.hold_path(&s)).unwrap(), future);
    assert_eq!(
        names(&fs, spool.dir())
            .iter()
            .filter(|n| n.contains("corrupt"))
            .count(),
        0
    );
}

// --- discard and survey ----------------------------------------------------

/// Discarding a session removes its hold and set-aside parts and returns the facts dropped, leaving other sessions' holds and a second discard counting zero.
#[test]
fn a_discard_removes_the_hold_and_its_set_asides_and_counts_its_facts() {
    let (fs, spool) = spool();
    let s = root(1);
    corrupt_after(&fs, &spool, &s, &["a", "b"]);
    spool.take(&s).unwrap().unwrap();
    hold_all(&spool, &s, &["c"]);
    hold_all(&spool, &root(2), &["other"]);
    assert_eq!(spool.discard(&s).unwrap(), 3);
    let left = names(&fs, spool.dir());
    assert!(
        !left
            .iter()
            .any(|n| n.starts_with(&s.to_string()) && n.contains("held")),
        "{left:?}"
    );
    assert_eq!(
        held(&spool, &root(2)),
        ["other"],
        "another session's is kept"
    );
    assert_eq!(spool.discard(&s).unwrap(), 0, "nothing left");
}

/// The survey reports per hold its session, fact and gap counts, distinct stamps, oldest time, size and whether the tail is bad or the file unreadable, without repairing anything.
#[test]
fn a_survey_says_what_each_hold_holds() {
    use daemon_proto::google::protobuf::Timestamp;
    let (fs, spool) = spool();
    // Room for two facts with their times, not for a third.
    let one = framed("f0");
    let spool = spool.bounded(MAGIC.len() as u64 + 2 * one + 20, u64::MAX);
    let s = root(1);
    let at = |seconds| Some(Timestamp { seconds, nanos: 0 });
    for (n, (stamp, seconds)) in [("v0.3.0-abcdef0", 20), ("v0.2.0-abcdef0", 10)]
        .into_iter()
        .enumerate()
    {
        let f = HeldFact {
            stamp: stamp.to_string(),
            held_at: at(seconds),
            ..fact(&format!("f{n}"))
        };
        spool.hold(&s, f).unwrap();
    }
    spool.hold(&s, fact("f2")).unwrap(); // past the bound: a gap
    let other = root(2);
    corrupt_after(
        &fs,
        &spool.clone().bounded(u64::MAX / 4, u64::MAX),
        &other,
        &["a"],
    );
    let survey = spool.survey().unwrap();
    assert_eq!(survey.len(), 2);
    let first = &survey[0];
    assert_eq!(first.root, s);
    assert_eq!(
        first.session.as_deref(),
        Some("projects/p/sessions/brisk-copper-moth")
    );
    assert_eq!((first.facts, first.gaps), (2, 1));
    assert_eq!(first.stamps, ["v0.2.0-abcdef0", "v0.3.0-abcdef0"]);
    assert_eq!(first.oldest, at(10));
    assert_eq!(first.bytes, fs.metadata(&spool.hold_path(&s)).unwrap().len);
    assert!(!first.bad_tail && !first.unreadable && first.set_aside == 0);
    let second = &survey[1];
    assert!(second.bad_tail, "read, not repaired");
    spool.take(&other).unwrap().unwrap();
    let second = spool.survey().unwrap().remove(1);
    assert_eq!(
        (second.facts, second.set_aside, second.bad_tail),
        (1, 1, false)
    );
}

// --- the races, forced -----------------------------------------------------

/// Two appenders racing on separate handles keep every record and each keeps its own order.
#[test]
fn race_two_appenders_keep_every_record_each_in_its_order() {
    let (_fs, spool) = spool();
    let spool = spool.waiting(file_lock::LOCK_WAIT);
    let s = root(1);
    let appender = |name: &'static str| {
        let spool = spool.clone();
        thread::spawn(move || {
            for n in 0..1000 {
                assert_eq!(
                    spool.hold(&s, fact(&format!("{name}{n}"))).unwrap(),
                    Held::Kept
                );
            }
        })
    };
    let (a, b) = (appender("a"), appender("b"));
    a.join().unwrap();
    b.join().unwrap();
    let all = held(&spool, &s);
    assert_eq!(all.len(), 2000);
    for name in ["a", "b"] {
        let mine: Vec<&String> = all.iter().filter(|id| id.starts_with(name)).collect();
        let want: Vec<String> = (0..1000).map(|n| format!("{name}{n}")).collect();
        assert_eq!(mine, want.iter().collect::<Vec<_>>(), "{name}'s order");
    }
}

/// A pause that says, on its first call, that the lock was found held, and
/// then waits to be told to try again.
fn signalling() -> (
    impl Fn(&Path) -> Pause + Send + Sync,
    mpsc::Receiver<()>,
    mpsc::Sender<()>,
) {
    let (blocked_tx, blocked_rx) = mpsc::channel::<()>();
    let (go_tx, go_rx) = mpsc::channel::<()>();
    let go_rx = Arc::new(std::sync::Mutex::new(go_rx));
    let pauses = move |_: &Path| -> Pause {
        let blocked = blocked_tx.clone();
        let go = go_rx.clone();
        Box::new(move || {
            blocked.send(()).ok();
            go.lock().unwrap().recv().ok();
            Ok(())
        })
    };
    (pauses, blocked_rx, go_tx)
}

/// An append that finds the append lock held waits and writes nothing meanwhile, then appends once the lock is released.
#[test]
fn race_an_append_waits_out_a_held_append_lock() {
    let (fs, spool) = spool();
    let s = root(1);
    hold_all(&spool, &s, &["a"]);
    let (pauses, blocked, go) = signalling();
    let spool = spool.pausing(pauses);
    let held_lock = file_lock::lock(&*fs, &spool.append_lock_path(&s), &mut || Ok(())).unwrap();
    let appending = {
        let spool = spool.clone();
        thread::spawn(move || spool.hold(&s, fact("b")))
    };
    blocked.recv().unwrap();
    let before = fs.read(&spool.hold_path(&s)).unwrap();
    assert_eq!(
        frame::scan(&before, u64::MAX).unwrap().entries.len(),
        1,
        "nothing yet"
    );
    drop(held_lock);
    go.send(()).unwrap();
    assert_eq!(appending.join().unwrap().unwrap(), Held::Kept);
    assert_eq!(held(&spool, &s), ["a", "b"]);
}

/// An append whose wait for the lock gives up fails with a lock error and appends nothing; the emptiness check fails the same way.
#[test]
fn race_an_append_that_cannot_have_the_lock_fails_and_appends_nothing() {
    let (fs, spool) = spool();
    let s = root(1);
    hold_all(&spool, &s, &["a"]);
    let spool = spool.pausing(|path| {
        let path = path.display().to_string();
        Box::new(move || {
            Err(file_lock::LockError::Timeout {
                path: path.clone(),
                waited_ms: 1000,
            })
        })
    });
    let _held = file_lock::lock(&*fs, &spool.append_lock_path(&s), &mut || Ok(())).unwrap();
    assert!(matches!(
        spool.hold(&s, fact("b")).unwrap_err(),
        HoldError::Lock { .. }
    ));
    assert!(matches!(
        spool.is_empty(&s).unwrap_err(),
        HoldError::Lock { .. }
    ));
    drop(_held);
    assert_eq!(held(&spool, &s), ["a"]);
}

/// A record appended between a take and its cut is kept after what the cut leaves, and the delivered prefix is not delivered again.
#[test]
fn race_an_append_during_a_flush_is_kept_and_the_prefix_not_redelivered() {
    let (_fs, spool) = spool();
    let s = root(1);
    hold_all(&spool, &s, &["a", "b", "c"]);
    let batch = spool.take(&s).unwrap().unwrap();
    hold_all(&spool, &s, &["d"]);
    assert_eq!(batch.cut(2).unwrap(), Settled::Cut { kept: 1 });
    assert_eq!(held(&spool, &s), ["c", "d"]);
    let batch = spool.take(&s).unwrap().unwrap();
    hold_all(&spool, &s, &["e"]);
    batch.cut(2).unwrap();
    assert_eq!(held(&spool, &s), ["e"]);
}

/// (d) Of several processes taking one hold at once exactly one takes it;
/// every other skips, at once, and changes nothing.
#[test]
fn race_one_taker_takes_a_hold_and_every_other_skips() {
    let (fs, spool) = spool();
    let s = root(1);
    hold_all(&spool, &s, &["a", "b"]);
    let first = spool.take(&s).unwrap().expect("the first taker");
    let others: Vec<_> = (0..4)
        .map(|_| {
            let spool = spool.clone();
            thread::spawn(move || spool.take(&s).unwrap().is_none())
        })
        .collect();
    for other in others {
        assert!(other.join().unwrap(), "skipped");
    }
    let before = fs.read(&spool.index_path(&s)).unwrap();
    assert_eq!(first.cut(1).unwrap(), Settled::Cut { kept: 1 });
    let after = spool.take(&s).unwrap().expect("free once settled");
    assert_eq!(ids(after.entries()), ["b"], "cut once");
    assert_ne!(
        before,
        fs.read(&spool.index_path(&s)).unwrap(),
        "a prefix cut moves the index's head"
    );
}

/// A take that finds the flush lock held by another skips at once rather than waiting.
#[test]
fn race_a_held_flush_lock_is_skipped_not_waited_for() {
    let (fs, spool) = spool();
    let s = root(1);
    hold_all(&spool, &s, &["a"]);
    let other = file_lock::lock(&*fs, &spool.flush_lock_path(&s), &mut || Ok(())).unwrap();
    let spool = spool.pausing(|_| Box::new(|| panic!("the flush lock is never waited for")));
    assert!(spool.take(&s).unwrap().is_none());
    drop(other);
    assert_eq!(held(&spool, &s), ["a"]);
}

/// A flusher that crashes after delivering and before cutting leaves the hold whole, so the next taker redelivers the same records (duplicates by external id) and cuts them once.
#[test]
fn race_a_crash_between_delivering_and_cutting_leaves_the_prefix() {
    let (_fs, spool) = spool();
    let s = root(1);
    hold_all(&spool, &s, &["a", "b"]);
    let crashed = spool.take(&s).unwrap().unwrap();
    let delivered = ids(crashed.entries());
    drop(crashed);
    let again = spool
        .take(&s)
        .unwrap()
        .expect("the lock went with the crash");
    assert_eq!(ids(again.entries()), delivered);
    assert_eq!(again.cut(2).unwrap(), Settled::Emptied);
    assert!(spool.is_empty(&s).unwrap());
}

/// A cut after a discard finds a different hold (or none) and leaves it untouched, reporting replaced.
#[test]
fn race_a_discard_during_a_flush_leaves_the_new_hold_alone() {
    let (_fs, spool) = spool();
    let s = root(1);
    hold_all(&spool, &s, &["a", "b"]);
    let batch = spool.take(&s).unwrap().unwrap();
    assert_eq!(spool.discard(&s).unwrap(), 2);
    hold_all(&spool, &s, &["c"]);
    assert_eq!(batch.cut(2).unwrap(), Settled::Replaced);
    assert_eq!(held(&spool, &s), ["c"]);
    // And with nothing held anew, the cut finds nothing to cut.
    let batch = spool.take(&s).unwrap().unwrap();
    spool.discard(&s).unwrap();
    assert_eq!(batch.cut(1).unwrap(), Settled::Replaced);
    assert!(spool.is_empty(&s).unwrap());
}

/// Appenders racing discards on real locks leave a hold that is whole, never torn or corrupt.
#[test]
fn race_appenders_and_discards_leave_a_whole_hold() {
    let (fs, spool) = spool();
    let spool = spool.waiting(file_lock::LOCK_WAIT);
    let s = root(1);
    let appenders: Vec<_> = (0..2)
        .map(|t| {
            let spool = spool.clone();
            thread::spawn(move || {
                for n in 0..300 {
                    spool.hold(&s, fact(&format!("t{t}-{n}"))).unwrap();
                }
            })
        })
        .collect();
    for _ in 0..50 {
        spool.discard(&s).unwrap();
    }
    for appender in appenders {
        appender.join().unwrap();
    }
    if let Ok(bytes) = fs.read(&spool.hold_path(&s)) {
        assert_eq!(frame::scan(&bytes, u64::MAX).unwrap().tail, Tail::Clean);
    }
    assert!(!names(&fs, spool.dir())
        .iter()
        .any(|n| n.contains("corrupt")));
}

// --- what the file system answers ------------------------------------------

/// The operations [`Faulty`] can be told to fail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Read,
    Open,
    Metadata,
    ReadDir,
    Remove,
}

/// A file system that answers `kind` for an operation on a path whose file
/// name is the one named, and is the temporary one otherwise: the errors a
/// real tree gives (a hold reaped between the listing and the look, one
/// nobody may read) at the one place a test names.
#[derive(Debug)]
struct Faulty {
    inner: Arc<Rooted>,
    faults: Vec<(Op, String, std::io::ErrorKind)>,
}

impl Faulty {
    fn fault(&self, op: Op, path: &Path) -> std::io::Result<()> {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
        match self
            .faults
            .iter()
            .find(|(o, n, _)| *o == op && Some(n) == name.as_ref())
        {
            Some((_, _, kind)) => Err(std::io::Error::new(*kind, "injected")),
            None => Ok(()),
        }
    }
}

impl Fs for Faulty {
    fn cwd(&self) -> Result<&Path, file_system::CwdError> {
        self.inner.cwd()
    }
    fn os(&self) -> &dyn os::Os {
        self.inner.os()
    }
    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        self.fault(Op::Read, path)?;
        self.inner.read(path)
    }
    fn read_to_string(&self, path: &Path) -> std::io::Result<String> {
        self.fault(Op::Read, path)?;
        self.inner.read_to_string(path)
    }
    fn write_atomic(
        &self,
        path: &Path,
        bytes: &[u8],
        perms: file_system::Perms,
    ) -> std::io::Result<()> {
        self.inner.write_atomic(path, bytes, perms)
    }
    fn open(&self, path: &Path, how: Open) -> std::io::Result<std::fs::File> {
        self.fault(Op::Open, path)?;
        self.inner.open(path, how)
    }
    fn create_dir_all(&self, path: &Path, mode: Mode) -> std::io::Result<()> {
        self.inner.create_dir_all(path, mode)
    }
    fn remove_file(&self, path: &Path) -> std::io::Result<()> {
        self.fault(Op::Remove, path)?;
        self.inner.remove_file(path)
    }
    fn remove_dir(&self, path: &Path) -> std::io::Result<()> {
        self.inner.remove_dir(path)
    }
    fn remove_dir_all(&self, path: &Path) -> std::io::Result<()> {
        self.inner.remove_dir_all(path)
    }
    fn rename(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        self.inner.rename(from, to)
    }
    fn set_permissions(&self, path: &Path, mode: Mode) -> std::io::Result<()> {
        self.inner.set_permissions(path, mode)
    }
    fn read_dir(&self, path: &Path) -> std::io::Result<Vec<file_system::Entry>> {
        self.fault(Op::ReadDir, path)?;
        self.inner.read_dir(path)
    }
    fn metadata(&self, path: &Path) -> std::io::Result<file_system::Meta> {
        self.fault(Op::Metadata, path)?;
        self.inner.metadata(path)
    }
    fn symlink_metadata(&self, path: &Path) -> std::io::Result<file_system::Meta> {
        self.inner.symlink_metadata(path)
    }
    fn exists(&self, path: &Path) -> std::io::Result<bool> {
        self.inner.exists(path)
    }
    fn canonicalize(&self, path: &Path) -> std::io::Result<PathBuf> {
        self.inner.canonicalize(path)
    }
    fn symlink_dir(&self, target: &Path, link: &Path) -> std::io::Result<()> {
        self.inner.symlink_dir(target, link)
    }
    fn read_link(&self, link: &Path) -> std::io::Result<PathBuf> {
        self.inner.read_link(link)
    }
    fn make_temp_dir(&self, parent: &Path, prefix: &str) -> std::io::Result<PathBuf> {
        self.inner.make_temp_dir(parent, prefix)
    }
    fn real_path(&self, path: &Path) -> std::io::Result<PathBuf> {
        self.inner.real_path(path)
    }
    fn same_file(&self, file: &std::fs::File, path: &Path) -> std::io::Result<bool> {
        self.inner.same_file(file, path)
    }
}

/// `spool`'s holds as they are on disk, seen through a file system that
/// answers each of `faults`.
fn faulty(fs: &Arc<Rooted>, faults: &[(Op, String, std::io::ErrorKind)]) -> Spool {
    let faulty = Arc::new(Faulty {
        inner: Arc::clone(fs),
        faults: faults.to_vec(),
    });
    Spool::at_home(faulty, &home())
}

const DENIED: std::io::ErrorKind = std::io::ErrorKind::PermissionDenied;
const GONE: std::io::ErrorKind = std::io::ErrorKind::NotFound;

fn is_io(result: Result<impl std::fmt::Debug, HoldError>) {
    match result {
        Err(HoldError::Io { ext_err_txt, .. }) => assert_eq!(ext_err_txt, "injected"),
        other => panic!("not the injected error: {other:?}"),
    }
}

fn hold_name(s: &Uuid) -> String {
    format!("{s}.held")
}

/// A hold that cannot be read or opened is an I/O error and is never mistaken for "no hold", so facts are not silently lost.
#[test]
fn a_hold_that_cannot_be_read_fails_and_is_never_taken_for_none() {
    let (fs, spool) = spool();
    let s = root(1);
    hold_all(&spool, &s, &["a"]);
    // The hold is read whole, or opened to read from an offset: neither may
    // be taken for "no hold".
    let faulty = faulty(
        &fs,
        &[
            (Op::Read, hold_name(&s), DENIED),
            (Op::Open, hold_name(&s), DENIED),
        ],
    );
    is_io(faulty.is_empty(&s));
    is_io(faulty.take(&s).map(|b| b.map(|b| b.entries().len())));
}

/// A directory that cannot be listed makes listing sessions and the survey fail instead of reporting none.
#[test]
fn a_holds_directory_that_cannot_be_listed_fails_and_lists_no_sessions() {
    let (fs, spool) = spool();
    hold_all(&spool, &root(1), &["a"]);
    let faulty = faulty(&fs, &[(Op::ReadDir, "held".to_string(), DENIED)]);
    is_io(faulty.sessions());
    is_io(faulty.survey().map(|s| s.len()));
}

/// If the set-aside part cannot be created the repair fails and no later part is taken in its place.
#[test]
fn a_set_aside_part_that_cannot_be_made_fails_the_repair() {
    let (fs, spool) = spool();
    let s = root(1);
    corrupt_after(&fs, &spool, &s, &["a"]);
    let faulty = faulty(&fs, &[(Op::Open, format!("{s}.held.corrupt-1"), DENIED)]);
    is_io(faulty.take(&s).map(|b| b.map(|b| b.entries().len())));
    assert!(
        !names(&fs, spool.dir())
            .iter()
            .any(|n| n.contains("corrupt")),
        "no later part is taken in its place"
    );
}

/// An append fails with an I/O error when another session's hold cannot be measured for the home bound.
#[test]
fn another_hold_that_cannot_be_measured_fails_an_append() {
    let (fs, spool) = spool();
    let (s, other) = (root(1), root(2));
    hold_all(&spool, &other, &["o"]);
    let faulty = faulty(&fs, &[(Op::Metadata, hold_name(&other), DENIED)]);
    is_io(faulty.hold(&s, fact("a")));
}

/// Another hold that disappears between listing and measuring counts as zero bytes and the append still succeeds.
#[test]
fn another_hold_gone_between_the_listing_and_the_look_takes_no_bytes() {
    let (fs, spool) = spool();
    let (s, other) = (root(1), root(2));
    hold_all(&spool, &other, &["o"]);
    let faulty = faulty(&fs, &[(Op::Metadata, hold_name(&other), GONE)]);
    assert_eq!(faulty.hold(&s, fact("a")).unwrap(), Held::Kept);
}

/// The home bound counts only other sessions' hold files, never the session's own hold, its locks or set-aside parts.
#[test]
fn the_homes_bound_counts_other_holds_alone() {
    let (fs, spool) = spool();
    let s = root(1);
    let file = MAGIC.len() as u64 + framed("f0") + framed("f1");
    let spool = spool.bounded(u64::MAX / 4, file);
    fs.create_dir_all(spool.dir(), super::PRIVATE_DIR).unwrap();
    fs.write_atomic(
        &spool.dir().join(format!("{}.held.corrupt-1", root(2))),
        &[0; 4096],
        file_system::Perms::Exact(Mode::PRIVATE_FILE),
    )
    .unwrap();
    hold_all(&spool, &s, &["f0", "f1"]);
    assert_eq!(held(&spool, &s), ["f0", "f1"]);
}

/// A hold that cannot be read fails the survey rather than being omitted.
#[test]
fn a_hold_that_cannot_be_surveyed_fails_the_survey() {
    let (fs, spool) = spool();
    let s = root(1);
    hold_all(&spool, &s, &["a"]);
    let faulty = faulty(&fs, &[(Op::Read, hold_name(&s), DENIED)]);
    is_io(faulty.survey().map(|s| s.len()));
}

/// A hold removed between the listing and the survey is left out of the survey without an error.
#[test]
fn a_hold_gone_between_the_listing_and_the_survey_is_passed_over() {
    let (fs, spool) = spool();
    let (s, other) = (root(1), root(2));
    hold_all(&spool, &s, &["a"]);
    hold_all(&spool, &other, &["o"]);
    let faulty = faulty(&fs, &[(Op::Read, hold_name(&s), GONE)]);
    let survey = faulty.survey().unwrap();
    assert_eq!(survey.iter().map(|h| h.root).collect::<Vec<_>>(), [other]);
}

/// A discard that cannot remove the hold file fails with an I/O error and leaves the hold intact.
#[test]
fn a_hold_that_cannot_be_removed_fails_its_discard() {
    let (fs, spool) = spool();
    let s = root(1);
    hold_all(&spool, &s, &["a"]);
    let faulty = faulty(&fs, &[(Op::Remove, hold_name(&s), DENIED)]);
    is_io(faulty.discard(&s));
    assert_eq!(held(&spool, &s), ["a"]);
}

/// A hold whose creation tore before its magic was whole is repaired on take to the magic alone, an empty hold and never an empty file.
#[test]
fn a_hold_whose_creation_tore_is_repaired_to_its_magic() {
    let (fs, spool) = spool();
    let s = root(1);
    fs.create_dir_all(spool.dir(), super::PRIVATE_DIR).unwrap();
    append_raw(&fs, &spool.hold_path(&s), &MAGIC[..3]);
    assert!(spool.take(&s).unwrap().unwrap().entries().is_empty());
    assert_eq!(fs.read(&spool.hold_path(&s)).unwrap(), MAGIC);
}

/// A time is earlier than another only when strictly before it, with nanoseconds breaking a tie of seconds.
#[test]
fn earlier_is_strictly_before() {
    use daemon_proto::google::protobuf::Timestamp;
    let at = |seconds, nanos| Timestamp { seconds, nanos };
    assert!(!super::earlier(&at(10, 5), &at(10, 5)), "the same time");
    assert!(super::earlier(&at(10, 4), &at(10, 5)));
    assert!(super::earlier(&at(9, 9), &at(10, 0)));
    assert!(!super::earlier(&at(10, 6), &at(10, 5)));
    assert!(!super::earlier(&at(11, 0), &at(10, 9)));
}

/// The survey's oldest time is the earliest hold time in the file whatever order the records were held in.
#[test]
fn a_surveys_oldest_is_the_earliest_whatever_the_order() {
    use daemon_proto::google::protobuf::Timestamp;
    let (_fs, spool) = spool();
    let s = root(1);
    for (id, seconds) in [("a", 10), ("b", 30), ("c", 20)] {
        let f = HeldFact {
            held_at: Some(Timestamp { seconds, nanos: 0 }),
            ..fact(id)
        };
        spool.hold(&s, f).unwrap();
    }
    let survey = spool.survey().unwrap();
    assert_eq!(
        survey[0].oldest,
        Some(Timestamp {
            seconds: 10,
            nanos: 0
        })
    );
}

/// A spool's debug output names only its directory, never its file system, bounds or pauses.
#[test]
fn a_spools_debug_names_its_directory_alone() {
    let (_fs, spool) = spool();
    let spool = spool.bounded(1234, 5678);
    let shown = format!("{spool:?}");
    assert_eq!(shown, format!("Spool {{ dir: {:?}, .. }}", spool.dir()));
}

/// The directory's files, the session roots' locks among them.
fn locks(fs: &Rooted, spool: &Spool) -> Vec<String> {
    if !fs.exists(spool.dir()).unwrap() {
        return Vec::new();
    }
    names(fs, spool.dir())
        .into_iter()
        .filter(|name| name.ends_with(".lock"))
        .collect()
}

/// Once a hold is fully flushed and removed, its lock files are removed too, while a live hold keeps its append lock and a take holds both.
#[test]
fn a_hold_fully_flushed_leaves_no_lock_files() {
    let (fs, spool) = spool();
    let s = root(1);
    hold_all(&spool, &s, &["a", "b"]);
    assert_eq!(locks(&fs, &spool), [format!("{s}.lock")], "a live hold");
    let batch = spool.take(&s).unwrap().unwrap();
    assert_eq!(locks(&fs, &spool).len(), 2, "a take holds both");
    assert_eq!(batch.cut(2).unwrap(), Settled::Emptied);
    assert!(!fs.exists(&spool.hold_path(&s)).unwrap());
    assert_eq!(locks(&fs, &spool), Vec::<String>::new());
}

/// Asking after, taking or discarding a root that holds nothing creates no lock files.
#[test]
fn a_root_that_holds_nothing_leaves_no_lock_files() {
    let (fs, spool) = spool();
    let s = root(1);
    assert!(spool.is_empty(&s).unwrap());
    assert_eq!(locks(&fs, &spool), Vec::<String>::new());
    let batch = spool.take(&s).unwrap().unwrap();
    assert!(batch.entries().is_empty());
    assert_eq!(batch.cut(0).unwrap(), Settled::Emptied);
    assert_eq!(locks(&fs, &spool), Vec::<String>::new());
    assert_eq!(spool.discard(&s).unwrap(), 0);
    assert_eq!(locks(&fs, &spool), Vec::<String>::new());
    hold_all(&spool, &s, &["a"]);
    assert_eq!(spool.discard(&s).unwrap(), 1);
    assert_eq!(locks(&fs, &spool), Vec::<String>::new());
}

/// Removing one session's hold reaps only that session's locks and leaves other sessions' alone.
#[test]
fn another_roots_locks_are_left_alone() {
    let (fs, spool) = spool();
    hold_all(&spool, &root(1), &["a"]);
    hold_all(&spool, &root(2), &["b"]);
    assert_eq!(spool.discard(&root(1)).unwrap(), 1);
    assert_eq!(locks(&fs, &spool), [format!("{}.lock", root(2))]);
}

/// A discard cannot reap a flush lock a flusher holds, and the flusher's settle reaps it when done.
#[test]
fn a_flush_lock_held_by_another_is_not_reaped_by_a_discard() {
    let (fs, spool) = spool();
    let s = root(1);
    hold_all(&spool, &s, &["a"]);
    let batch = spool.take(&s).unwrap().unwrap();
    spool.discard(&s).unwrap();
    assert_eq!(locks(&fs, &spool), [format!("{s}.flush.lock")]);
    assert_eq!(batch.cut(1).unwrap(), Settled::Replaced);
    assert_eq!(locks(&fs, &spool), Vec::<String>::new());
}

/// A lock granted on a file that was unlinked meanwhile is retaken on the file now at the path, so two holders never share a lock that no longer names the same file.
#[test]
fn a_lock_granted_on_an_unlinked_file_is_taken_again() {
    let (fs, spool) = spool();
    let s = root(1);
    hold_all(&spool, &s, &["a"]);
    let path = spool.append_lock_path(&s);
    let reaper = Arc::new(std::sync::Mutex::new(Some(
        file_lock::lock(&*fs, &path, &mut || Ok(())).unwrap(),
    )));
    let pauses = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let spool = spool.pausing({
        let (fs, reaper, pauses) = (fs.clone(), reaper.clone(), pauses.clone());
        move |path| {
            let (fs, reaper, pauses, path) = (
                fs.clone(),
                reaper.clone(),
                pauses.clone(),
                path.to_path_buf(),
            );
            Box::new(move || {
                pauses.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let held = reaper.lock().unwrap().take().expect("paused once");
                fs.remove_file(&path).unwrap();
                drop(held);
                Ok(())
            })
        }
    });
    assert_eq!(spool.hold(&s, fact("b")).unwrap(), Held::Kept);
    assert_eq!(pauses.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert!(
        fs.exists(&path).unwrap(),
        "the lock was taken anew, on a file made at the path"
    );
    assert_eq!(held(&spool, &s), ["a", "b"]);
}

/// O8: a held fact is durable before `hold` answers. After the append to an
/// existing hold, the file's handle is synced under the hold's own path (the
/// first append goes through `write_atomic`, which syncs by itself).
#[test]
fn an_append_to_an_existing_hold_is_synced_before_it_is_answered() {
    let rooted = Arc::new(Rooted::temp().unwrap());
    let recording = Arc::new(Recording::over(rooted));
    let spool = Spool::at_home(recording.clone(), &home());
    let s = root(1);
    assert_eq!(spool.hold(&s, fact("a")).unwrap(), Held::Kept);
    let before = recording.calls().len();
    assert_eq!(spool.hold(&s, fact("b")).unwrap(), Held::Kept);
    let path = spool.hold_path(&s);
    let calls = recording.calls()[before..].to_vec();
    let created = calls.iter().position(|c| *c == Call::Create(path.clone()));
    let synced = calls
        .iter()
        .position(|c| *c == Call::SyncFile(path.clone()));
    assert!(
        matches!((created, synced), (Some(c), Some(s)) if c < s),
        "a sync of the hold follows its append: {calls:?}"
    );
}

/// A gap is appended like a fact, so it is synced like one.
#[test]
fn a_gap_appended_past_the_bound_is_synced_before_it_is_answered() {
    let rooted = Arc::new(Rooted::temp().unwrap());
    let recording = Arc::new(Recording::over(rooted));
    let spool = Spool::at_home(recording.clone(), &home());
    let s = root(1);
    spool.hold(&s, fact("a")).unwrap();
    let size = frame::frame(&HeldEntry::Fact(fact("a"))).len() as u64 + MAGIC.len() as u64;
    let bounded = spool.bounded(size + 10, u64::MAX);
    let before = recording.calls().len();
    let answer = bounded.hold(&s, fact("b")).unwrap();
    assert!(
        matches!(answer, Held::Full { gap: true, .. }),
        "the gap fits the slack: {answer:?}"
    );
    let path = bounded.hold_path(&s);
    assert!(
        recording.calls()[before..].contains(&Call::SyncFile(path)),
        "the gap's append is synced"
    );
}

fn command(key: &str) -> HeldCommand {
    HeldCommand {
        offer: None,
        stamp: "v0.2.0-abcdef0".to_string(),
        session: "projects/p/sessions/brisk-copper-moth".to_string(),
        key: key.to_string(),
        held_at: None,
        body: HeldBody::Request {
            type_url: "type.googleapis.com/ctxloom.v1.SendMessageRequest".to_string(),
            value: key.as_bytes().to_vec(),
        },
    }
}

/// Commands and facts share one hold and one order, so whichever was held first is delivered first.
#[test]
fn a_command_is_held_among_the_facts_in_the_order_held() {
    let (_fs, spool) = spool();
    let s = root(1);
    spool.hold(&s, fact("a")).unwrap();
    assert_eq!(spool.hold_command(&s, command("m1")).unwrap(), Held::Kept);
    spool.hold(&s, fact("b")).unwrap();
    assert_eq!(held(&spool, &s), ["a", "cmd:m1", "b"]);
}

/// Whether a command is still waiting is found by its key's prefix in that session's hold only, and facts or other sessions do not match.
#[test]
fn a_held_command_is_found_by_its_keys_prefix_in_its_own_session_alone() {
    let (_fs, spool) = spool();
    let (s, other) = (root(1), root(2));
    assert!(!spool.holds_command(&s, "deliver:a:").unwrap(), "no hold");
    spool.hold(&s, fact("a")).unwrap();
    assert!(!spool.holds_command(&s, "deliver:a:").unwrap(), "a fact");
    spool.hold_command(&s, command("deliver:a::m1")).unwrap();
    assert!(spool.holds_command(&s, "deliver:a:").unwrap());
    assert!(
        !spool.holds_command(&s, "deliver:b:").unwrap(),
        "another key"
    );
    assert!(
        !spool.holds_command(&other, "deliver:a:").unwrap(),
        "another session"
    );
}

/// A command is never dropped for a gap: past the bound it is refused as full with no gap and nothing is written, so the caller can say so at once.
#[test]
fn a_command_past_the_bound_is_refused_and_nothing_is_written() {
    let (fs, spool) = spool();
    let s = root(1);
    spool.hold(&s, fact("a")).unwrap();
    let size = fs.metadata(&spool.hold_path(&s)).unwrap().len;
    let bounded = spool.bounded(size + 8, u64::MAX);
    let answer = bounded.hold_command(&s, command("m1")).unwrap();
    assert!(
        matches!(answer, Held::Full { gap: false, .. }),
        "refused, no gap: {answer:?}"
    );
    assert_eq!(fs.metadata(&bounded.hold_path(&s)).unwrap().len, size);
    assert_eq!(held(&bounded, &s), ["a"]);
}

/// The survey counts commands separately from facts.
#[test]
fn a_survey_counts_the_commands_a_hold_holds() {
    let (_fs, spool) = spool();
    let s = root(1);
    spool.hold(&s, fact("a")).unwrap();
    spool.hold_command(&s, command("m1")).unwrap();
    spool.hold_command(&s, command("m2")).unwrap();
    let summary = spool.survey().unwrap();
    assert_eq!((summary[0].facts, summary[0].commands), (1, 2));
}

/// A command append is synced to disk before the call answers, like a fact append, so a crash cannot lose an answered command.
#[test]
fn a_command_appended_to_an_existing_hold_is_synced_before_it_is_answered() {
    let rooted = Arc::new(Rooted::temp().unwrap());
    let recording = Arc::new(Recording::over(rooted));
    let spool = Spool::at_home(recording.clone(), &home());
    let s = root(1);
    spool.hold(&s, fact("a")).unwrap();
    let before = recording.calls().len();
    spool.hold_command(&s, command("m1")).unwrap();
    assert!(
        recording.calls()[before..].contains(&Call::SyncFile(spool.hold_path(&s))),
        "the command's append is synced"
    );
}

const V1_FILE: &[u8] = include_bytes!("../fixtures/held-v1.held");

fn put_v1_hold(fs: &Rooted, spool: &Spool, session: &Uuid) {
    fs.create_dir_all(spool.dir(), super::PRIVATE_DIR).unwrap();
    append_raw(fs, &spool.hold_path(session), V1_FILE);
}

fn magic_of(fs: &Rooted, spool: &Spool, session: &Uuid) -> Vec<u8> {
    fs.read(&spool.hold_path(session)).unwrap()[..8].to_vec()
}

/// A version 1 hold is taken in order through the revision-0 upcaster and what its settle leaves is rewritten in the current format with nothing lost.
#[test]
fn a_ctxheld_v1_file_reads_as_revision_zero_and_is_rewritten_current_at_settle() {
    let (fs, spool) = spool();
    let s = root(1);
    put_v1_hold(&fs, &spool, &s);
    assert_eq!(magic_of(&fs, &spool, &s), b"CTXHELD\x01", "a v1 file");
    let batch = spool.take(&s).unwrap().expect("no other taker");
    assert_eq!(
        ids(batch.entries()),
        ["hook:prompt:old-1", "gap:hook:prompt:old-2:bound"]
    );
    assert_eq!(batch.settle(|_| true).unwrap(), Settled::Cut { kept: 2 });
    assert_eq!(
        magic_of(&fs, &spool, &s),
        b"CTXHELD\x04",
        "rewritten to the current format"
    );
    assert_eq!(
        held(&spool, &s),
        ["hook:prompt:old-1", "gap:hook:prompt:old-2:bound"],
        "nothing lost in the rewrite"
    );
}

/// A command is never appended behind an old magic that cannot read commands, so the file is made current first and the old records are kept.
#[test]
fn a_command_appended_to_a_ctxheld_v1_file_makes_it_current() {
    let (fs, spool) = spool();
    let s = root(1);
    put_v1_hold(&fs, &spool, &s);
    assert_eq!(spool.hold_command(&s, command("m1")).unwrap(), Held::Kept);
    assert_eq!(magic_of(&fs, &spool, &s), b"CTXHELD\x04");
    assert_eq!(
        held(&spool, &s),
        ["hook:prompt:old-1", "gap:hook:prompt:old-2:bound", "cmd:m1"]
    );
}

/// A fact appended to a version 1 hold makes it current and keeps the older records first in order.
#[test]
fn a_fact_appended_to_a_ctxheld_v1_file_keeps_the_order_and_makes_it_current() {
    let (fs, spool) = spool();
    let s = root(1);
    put_v1_hold(&fs, &spool, &s);
    spool.hold(&s, fact("new")).unwrap();
    assert_eq!(magic_of(&fs, &spool, &s), b"CTXHELD\x04");
    assert_eq!(
        held(&spool, &s),
        ["hook:prompt:old-1", "gap:hook:prompt:old-2:bound", "new"]
    );
}

/// Reading a version 1 hold only for emptiness or a survey does not rewrite it.
#[test]
fn reading_a_ctxheld_v1_file_without_writing_leaves_it_as_it_was() {
    let (fs, spool) = spool();
    let s = root(1);
    put_v1_hold(&fs, &spool, &s);
    assert!(!spool.is_empty(&s).unwrap());
    assert_eq!(spool.survey().unwrap()[0].facts, 1);
    assert_eq!(fs.read(&spool.hold_path(&s)).unwrap(), V1_FILE);
}

/// The count is the facts and commands held, ignoring gaps, zero when nothing is held, and reading it changes nothing on disk.
#[test]
fn a_count_is_the_facts_and_commands_held_and_changes_nothing() {
    let (fs, spool) = spool();
    let s = root(1);
    assert_eq!(spool.count(&s).unwrap(), 0, "no hold");
    spool.hold(&s, fact("a")).unwrap();
    spool.hold_command(&s, command("m1")).unwrap();
    let bounded = spool.clone().bounded(1, u64::MAX);
    assert!(matches!(
        bounded.hold(&s, fact("dropped")).unwrap(),
        Held::Full { .. }
    ));
    let before = fs.read(&spool.hold_path(&s)).unwrap();
    assert_eq!(spool.count(&s).unwrap(), 2, "one fact and one command");
    assert_eq!(fs.read(&spool.hold_path(&s)).unwrap(), before);
    assert_eq!(spool.count(&root(2)).unwrap(), 0, "another session's hold");
}

/// Counting works while another process holds the flush lock, because the status line never waits.
#[test]
fn a_count_waits_for_no_lock() {
    let (fs, spool) = spool();
    let s = root(1);
    spool.hold(&s, fact("a")).unwrap();
    let _flushing = spool.take(&s).unwrap().expect("no other taker");
    let _ = &fs;
    assert_eq!(spool.count(&s).unwrap(), 1);
}

/// Counting a hold of an unknown format is a format error, never zero.
#[test]
fn a_count_of_a_hold_of_another_format_is_a_format_error() {
    let (fs, spool) = spool();
    let s = root(1);
    fs.create_dir_all(spool.dir(), super::PRIVATE_DIR).unwrap();
    let mut future = MAGIC.to_vec();
    future[7] = 5;
    append_raw(&fs, &spool.hold_path(&s), &future);
    assert!(matches!(
        spool.count(&s).unwrap_err(),
        HoldError::Format { .. }
    ));
}

// --- H5: appends do not read the hold whole --------------------------------

/// A file system that counts the bytes `read` hands back, so a test can say
/// how much of a hold a call read.
#[derive(Debug)]
struct Counting {
    inner: Arc<Rooted>,
    read: std::sync::atomic::AtomicU64,
}

impl Counting {
    fn over(inner: &Arc<Rooted>) -> Arc<Counting> {
        Arc::new(Counting {
            inner: Arc::clone(inner),
            read: std::sync::atomic::AtomicU64::new(0),
        })
    }

    /// The bytes read since the last call.
    fn take_read(&self) -> u64 {
        self.read.swap(0, std::sync::atomic::Ordering::SeqCst)
    }
}

impl Fs for Counting {
    fn cwd(&self) -> Result<&Path, file_system::CwdError> {
        self.inner.cwd()
    }
    fn os(&self) -> &dyn os::Os {
        self.inner.os()
    }
    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        let bytes = self.inner.read(path)?;
        self.read
            .fetch_add(bytes.len() as u64, std::sync::atomic::Ordering::SeqCst);
        Ok(bytes)
    }
    fn read_to_string(&self, path: &Path) -> std::io::Result<String> {
        let text = self.inner.read_to_string(path)?;
        self.read
            .fetch_add(text.len() as u64, std::sync::atomic::Ordering::SeqCst);
        Ok(text)
    }
    fn write_atomic(
        &self,
        path: &Path,
        bytes: &[u8],
        perms: file_system::Perms,
    ) -> std::io::Result<()> {
        self.inner.write_atomic(path, bytes, perms)
    }
    fn open(&self, path: &Path, how: Open) -> std::io::Result<std::fs::File> {
        self.inner.open(path, how)
    }
    fn create_dir_all(&self, path: &Path, mode: Mode) -> std::io::Result<()> {
        self.inner.create_dir_all(path, mode)
    }
    fn remove_file(&self, path: &Path) -> std::io::Result<()> {
        self.inner.remove_file(path)
    }
    fn remove_dir(&self, path: &Path) -> std::io::Result<()> {
        self.inner.remove_dir(path)
    }
    fn remove_dir_all(&self, path: &Path) -> std::io::Result<()> {
        self.inner.remove_dir_all(path)
    }
    fn rename(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        self.inner.rename(from, to)
    }
    fn set_permissions(&self, path: &Path, mode: Mode) -> std::io::Result<()> {
        self.inner.set_permissions(path, mode)
    }
    fn read_dir(&self, path: &Path) -> std::io::Result<Vec<file_system::Entry>> {
        self.inner.read_dir(path)
    }
    fn metadata(&self, path: &Path) -> std::io::Result<file_system::Meta> {
        self.inner.metadata(path)
    }
    fn symlink_metadata(&self, path: &Path) -> std::io::Result<file_system::Meta> {
        self.inner.symlink_metadata(path)
    }
    fn exists(&self, path: &Path) -> std::io::Result<bool> {
        self.inner.exists(path)
    }
    fn canonicalize(&self, path: &Path) -> std::io::Result<PathBuf> {
        self.inner.canonicalize(path)
    }
    fn symlink_dir(&self, target: &Path, link: &Path) -> std::io::Result<()> {
        self.inner.symlink_dir(target, link)
    }
    fn read_link(&self, link: &Path) -> std::io::Result<PathBuf> {
        self.inner.read_link(link)
    }
    fn make_temp_dir(&self, parent: &Path, prefix: &str) -> std::io::Result<PathBuf> {
        self.inner.make_temp_dir(parent, prefix)
    }
    fn real_path(&self, path: &Path) -> std::io::Result<PathBuf> {
        self.inner.real_path(path)
    }
    fn same_file(&self, file: &std::fs::File, path: &Path) -> std::io::Result<bool> {
        self.inner.same_file(file, path)
    }
}

/// The most bytes a call that should cost O(1) may read through `Fs::read`:
/// the small index beside a hold, not the hold.
const CONSTANT_READ: u64 = 512;

/// A hold of `n` records, over a counting file system.
fn counted_hold(n: usize) -> (Arc<Rooted>, Arc<Counting>, Spool, Uuid) {
    let rooted = Arc::new(Rooted::temp().unwrap());
    let counting = Counting::over(&rooted);
    let spool = Spool::at_home(counting.clone(), &home());
    let s = root(1);
    for i in 0..n {
        assert_eq!(spool.hold(&s, fact(&format!("r{i}"))).unwrap(), Held::Kept);
    }
    counting.take_read();
    (rooted, counting, spool, s)
}

/// H5: appending one record to a hold reads O(1) bytes, whatever the hold's
/// size: a hold of 20 and one of 400 records read the same few bytes.
#[test]
fn appending_one_record_to_a_hold_reads_a_constant_number_of_bytes() {
    for n in [20, 400] {
        let (_fs, counting, spool, s) = counted_hold(n);
        assert_eq!(spool.hold(&s, fact("new")).unwrap(), Held::Kept);
        let read = counting.take_read();
        assert!(
            read <= CONSTANT_READ,
            "an append to a hold of {n} records read {read} bytes"
        );
    }
}

/// H5: the statusline's count and the emptiness check read O(1) bytes of a
/// hold of many records, and still say how many it holds.
#[test]
fn counting_and_the_emptiness_check_read_a_constant_number_of_bytes() {
    let (_fs, counting, spool, s) = counted_hold(400);
    assert_eq!(spool.count(&s).unwrap(), 400);
    assert!(counting.take_read() <= CONSTANT_READ, "count");
    assert!(!spool.is_empty(&s).unwrap());
    assert!(counting.take_read() <= CONSTANT_READ, "is_empty");
    assert!(!spool.holds_command(&s, "msg:").unwrap());
    assert!(counting.take_read() <= CONSTANT_READ, "holds_command");
}

/// H5: a settle that cuts a delivered prefix does not rewrite the hold: the
/// hold file is never written atomically again, and the rest is taken in
/// order.
#[test]
fn a_settle_that_cuts_a_prefix_does_not_rewrite_the_hold() {
    let rooted = Arc::new(Rooted::temp().unwrap());
    let recording = Arc::new(Recording::over(rooted));
    let spool = Spool::at_home(recording.clone(), &home());
    let s = root(1);
    let names: Vec<String> = (0..40).map(|i| format!("r{i:02}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    hold_all(&spool, &s, &names);
    let before = recording.calls().len();
    let batch = spool.take(&s).unwrap().unwrap();
    assert_eq!(batch.cut(10).unwrap(), Settled::Cut { kept: 30 });
    let path = spool.hold_path(&s);
    let rewrites = recording.calls()[before..]
        .iter()
        .filter(|c| **c == Call::WriteAtomic(path.clone()))
        .count();
    assert_eq!(rewrites, 0, "a prefix cut is an offset, not a rewrite");
    assert_eq!(held(&spool, &s), names[10..]);
    assert_eq!(spool.count(&s).unwrap(), 30);
}

/// H5: a hold written before the index existed (frames only, no sidecar) is
/// still read whole, appended to, counted and settled, and gains an index.
#[test]
fn a_hold_with_no_index_is_read_appended_to_and_settled() {
    let (fs, spool) = spool();
    let s = root(1);
    fs.create_dir_all(spool.dir(), super::PRIVATE_DIR).unwrap();
    let mut bytes = MAGIC.to_vec();
    for id in ["a", "b", "c"] {
        bytes.extend(frame::frame(&HeldEntry::Fact(fact(id))));
    }
    fs.write_atomic(
        &spool.hold_path(&s),
        &bytes,
        file_system::Perms::Exact(Mode::PRIVATE_FILE),
    )
    .unwrap();
    assert_eq!(spool.count(&s).unwrap(), 3);
    hold_all(&spool, &s, &["d"]);
    let batch = spool.take(&s).unwrap().unwrap();
    assert_eq!(ids(batch.entries()), ["a", "b", "c", "d"]);
    assert_eq!(batch.cut(2).unwrap(), Settled::Cut { kept: 2 });
    assert_eq!(held(&spool, &s), ["c", "d"]);
}

/// H5: a record appended by a process that does not know the index (the file
/// grew past what the index covers) is found, counted and taken in order.
#[test]
fn a_record_appended_behind_the_indexs_back_is_found() {
    let (fs, spool) = spool();
    let s = root(1);
    hold_all(&spool, &s, &["a", "b"]);
    let raw = frame::frame(&HeldEntry::Fact(fact("c")));
    append_raw(&fs, &spool.hold_path(&s), &raw);
    assert_eq!(spool.count(&s).unwrap(), 3);
    hold_all(&spool, &s, &["d"]);
    assert_eq!(held(&spool, &s), ["a", "b", "c", "d"]);
}

/// H5: a torn append past the index is cut by the next append, and nothing
/// is set aside.
#[test]
fn a_torn_tail_past_the_index_is_cut_by_the_next_append() {
    let (fs, spool) = spool();
    let s = root(1);
    hold_all(&spool, &s, &["a", "b"]);
    let whole = frame::frame(&HeldEntry::Fact(fact("c")));
    append_raw(&fs, &spool.hold_path(&s), &whole[..whole.len() - 3]);
    hold_all(&spool, &s, &["d"]);
    assert_eq!(held(&spool, &s), ["a", "b", "d"]);
    assert_eq!(spool.count(&s).unwrap(), 3);
    assert!(!names(&fs, spool.dir())
        .iter()
        .any(|n| n.contains("corrupt")));
}

/// H5: a hold replaced behind a stale index (another binary's rewrite) is
/// read as it is now, not as the index remembers it.
#[test]
fn a_hold_rewritten_behind_a_stale_index_is_read_as_it_is() {
    let (fs, spool) = spool();
    let s = root(1);
    hold_all(&spool, &s, &["a", "b", "c"]);
    let mut bytes = MAGIC.to_vec();
    for id in ["x", "y"] {
        bytes.extend(frame::frame(&HeldEntry::Fact(fact(id))));
    }
    fs.write_atomic(
        &spool.hold_path(&s),
        &bytes,
        file_system::Perms::Exact(Mode::PRIVATE_FILE),
    )
    .unwrap();
    assert_eq!(spool.count(&s).unwrap(), 2);
    hold_all(&spool, &s, &["z"]);
    assert_eq!(held(&spool, &s), ["x", "y", "z"]);
}

/// H5: records cut off the front are reclaimed: after many cuts the hold
/// file does not keep every record ever held.
#[test]
fn a_hold_cut_again_and_again_does_not_grow_without_bound() {
    let (fs, spool) = spool();
    let s = root(1);
    for round in 0..50 {
        hold_all(&spool, &s, &[&format!("a{round}"), &format!("b{round}")]);
        let batch = spool.take(&s).unwrap().unwrap();
        let all_but_one = batch.entries().len() - 1;
        batch.cut(all_but_one).unwrap();
    }
    let size = fs.read(&spool.hold_path(&s)).unwrap().len() as u64;
    assert!(size < 10 * framed("a0"), "the hold file is {size} bytes");
    assert_eq!(spool.count(&s).unwrap(), 1);
}

/// A fact held with a real `ReferenceBook` whose page carries a payload of `type_url`.
fn fact_of_type(id: &str, type_url: &str) -> HeldFact {
    use angzarr_embedded::v1::{FactPage, ReferenceBook};
    let book = ReferenceBook {
        cover: None,
        page: Some(FactPage {
            payload: Some(angzarr_embedded::Any {
                type_url: type_url.to_string(),
                value: Vec::new().into(),
            }),
            ..Default::default()
        }),
    };
    HeldFact::of_book(
        "v0.2.0-abcdef0",
        "projects/p/sessions/brisk-copper-moth",
        id,
        &book,
        None,
    )
}

/// A command held as a coordinator `CommandBook` whose page carries a payload of `type_url`.
fn command_of_type(key: &str, type_url: &str) -> HeldCommand {
    use angzarr_embedded::v1::{CommandBook, CommandPage};
    let book = CommandBook {
        cover: None,
        page: Some(CommandPage {
            payload: Some(angzarr_embedded::Any {
                type_url: type_url.to_string(),
                value: Vec::new().into(),
            }),
            ..Default::default()
        }),
    };
    HeldCommand::of_book(
        "v0.2.0-abcdef0",
        "projects/p/sessions/brisk-copper-moth",
        key,
        &book,
        None,
    )
}

/// The type names this build knows, for the sweep of the holds that name others.
fn known(name: &str) -> bool {
    matches!(
        name,
        "ctxloom.runs.v1.RecordPromptSubmitted" | "ctxloom.v1.SendMessageRequest"
    )
}

const UNKNOWN_TYPE: &str = "type.googleapis.com/ctxloom.runs.v1.Gone";
const KNOWN_TYPE: &str = "type.googleapis.com/ctxloom.runs.v1.RecordPromptSubmitted";

/// A hold that names a type this build does not know is moved aside whole, as the bytes it was, to `<root>.held.unknown-<stamp>`; never read or delivered again, never deleted, and its locks and index are reaped. The holds that name known types stay held.
#[test]
fn a_hold_naming_an_unknown_type_is_moved_aside_whole() {
    let (fs, spool) = spool();
    let (old, current) = (root(1), root(2));
    spool.hold(&old, fact_of_type("a", UNKNOWN_TYPE)).unwrap();
    spool.hold(&current, fact_of_type("b", KNOWN_TYPE)).unwrap();
    let before = fs.read(&spool.hold_path(&old)).unwrap();
    let moved = spool.set_aside_unknown(&known, "T0").unwrap();
    assert_eq!((moved.files, moved.records), (1, 1));
    let aside = spool.dir().join(format!("{old}.held.unknown-T0"));
    assert_eq!(moved.moved, std::slice::from_ref(&aside));
    assert_eq!(fs.read(&aside).unwrap(), before, "the bytes as they were");
    assert!(!fs.exists(&spool.hold_path(&old)).unwrap());
    assert!(!fs.exists(&spool.index_path(&old)).unwrap());
    assert!(!fs.exists(&spool.append_lock_path(&old)).unwrap());
    assert_eq!(spool.sessions().unwrap(), [current]);
    assert_eq!(held(&spool, &current), ["b"], "a known hold is untouched");
}

/// A hold with one record of an unknown type among known ones is moved whole: the file is the unit set aside, so nothing of it is delivered half-understood.
#[test]
fn a_hold_with_one_unknown_record_among_known_ones_is_moved_whole() {
    let (fs, spool) = spool();
    let s = root(1);
    spool.hold(&s, fact_of_type("a", KNOWN_TYPE)).unwrap();
    spool.hold(&s, fact_of_type("b", UNKNOWN_TYPE)).unwrap();
    spool.hold(&s, fact_of_type("c", KNOWN_TYPE)).unwrap();
    let moved = spool.set_aside_unknown(&known, "T0").unwrap();
    assert_eq!((moved.files, moved.records), (1, 3));
    assert!(fs
        .exists(&spool.dir().join(format!("{s}.held.unknown-T0")))
        .unwrap());
    assert_eq!(spool.sessions().unwrap(), Vec::<Uuid>::new());
}

/// A held command is judged by its payload's type, a book's page or a request's type URL, as a fact is.
#[test]
fn a_held_command_naming_an_unknown_type_sets_its_hold_aside() {
    let (_fs, spool) = spool();
    let (book, request, fine) = (root(1), root(2), root(3));
    spool
        .hold_command(&book, command_of_type("k1", UNKNOWN_TYPE))
        .unwrap();
    let mut gone = command("k2");
    gone.body = HeldBody::Request {
        type_url: "type.googleapis.com/ctxloom.v1.RemovedRequest".to_string(),
        value: Vec::new(),
    };
    spool.hold_command(&request, gone).unwrap();
    spool.hold_command(&fine, command("k3")).unwrap();
    let moved = spool.set_aside_unknown(&known, "T0").unwrap();
    assert_eq!((moved.files, moved.records), (2, 2));
    assert_eq!(spool.sessions().unwrap(), [fine]);
}

/// A hold that holds only gaps, or records whose books do not decode, names no type: it stays, as the flush's own judgement of it stands.
#[test]
fn a_hold_naming_no_type_stays() {
    let (_fs, spool) = spool();
    let (opaque, gaps) = (root(1), root(2));
    spool.hold(&opaque, fact("a")).unwrap();
    let small = spool.clone().bounded(10, 1 << 20);
    small.hold(&gaps, fact("b")).unwrap();
    let moved = spool.set_aside_unknown(&known, "T0").unwrap();
    assert_eq!((moved.files, moved.records), (0, 0));
    assert_eq!(spool.sessions().unwrap(), [opaque, gaps]);
}

/// A hold another process is taking is left for the next sweep, and a sweep with nothing to move moves nothing, so a second changes nothing.
#[test]
fn a_hold_being_taken_is_left_and_a_second_sweep_moves_nothing() {
    let (fs, spool) = spool();
    let s = root(1);
    spool.hold(&s, fact_of_type("a", UNKNOWN_TYPE)).unwrap();
    let taken = spool.take(&s).unwrap().unwrap();
    let skipped = spool.set_aside_unknown(&known, "T0").unwrap();
    assert_eq!((skipped.files, skipped.records), (0, 0));
    drop(taken);
    let moved = spool.set_aside_unknown(&known, "T0").unwrap();
    assert_eq!(moved.files, 1);
    let again = spool.set_aside_unknown(&known, "T0").unwrap();
    assert_eq!(again.files, 0);
    assert!(fs
        .exists(&spool.dir().join(format!("{s}.held.unknown-T0")))
        .unwrap());
}

/// A name already taken is never written over: the set-aside takes the next free one, and the file already there is as it was.
#[test]
fn a_set_aside_never_writes_over_a_file() {
    let (fs, spool) = spool();
    let s = root(1);
    let taken = spool.dir().join(format!("{s}.held.unknown-T0"));
    spool.hold(&s, fact_of_type("a", UNKNOWN_TYPE)).unwrap();
    fs.write_atomic(
        &taken,
        b"mine",
        file_system::Perms::Exact(Mode::PRIVATE_FILE),
    )
    .unwrap();
    let moved = spool.set_aside_unknown(&known, "T0").unwrap();
    assert_eq!(moved.files, 1);
    assert_eq!(fs.read(&taken).unwrap(), b"mine");
    assert_eq!(
        moved.moved,
        [spool.dir().join(format!("{s}.held.unknown-T0-1"))]
    );
}
