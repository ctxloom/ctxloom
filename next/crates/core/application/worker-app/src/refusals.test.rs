//! What follows each refusal, with the real policies: the compensation, and whom it is about.

use angzarr_embedded::v1::{CommandBook, EventMeta, EventRef};
use angzarr_embedded::Refused;
use session::domain::SessionIsOver;
use words_v2::domain::{Message, Urgency};
use worker_v2::domain::{Caller, CloseWorker, SendToWorker};

use crate::default_family::DefaultFamily;
use crate::default_to_session::DefaultToSession;
use crate::domain::*;
use worker_v2::domain::RecordNews;

fn refused() -> Refused {
    Refused::new(
        CommandBook::default(),
        Default::default(),
        EventRef {
            sequence: Some(angzarr_embedded::v1::Sequence { sequence: 7 }),
            ..Default::default()
        },
        EventMeta::default(),
    )
}

fn message(id: &str, from: &str) -> Message {
    Message {
        id: id.into(),
        text: String::new(),
        urgency: Urgency::Wake,
        from: from.into(),
        accepted: angzarr_embedded::Timestamp::UNIX_EPOCH,
        may_wake: false,
        place: 0,
    }
}

#[test]
fn a_run_that_refuses_a_message_is_told_to_the_worker_as_a_fact_that_names_it() {
    use crate::default_messages_to_run::{post, DefaultMessagesToRun};
    use run_v2::domain::RunIsOver;
    let left = DefaultMessagesToRun
        .refused(
            MessagesToRunCommand::PostMessage(post(
                "brisk-copper-moth.1.1",
                &message("m1", "boss"),
                false,
            )),
            MessagesToRunRefusal::RunIsOver(RunIsOver {}),
            &refused(),
        )
        .unwrap();
    assert_eq!(
        left,
        Some(worker_v2::domain::RecordMessagesLeft {
            run: "brisk-copper-moth.1.1".into()
        })
    );
}

fn news_about(c: Option<FamilyCompensation>) -> RecordNews {
    match c {
        Some(FamilyCompensation::RecordNews(n)) => n,
        other => panic!("news: {other:?}"),
    }
}

#[test]
fn a_message_that_a_worker_does_not_take_and_a_close_that_is_refused_name_that_worker_each_time() {
    let sent = |to: &str| {
        news_about(
            DefaultFamily
                .refused(
                    FamilyCommand::SendToWorker(SendToWorker {
                        message: message("m1", "boss"),
                        name: to.into(),
                    }),
                    FamilyRefusal::NoSuchWorker(Default::default()),
                    &refused(),
                )
                .unwrap(),
        )
    };
    assert_eq!(sent("one").about, "one");
    let closed = |name: &str| {
        news_about(
            DefaultFamily
                .refused(
                    FamilyCommand::CloseWorker(CloseWorker {
                        name: name.into(),
                        caller: Caller {
                            person: false,
                            worker: "boss".into(),
                        },
                        with_children: false,
                        until: angzarr_embedded::Timestamp::UNIX_EPOCH,
                    }),
                    FamilyRefusal::NoSuchWorker(Default::default()),
                    &refused(),
                )
                .unwrap(),
        )
    };
    assert_eq!(closed("one").about, "one");
    assert_ne!(closed("one").id, closed("two").id);
}

#[test]
fn the_orchestrator_is_told_of_a_directory_that_stays_or_could_not_be_settled_and_of_none_that_is_gone(
) {
    use crate::default_family::ended_news;
    use worker_v2::domain::WorktreeHow;
    assert_eq!(ended_news(WorktreeHow::Removed, "/d", "", ""), None);
    assert_eq!(ended_news(WorktreeHow::AlreadyGone, "/d", "", ""), None);
    let (kept, _) = ended_news(WorktreeHow::Kept, "/d", "2 files", "").unwrap();
    assert!(kept.contains("stays") && kept.contains("2 files"), "{kept}");
    let (failed, _) = ended_news(WorktreeHow::Failed, "/d", "", "git said no").unwrap();
    assert!(
        failed.contains("git said no") && !failed.contains("stays"),
        "{failed}"
    );
}

fn opening(name: &str) -> words_v2::domain::Opening {
    words_v2::domain::Opening {
        name: name.into(),
        worker: "brisk-copper-moth".into(),
        kind: words_v2::domain::Kind::Child,
        role: "default".into(),
        orchestrator: "boss".into(),
        orchestrator_in_container: false,
        project: "/p".into(),
        directory: "/p/wt".into(),
        own_directory: true,
        branch: String::new(),
    }
}

#[test]
fn what_the_session_refuses_needs_no_answer_of_the_worker() {
    let open = session::domain::OpenSession {
        opening: opening("brisk-copper-moth.4"),
        setup: words_v2::domain::Setup {
            program: String::new(),
            model: String::new(),
            effort: String::new(),
        },
        title: String::new(),
        request: String::new(),
        yes: false,
        may_miss: false,
        opens_as: session::domain::OpensAs::Resting,
        until: angzarr_embedded::Timestamp::UNIX_EPOCH,
        run_goes_on: String::new(),
    };
    DefaultToSession
        .refused(
            ToSessionCommand::OpenSession(open),
            ToSessionRefusal::SessionIsOver(SessionIsOver {}),
            &refused(),
        )
        .unwrap();
}

#[test]
fn a_child_that_is_not_opened_is_told_to_its_orchestrator_as_not_opened_with_the_refusal() {
    let open = worker_v2::domain::OpenWorker {
        name: "k1".into(),
        kind: words_v2::domain::Kind::Child,
        role: "default".into(),
        orchestrator: "boss".into(),
        orchestrator_in_container: false,
        project: "/p".into(),
        title: String::new(),
        message: message("m", "boss"),
        has_message: true,
        directory: String::new(),
        commit: String::new(),
        may_miss: false,
        role_exists: true,
    };
    let told = DefaultFamily
        .refused(
            FamilyCommand::OpenWorker(open),
            FamilyRefusal::NameTaken(Default::default()),
            &refused(),
        )
        .unwrap();
    let Some(FamilyCompensation::RecordChildNotOpened(c)) = told else {
        panic!("not opened: {told:?}");
    };
    assert_eq!(c.child, "k1");
    assert!(c.why.contains("NameTaken"), "{}", c.why);
}
