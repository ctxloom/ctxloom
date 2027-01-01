use super::*;
use words_v2::domain::{Ending, Kind, Launch, Opening, Place, StartWhy, Waits};

fn made(run: &str) -> StartMade {
    let launch = Launch {
        run: run.into(),
        why: StartWhy::First,
        conversation: String::new(),
        request: "check the tests".into(),
        guidance: vec![],
        commands: vec![],
        skills: vec![],
        hooks: vec![],
        denied: vec![],
        servers: vec![],
        program: String::new(),
        model: String::new(),
        effort: String::new(),
        permissions: String::new(),
        resumes_cut_turn: false,
        program_titles: false,
        model_for_titles: false,
        place: Place::default(),
        waits: Waits::default(),
        missing: vec![],
        ways: vec![],
        titled: false,
        trusted: false,
        library_home: String::new(),
        leave_out: vec![],
        project_gave: vec![],
        opening: Opening {
            name: String::new(),
            worker: String::new(),
            kind: Kind::OneOff,
            role: String::new(),
            orchestrator: String::new(),
            orchestrator_in_container: false,
            project: String::new(),
            directory: String::new(),
            own_directory: false,
            branch: String::new(),
        },
    };
    StartMade {
        launch,
        until: angzarr_embedded::Timestamp::UNIX_EPOCH,
        again: false,
    }
}

#[test]
fn a_start_that_was_made_begins_its_run_with_the_whole_launch_and_no_message() {
    let (root, command) = begin(&made("brisk-copper-moth.1.1"));
    assert_eq!(root, RunRoot::of(crate::run_root("brisk-copper-moth.1.1")));
    assert_eq!(
        command.launch.request, "check the tests",
        "of a one-off request, its text"
    );
    assert_eq!(command.took_over, TookOver::default());
}

#[test]
fn a_clear_asks_the_run_to_end_as_cleared_and_a_clear_with_no_run_asks_nothing() {
    let (root, command) = clear(&ClearAsked {
        run: "brisk-copper-moth.1.1".into(),
    })
    .expect("asked");
    assert_eq!(root, RunRoot::of(crate::run_root("brisk-copper-moth.1.1")));
    assert_eq!(command.why, Ending::Cleared);
    assert!(clear(&ClearAsked { run: String::new() }).is_none());
}
