use super::*;
use words_v2::domain::{Kind, Opening, Setup, StartWhy};

fn wanted(setup: Setup) -> StartWanted {
    StartWanted {
        again: false,
        run: "call-1.1".into(),
        why: StartWhy::First,
        opening: Opening {
            name: "call-1".into(),
            worker: String::new(),
            kind: Kind::OneOff,
            role: "default".into(),
            orchestrator: String::new(),
            orchestrator_in_container: false,
            project: "/work".into(),
            directory: "/work".into(),
            own_directory: true,
            branch: String::new(),
        },
        setup,
        yes: false,
        may_miss: false,
        conversation: String::new(),
        resumes_cut_turn: false,
        until: angzarr_embedded::Timestamp::constant(0, 0),
        for_message: false,
    }
}

fn setup(program: &str) -> Setup {
    Setup {
        program: program.into(),
        model: String::new(),
        effort: String::new(),
    }
}

fn admission() -> Admission {
    Admission {
        ways: Vec::new(),
        library_home: String::new(),
        leave_out: Vec::new(),
        program: "claude".into(),
        model: "haiku".into(),
        effort: "low".into(),
        permissions: "p".into(),
        guidance: vec![Piece {
            name: "default".into(),
            id: "g1".into(),
            text: "be brief".into(),
            files: vec![],
        }],
        commands: vec![],
        skills: vec![],
        hooks: vec![],
        denied: vec![],
        servers: vec![Server {
            name: "search".into(),
            id: "s1".into(),
        }],
        place: Place::default(),
        waits: Waits::default(),
        program_titles: false,
        model_for_titles: false,
        missing: vec!["server x is held back".into()],
        trusted: false,
    }
}

#[test]
fn the_launch_is_what_the_files_gave_and_what_the_session_said() {
    let launch = compose(&wanted(setup("")), admission());
    assert_eq!(launch.run, "call-1.1");
    assert_eq!(launch.program, "claude");
    assert_eq!(launch.model, "haiku");
    assert_eq!(launch.guidance.len(), 1);
    assert_eq!(launch.servers[0].id, "s1");
    assert_eq!(launch.missing, ["server x is held back"]);
    assert_eq!(launch.opening.name, "call-1");
}

#[test]
fn what_the_first_start_chose_wins_over_the_role() {
    let launch = compose(&wanted(setup("opencode")), admission());
    assert_eq!(launch.program, "opencode");
    assert_eq!(launch.model, "haiku");
}

#[test]
fn the_permissions_are_the_roles_as_it_is_now() {
    let launch = compose(&wanted(setup("")), admission());
    assert_eq!(launch.permissions, "p");
}

#[test]
fn the_model_and_effort_stay_as_at_the_opening_though_the_role_has_changed() {
    let mut first = setup("");
    first.model = "opus".into();
    first.effort = "high".into();
    let launch = compose(&wanted(first), admission());
    assert_eq!(
        (launch.model.as_str(), launch.effort.as_str()),
        ("opus", "high")
    );
}

fn launch_of(admitted: Admission) -> Launch {
    compose(&wanted(setup("")), admitted)
}

#[test]
fn what_changed_since_the_last_start_is_said_by_the_name_and_the_content_id_of_each_piece() {
    let before = launch_of(admission());
    let mut now = admission();
    now.guidance[0].id = "g2".into();
    now.servers.clear();
    now.skills.push(Piece {
        name: "naming".into(),
        id: "k1".into(),
        text: String::new(),
        files: vec![],
    });
    let said = changes(&before, &launch_of(now));
    assert_eq!(
        said,
        [
            "the guidance default changed since the worker was last started",
            "the skill naming is new since the worker was last started",
            "the server search is gone since the worker was last started",
        ]
    );
}

#[test]
fn nothing_is_said_of_a_start_that_is_as_the_last_was() {
    assert!(changes(&launch_of(admission()), &launch_of(admission())).is_empty());
}

#[test]
fn that_the_permissions_changed_is_said_and_not_what_they_are() {
    let before = launch_of(admission());
    let mut now = admission();
    now.permissions = "a secret mode".into();
    let said = changes(&before, &launch_of(now));
    assert_eq!(
        said,
        ["the permissions changed since the worker was last started"]
    );
}
