//! Opening a worker: what is refused and why, and what an opening records.

use crate::domain::*;
use crate::testing::*;
use words::domain::Way;

fn refusal<R: std::any::Any + Clone>(told: Told) -> R {
    told.expect_err("refused")
        .rejection::<R>()
        .expect("its own typed refusal")
        .clone()
}

#[test]
fn a_child_is_opened_with_its_task_and_its_first_run() {
    let mut w = World::new();
    let events = w.cmd(open_child()).expect("opened");
    assert_eq!(
        names(&events),
        [
            "WorkerOpened",
            "MessageAccepted",
            "TitleWanted",
            "RunWished"
        ]
    );
    let WorkerEvent::WorkerOpened(opened) = &events[0] else {
        panic!()
    };
    assert_eq!(opened.name, WORKER);
    assert_eq!(opened.orchestrator, BOSS);
    assert_eq!(opened.title, "check the tests");
    assert_eq!(opened.worktree, made());
    assert!(!opened.prompts_off_on_host);
    let WorkerEvent::RunWished(wished) = &events[3] else {
        panic!()
    };
    assert_eq!(
        (wished.run.as_str(), wished.why, wished.resume.as_str()),
        (RUN1, Wish::Opened, "")
    );
    assert!(wished.again.is_empty());
}

#[test]
fn a_worker_that_a_person_types_into_has_no_task_to_accept() {
    let mut w = World::new();
    let events = w.cmd(open_terminal()).expect("opened");
    assert_eq!(names(&events), ["WorkerOpened", "RunWished"]);
}

#[test]
fn a_name_is_never_used_twice() {
    let mut w = World::new();
    w.cmd(open_child()).expect("opened");
    let taken: NameTaken = refusal(w.cmd(open_child()));
    assert_eq!(taken.name, WORKER);
    assert_eq!(w.events().len(), 4, "the refusal recorded nothing");
}

#[test]
fn a_role_that_has_no_file_is_refused_naming_it() {
    let mut w = World::new();
    let cmd = OpenWorker {
        role_found: false,
        ..open_child()
    };
    let no: NoSuchRole = refusal(w.cmd(cmd));
    assert_eq!(no.role, "developer");
}

#[test]
fn a_role_that_says_container_is_refused_naming_it() {
    let mut w = World::new();
    let mut cmd = open_child();
    cmd.loadout.place = "container".to_string();
    let no: NoContainer = refusal(w.cmd(cmd));
    assert_eq!(no.role, "developer");
}

#[test]
fn prompts_off_on_the_host_are_refused_unless_the_setting_allows_them() {
    let mut off = open_child();
    off.loadout.prompts_on = false;
    let refused: PromptsOff = refusal(World::new().cmd(off.clone()));
    assert_eq!(
        (refused.role.as_str(), refused.setting.as_str()),
        ("developer", "allow_prompts_off_on_host")
    );

    let allowed = OpenWorker {
        prompts_off_allowed: true,
        ..off
    };
    let events = World::new().cmd(allowed).expect("allowed by the setting");
    let WorkerEvent::WorkerOpened(opened) = &events[0] else {
        panic!()
    };
    assert!(opened.prompts_off_on_host, "the opening says so");
}

#[test]
fn a_child_has_an_orchestrator_and_a_worktree_or_a_reason_for_none() {
    let none = OpenWorker {
        orchestrator: String::new(),
        ..open_child()
    };
    let no: NoOrchestrator = refusal(World::new().cmd(none));
    assert_eq!(no.name, WORKER);

    let tree = OpenWorker {
        worktree: without(Why::Terminal),
        ..open_child()
    };
    let no: NoWorktree = refusal(World::new().cmd(tree));
    assert_eq!(no.name, WORKER);

    for why in [Why::RoleSaysSameFolder, Why::NoVersionControl] {
        let same = OpenWorker {
            worktree: without(why),
            ..open_child()
        };
        World::new().cmd(same).expect("a reason is a record");
    }
    let terminal = OpenWorker {
        worktree: made(),
        ..open_terminal()
    };
    let no: NoWorktree = refusal(World::new().cmd(terminal));
    assert_eq!(no.name, WORKER);
}

#[test]
fn the_task_is_a_message_of_the_worker() {
    let mut w = World::new();
    w.cmd(open_child()).expect("opened");
    assert_eq!(
        w.state()
            .mail
            .waiting()
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        ["t1"]
    );
    let _ = Way::Wake;
}
