//! What is read of the conversation that Claude made, in the home of its worker: the file is found by the adapter and read through
//! what the root lends. The refusal of a link is the root's (`Lent::clear`) and is tried there, against this adapter.
#![allow(
    clippy::disallowed_methods,
    reason = "a test makes the files that an agent makes, with the standard library"
)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use engine_ports::{ConversationAt, Conversations, Holding, Lent};
use file_system::Fs;
use test_dir::TestDir;

use super::ClaudeConversations;

const WORKER: &str = "amber-quiet-heron";
const SESSION: &str = "0e0e0e0e-1111-4222-8333-444444444444";
const FOLDER: &str = "/work/tree";

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap())
}

fn id_of(_: &str, message: &str) -> String {
    format!("id-of-{message}")
}

fn no_ids(_: &str) -> Vec<String> {
    Vec::new()
}

fn lent() -> Lent {
    Lent {
        program_id: id_of,
        ids_in: no_ids,
        clear: |_, _, _| true,
    }
}

fn at(home: &Path) -> ConversationAt {
    ConversationAt {
        worker: WORKER.to_owned(),
        home: home.to_path_buf(),
        directory: PathBuf::from(FOLDER),
        conversation: SESSION.to_owned(),
    }
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A conversation holds the message whose id the lender makes.
#[test]
fn a_conversation_holds_the_message_whose_id_the_lender_makes() {
    let dir = TestDir::new("conversation-plain");
    let home = dir.path().join("home");
    let id = id_of(WORKER, "m1");
    write(
        &crate::transcript_file(&home, FOLDER, SESSION).unwrap(),
        &(format!(r#"{{"type":"user","uuid":"{id}","message":{{"role":"user","content":"x"}}}}"#)
            + "\n"),
    );

    let looked = ClaudeConversations::new(fs(), lent()).holds(&at(&home), &["m1".to_owned()]);

    assert_eq!(looked.holding[0], Holding::Holds);
    assert!(ClaudeConversations::new(fs(), lent()).is_there(&at(&home)));
}

/// A conversation that the lent check refuses is not read.
#[test]
fn a_conversation_that_the_lent_check_refuses_is_not_read() {
    let dir = TestDir::new("conversation-refused");
    let home = dir.path().join("home");
    let id = id_of(WORKER, "m1");
    write(
        &crate::transcript_file(&home, FOLDER, SESSION).unwrap(),
        &(format!(r#"{{"type":"user","uuid":"{id}","message":{{"role":"user","content":"x"}}}}"#)
            + "\n"),
    );
    let refusing = Lent {
        clear: |_, _, _| false,
        ..lent()
    };

    let looked = ClaudeConversations::new(fs(), refusing).holds(&at(&home), &["m1".to_owned()]);

    assert_eq!(looked.holding[0], Holding::Lacks);
    assert!(!ClaudeConversations::new(fs(), refusing).is_there(&at(&home)));
}

/// The servers of the worker's last start are in its home: they are told with what the conversation holds, so that a resumed agent that has
/// lost one of them is told. ctxloom's own entry is not a server of the role.
#[test]
fn the_guidance_held_names_the_servers_of_the_last_start_of_the_home_and_not_ctxloom_own() {
    let dir = TestDir::new("conversation-servers");
    let home = dir.path().join("home");
    write(
        &crate::transcript_file(&home, FOLDER, SESSION).unwrap(),
        &(r#"{"type":"attachment","attachment":{"type":"prompt_snapshot","systemPrompt":["p"]}}"#
            .to_owned()
            + "\n"),
    );
    write(
        &home.join(crate::MCP_CONFIG_FILE),
        r#"{"mcpServers":{"search":{"command":"s"},"ctxloom":{"command":"c"}}}"#,
    );
    let held = ClaudeConversations::new(fs(), lent())
        .guidance_held(&at(&home))
        .expect("it can be read");
    assert_eq!(held.prompt, "p");
    assert_eq!(held.servers, ["search"]);
}
