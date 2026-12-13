//! The tree's write lock (`Operations::hold`): an OS `flock` taken on the tree's
//! `state/locks/write.lock` and held for a whole write, so writers on one tree
//! take turns, and the kernel frees it the instant its holder dies.

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use ctxloom_ports::{Operated, Operation, Operations, Put, WRITE_LOCK};
use file_system::{Fs, Rooted};
use os::Mode;

use super::TreeOperations;

const TREE: &str = "/proj/.ctxloom";

fn setup() -> (Arc<Rooted>, String) {
    let fs = Arc::new(Rooted::temp().expect("a temporary root"));
    let tree = os::host().flavor().from_top(TREE);
    fs.create_dir_all(std::path::Path::new(&tree), Mode::from_bits(0o755))
        .unwrap();
    (fs, tree)
}

/// The tree's lock file on the real disk, which a process other than this
/// one can lock.
fn lock_file(fs: &Rooted) -> PathBuf {
    fs.root().join("proj/.ctxloom").join(WRITE_LOCK)
}

/// Another process that holds the tree's write lock, until it is killed: a
/// shell that takes the `flock`, says so, and becomes `sleep` still holding
/// the descriptor, so killing it is a writer dying with the lock held.
fn dying_holder(fs: &Rooted) -> Child {
    let file = lock_file(fs);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let mut child = Command::new("sh")
        .arg("-c")
        .arg(r#"exec 9>"$1"; flock -x 9; echo held; exec sleep 600"#)
        .arg("sh")
        .arg(&file)
        .stdout(Stdio::piped())
        .spawn()
        .expect("sh and flock(1) are on the PATH");
    let mut said = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut said)
        .unwrap();
    assert_eq!(said.trim(), "held", "the holder holds the lock");
    child
}

/// A writer that dies holding the tree's lock does not block the next
/// writer: the next one waits only while the holder lives, and goes on the
/// moment it is killed, with no wait for any bound.
#[test]
fn test_a_writer_killed_holding_the_tree_lock_does_not_block_the_next_writer() {
    let (fs, tree) = setup();
    let mut holder = dying_holder(&fs);
    let ops = Arc::new(TreeOperations::new(fs.clone()));
    let (told, heard) = mpsc::channel();
    let waiter = {
        let (ops, tree) = (Arc::clone(&ops), tree.clone());
        std::thread::spawn(move || {
            let held = ops.hold(&tree).map(drop);
            told.send((Instant::now(), held.is_ok())).unwrap();
        })
    };
    assert!(
        heard.recv_timeout(Duration::from_millis(400)).is_err(),
        "a live holder keeps the tree: the next writer waits"
    );
    let killed = Instant::now();
    holder.kill().unwrap();
    holder.wait().unwrap();
    let (at, held) = heard
        .recv_timeout(Duration::from_secs(5))
        .expect("the next writer goes on once the holder is dead");
    assert!(held, "and takes the lock");
    assert!(
        at.duration_since(killed) < Duration::from_secs(2),
        "at once, not after a bound"
    );
    waiter.join().unwrap();
}

/// Two writers in ONE process (two open file descriptions, as two requests
/// of one daemon are) take the tree in turn, and both of their changes land.
/// An `fcntl` lock, which belongs to the process, would let both in.
#[test]
fn test_two_writers_in_one_process_take_the_tree_in_turn_and_both_apply() {
    let (fs, tree) = setup();
    let inside = Arc::new(AtomicUsize::new(0));
    let most = Arc::new(AtomicUsize::new(0));
    let writers: Vec<_> = ["a.yaml", "b.yaml"]
        .into_iter()
        .map(|file| {
            let ops = TreeOperations::new(fs.clone());
            let (tree, inside, most) = (tree.clone(), Arc::clone(&inside), Arc::clone(&most));
            std::thread::spawn(move || {
                let _held = ops.hold(&tree).expect("the tree is taken in turn");
                let now = inside.fetch_add(1, Ordering::SeqCst) + 1;
                most.fetch_max(now, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(150));
                let operated = ops
                    .operate(
                        &tree,
                        "01a1ecdd-5f31-75fa-8782-789facb7078e",
                        &Operation::Replace {
                            put: Put::file(file, file),
                            base_oid: String::new(),
                            new_oid: super::content_id(file.as_bytes()),
                        },
                        &|_| {},
                    )
                    .unwrap();
                assert!(matches!(operated, Operated::Done), "{operated:?}");
                inside.fetch_sub(1, Ordering::SeqCst);
            })
        })
        .collect();
    for writer in writers {
        writer.join().unwrap();
    }
    assert_eq!(
        most.load(Ordering::SeqCst),
        1,
        "one writer in the tree at a time"
    );
    for file in ["a.yaml", "b.yaml"] {
        let bytes = fs.read(&std::path::Path::new(&tree).join(file)).unwrap();
        assert_eq!(bytes, file.as_bytes(), "{file} landed: no lost update");
    }
}
