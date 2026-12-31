//! What is read of the files that an agent made: its conversation, in the home of its worker. A link in the file or in a folder on the
//! way to it is not followed: the read is refused and says which link, and the same read where nothing is a link succeeds.
#![allow(
    clippy::disallowed_methods,
    reason = "a test makes the links that an agent could make, with the standard library"
)]

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use engine_ports::{ConversationAt, Holding};
use file_system::Fs;
use test_dir::TestDir;
use worker_ports::{MessageId, WorkerName};

use crate::programs::{chosen, lent};

const WORKER: &str = "amber-quiet-heron";
const SESSION: &str = "0e0e0e0e-1111-4222-8333-444444444444";
const FOLDER: &str = "/work/tree";

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap())
}

fn at(home: &Path) -> ConversationAt {
    ConversationAt {
        worker: WORKER.to_owned(),
        home: home.to_path_buf(),
        directory: PathBuf::from(FOLDER),
        conversation: SESSION.to_owned(),
    }
}

/// The line that says the conversation holds the message `m1`.
fn line() -> String {
    let id = worker_runner::program_id(&WorkerName::from(WORKER), &MessageId::from("m1"));
    format!(r#"{{"type":"user","uuid":"{id}","message":{{"role":"user","content":"x"}}}}"#) + "\n"
}

/// Where the program keeps the conversation under `home`.
fn file_of(home: &Path) -> PathBuf {
    engine_claude::transcript_file(home, FOLDER, SESSION).unwrap()
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn holds(home: &Path) -> Holding {
    chosen()
        .conversations(fs(), lent())
        .holds(&at(home), &["m1".to_owned()])
        .holding[0]
}

#[test]
fn a_conversation_that_is_a_plain_file_is_read() {
    let dir = TestDir::new("conversation-plain");
    let home = dir.path().join("home");
    write(&file_of(&home), &line());

    assert_eq!(holds(&home), Holding::Holds);
    assert!(chosen().conversation_is_there(fs(), lent(), &at(&home)));
}

#[test]
fn a_conversation_that_is_a_link_to_another_file_is_not_followed() {
    let dir = TestDir::new("conversation-file-link");
    let home = dir.path().join("home");
    let secret = dir.path().join("secret");
    write(&secret, &line());
    std::fs::create_dir_all(file_of(&home).parent().unwrap()).unwrap();
    symlink(&secret, file_of(&home)).unwrap();

    assert_eq!(holds(&home), Holding::Lacks, "what the link names was read");
    assert!(!chosen().conversation_is_there(fs(), lent(), &at(&home)));
}

#[test]
fn a_link_in_a_folder_on_the_way_to_the_conversation_is_not_followed() {
    let dir = TestDir::new("conversation-folder-link");
    let home = dir.path().join("home");
    let elsewhere = dir.path().join("elsewhere");
    let file = file_of(&home);
    // `home/.claude/projects` is a link to a folder that holds the same conversation under the same names.
    let projects = home.join(engine_claude::TRANSCRIPTS_DIR);
    let below = file.strip_prefix(&projects).unwrap().to_path_buf();
    write(&elsewhere.join(&below), &line());
    std::fs::create_dir_all(projects.parent().unwrap()).unwrap();
    symlink(&elsewhere, &projects).unwrap();

    assert_eq!(holds(&home), Holding::Lacks, "what the link names was read");
    assert!(!chosen().conversation_is_there(fs(), lent(), &at(&home)));
}
