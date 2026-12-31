use super::*;

#[test]
fn a_run_is_of_the_session_without_its_number() {
    assert_eq!(session_of("brisk-copper-moth.2.1"), "brisk-copper-moth.2");
    assert_eq!(session_of("call-1.1"), "call-1");
}

#[test]
fn messages_settled_is_told_only_when_there_are_some() {
    assert!(settled("wren.1.1", &[], &[], true).is_none());
    let fact = settled("wren.1.1", &["m1".to_owned()], &["m2".to_owned()], true).expect("a fact");
    assert_eq!(
        (
            fact.run.as_str(),
            fact.answered.len(),
            fact.cut.len(),
            fact.on_purpose
        ),
        ("wren.1.1", 1, 1, true)
    );
}

#[test]
fn what_a_run_settles_goes_to_its_worker_and_a_one_off_request_has_none() {
    assert_eq!(
        worker_of("brisk-copper-moth.2.1"),
        Some("brisk-copper-moth")
    );
    assert_eq!(worker_of("call-1.1"), None);
}

fn launch() -> words_v2::domain::Launch {
    use words_v2::domain::{Kind, Launch, Opening, Piece, Place, StartWhy, Waits};
    Launch {
        run: "wren.2.1".to_owned(),
        why: StartWhy::First,
        conversation: String::new(),
        request: String::new(),
        guidance: vec![Piece {
            name: "rules".to_owned(),
            id: "g1".to_owned(),
            text: "Say what you ran.".to_owned(),
            files: Vec::new(),
        }],
        commands: vec![],
        skills: vec![],
        hooks: vec![],
        denied: vec![],
        servers: vec![],
        program: "claude".to_owned(),
        model: "opus".to_owned(),
        effort: "high".to_owned(),
        permissions: "{}".to_owned(),
        resumes_cut_turn: false,
        program_titles: false,
        model_for_titles: false,
        place: Place::default(),
        waits: Waits {
            start: 120,
            stop: 10,
            settle: 60,
            first_retry: 5,
            longest_retry: 300,
            give_up_after: 3600,
            ask: 0,
        },
        missing: vec![],
        ways: vec![],
        titled: false,
        project_gave: vec![],
        trusted: false,
        library_home: String::new(),
        leave_out: vec![],
        opening: Opening {
            name: "wren.2".to_owned(),
            worker: "wren".to_owned(),
            kind: Kind::Own,
            role: "developer".to_owned(),
            orchestrator: String::new(),
            orchestrator_in_container: false,
            project: "/work".to_owned(),
            directory: "/work".to_owned(),
            own_directory: true,
            branch: String::new(),
        },
    }
}

fn began(took_over: run_v2::domain::TookOver) -> run_v2::domain::RunBegun {
    run_v2::domain::RunBegun {
        launch: launch(),
        took_over,
    }
}

#[test]
fn a_run_that_took_over_tells_its_session_what_it_holds() {
    let event = began(run_v2::domain::TookOver {
        from_run: "wren.1.1".to_owned(),
        pid: 7,
        process_started: "t".to_owned(),
        conversation: "c2".to_owned(),
        old_conversation: String::new(),
    });
    let fact = taken_over(&event).expect("a take-over is told");
    assert_eq!(fact.run, "wren.2.1");
    assert_eq!(fact.conversation, "c2");
    assert_eq!(fact.guidance, vec!["g1".to_owned()]);
    assert_eq!(fact.opening.name, "wren.2");
    assert_eq!(
        (
            fact.setup.program.as_str(),
            fact.setup.model.as_str(),
            fact.setup.effort.as_str()
        ),
        ("claude", "opus", "high")
    );
}

#[test]
fn a_run_that_began_by_a_launch_tells_nothing_of_a_take_over() {
    assert!(taken_over(&began(run_v2::domain::TookOver::default())).is_none());
}
