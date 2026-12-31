#![allow(
    clippy::disallowed_methods,
    reason = "a test makes the links that an agent could make, with the standard library"
)]

use std::os::unix::fs::symlink;
use std::path::Path;
use std::sync::Arc;

use file_system::Fs;
use test_dir::TestDir;

use super::*;

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap())
}

#[test]
fn a_way_of_plain_folders_and_a_plain_file_is_clear_and_so_is_one_that_is_not_there() {
    let dir = TestDir::new("links-plain");
    std::fs::create_dir_all(dir.path().join("a/b")).unwrap();
    std::fs::write(dir.path().join("a/b/f"), "x").unwrap();

    assert_eq!(clear(&*fs(), dir.path(), &dir.path().join("a/b/f")), Ok(()));
    assert_eq!(
        clear(&*fs(), dir.path(), &dir.path().join("a/none/f")),
        Ok(())
    );
}

#[test]
fn a_link_in_the_file_or_in_a_folder_on_the_way_is_refused_and_named() {
    let dir = TestDir::new("links-refused");
    let secret = dir.path().join("secret");
    std::fs::write(&secret, "x").unwrap();
    let base = dir.path().join("home");
    std::fs::create_dir_all(base.join("a")).unwrap();
    symlink(&secret, base.join("a/f")).unwrap();
    std::fs::create_dir_all(dir.path().join("elsewhere")).unwrap();
    symlink(dir.path().join("elsewhere"), base.join("b")).unwrap();

    assert_eq!(
        clear(&*fs(), &base, &base.join("a/f")),
        Err(NextError::ConversationLink {
            link: base.join("a/f").display().to_string()
        })
    );
    assert_eq!(
        clear(&*fs(), &base, &base.join("b/c/f")),
        Err(NextError::ConversationLink {
            link: base.join("b").display().to_string()
        })
    );
}

#[test]
fn a_folder_with_a_trailing_separator_is_the_folder_the_program_names() {
    assert_eq!(
        program_directory("/data/trees/brisk-copper-moth/")
            .display()
            .to_string(),
        "/data/trees/brisk-copper-moth"
    );
    assert_eq!(program_directory("/work").display().to_string(), "/work");
}

/// The guidance that a conversation began with is read from its file, which is the agent's: a link is not followed.
#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "a test makes the file and the link that an agent could make, with the standard library"
)]
fn test_the_guidance_of_a_conversation_is_read_from_a_plain_file_and_not_through_a_link() {
    let dir = TestDir::new("program-guidance-link");
    let fs: Arc<dyn Fs> =
        Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).unwrap());
    let program = crate::programs::chosen();
    let (home, folder, session) = (dir.path().join("home"), "/work/tree", "abc-123");
    let file = program.conversation_file(&home, folder, session).unwrap();
    let snapshot = r#"{"type":"attachment","attachment":{"type":"prompt_snapshot","systemPrompt":["guidance"]}}"#;
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, snapshot).unwrap();
    assert_eq!(
        system_prompt_of(program, &*fs, &home, folder, session),
        Some("guidance".to_owned())
    );

    let other = dir.path().join("other");
    std::fs::write(&other, snapshot).unwrap();
    std::fs::remove_file(&file).unwrap();
    symlink(&other, &file).unwrap();
    assert_eq!(
        system_prompt_of(program, &*fs, &home, folder, session),
        None
    );
}
