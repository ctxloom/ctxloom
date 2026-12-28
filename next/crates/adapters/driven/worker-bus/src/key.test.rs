use std::sync::atomic::{AtomicU8, Ordering};

use bearer_token::Token;
use test_dir::TestDir;

use super::*;

fn real_fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap())
}

/// An entropy that gives a different key each time it is asked.
fn counting() -> Entropy {
    let n = AtomicU8::new(1);
    Box::new(move || Ok([n.fetch_add(1, Ordering::SeqCst); 32]))
}

/// The first use makes the key, 0600, and every later use reads the same one.
#[test]
fn the_key_is_made_at_first_use_and_read_after() {
    let dir = TestDir::new("worker-bus-key");
    let path = dir.path().join("bus").join("key");
    let keys = KeyFile::with_entropy(real_fs(), &path, counting());
    let first = keys.shared().unwrap();
    assert_eq!(first, Token::from_bytes([1; 32]));
    assert_eq!(keys.shared().unwrap(), first, "read, not made again");
    let other = KeyFile::with_entropy(real_fs(), &path, counting());
    assert_eq!(
        other.shared().unwrap(),
        first,
        "another user of the file reads the same"
    );
    let meta = real_fs().metadata(&path).unwrap();
    assert_eq!(meta.mode.unwrap().bits() & 0o777, 0o600);
}

/// Two that make the key at once agree on one: the loser reads what the winner wrote.
#[test]
fn two_makers_end_with_one_key() {
    let dir = TestDir::new("worker-bus-key");
    let path = dir.path().join("key");
    let a = KeyFile::with_entropy(real_fs(), &path, Box::new(|| Ok([7; 32])));
    let b = KeyFile::with_entropy(real_fs(), &path, Box::new(|| Ok([9; 32])));
    // The race, forced: b looked, found nothing, and a made its key before b's rename.
    let made_by_b_late = b.make_after_look(|| a.shared().unwrap());
    assert_eq!(made_by_b_late.unwrap(), Token::from_bytes([7; 32]));
    assert_eq!(b.shared().unwrap(), Token::from_bytes([7; 32]));
}

/// A key file others can read is refused, and the refusal names the file and the mode and not the key.
#[test]
fn a_key_that_others_can_read_is_refused_without_telling_it() {
    let dir = TestDir::new("worker-bus-key");
    let path = dir.path().join("key");
    let fs = real_fs();
    let text = Token::from_bytes([5; 32]).to_text();
    fs.write_atomic(
        &path,
        text.as_bytes(),
        file_system::Perms::Exact(os::Mode::FILE),
    )
    .unwrap();
    let err = KeyFile::with_entropy(fs, &path, counting())
        .shared()
        .unwrap_err();
    assert_eq!(
        err,
        BusError::KeyExposed {
            path: path.display().to_string(),
            mode: "644".into()
        }
    );
    assert!(!format!("{err} {err:?}").contains(&*text));
}

/// A file that is no key is refused, and neither the error nor the key's Debug holds what was in it.
#[test]
fn a_file_that_is_no_key_is_refused_without_telling_what_it_held() {
    let dir = TestDir::new("worker-bus-key");
    let path = dir.path().join("key");
    let fs = real_fs();
    fs.write_atomic(
        &path,
        b"hunter2-not-a-key",
        file_system::Perms::Exact(os::Mode::PRIVATE_FILE),
    )
    .unwrap();
    let err = KeyFile::with_entropy(fs, &path, counting())
        .shared()
        .unwrap_err();
    assert!(matches!(err, BusError::KeyUnusable { .. }));
    assert!(!format!("{err} {err:?}").contains("hunter2"));
    let token = Token::from_bytes([0xab; 32]);
    assert!(!format!("{token:?}").contains("abab"));
}

/// An entropy that fails is told, with no key made.
#[test]
fn a_failing_entropy_makes_no_key() {
    let dir = TestDir::new("worker-bus-key");
    let path = dir.path().join("key");
    let keys = KeyFile::with_entropy(
        real_fs(),
        &path,
        Box::new(|| Err(std::io::Error::other("no entropy"))),
    );
    assert!(matches!(keys.shared(), Err(BusError::KeyUnusable { .. })));
    assert!(!real_fs().exists(&path).unwrap());
}

/// The real entropy gives different keys.
#[test]
fn the_real_entropy_gives_different_keys() {
    let a = os_entropy(real_fs())().unwrap();
    let b = os_entropy(real_fs())().unwrap();
    assert_ne!(a, b);
}

/// A look at the key makes none: `existing` says there is no key, and the file stays absent.
#[test]
fn looking_for_the_key_makes_none() {
    let fs = real_fs();
    let dir = test_dir::TestDir::new("key-existing");
    let path = dir.path().join("bus").join("key");
    let keys = KeyFile::with_entropy(Arc::clone(&fs), &path, counting());
    assert!(keys.existing().unwrap().is_none());
    assert!(!fs.exists(&path).unwrap());
    let made = keys.shared().unwrap();
    let seen = keys.existing().unwrap().unwrap();
    assert_eq!(seen.to_text().as_str(), made.to_text().as_str());
}
