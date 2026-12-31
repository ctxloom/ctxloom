use super::*;
use futures::future::BoxFuture;
use worker_ports::SessionOpened;

struct Keeper(Result<SessionOpened, SessionRefusal>);

impl SessionKeeper for Keeper {
    fn follow(
        &self,
        session: String,
    ) -> futures::stream::BoxStream<'static, Result<worker_ports::SessionRow, String>> {
        if session == "unreadable" {
            return Box::pin(futures::stream::iter([Err(
                "the list of runs cannot be read".to_owned(),
            )]));
        }
        Box::pin(futures::stream::iter([Ok(worker_ports::SessionRow {
            session,
            run: String::new(),
            state: "refused".into(),
            why: "RoleRefused".into(),
            detail: "no-such-role".into(),
            advice: "choose a role that is".into(),
        })]))
    }

    fn open_session(
        &self,
        _: CallId,
        asked: OpenSession,
    ) -> BoxFuture<'_, Result<SessionOpened, SessionRefusal>> {
        let answer = self.0.clone();
        Box::pin(async move {
            assert_eq!(asked.text, "check the tests");
            answer
        })
    }
}

fn request(text: &str) -> Request<wire::OpenSessionRequest> {
    Request::new(wire::OpenSessionRequest {
        call_id: "call-1".into(),
        role: "default".into(),
        directory: "/work".into(),
        text: text.into(),
        degraded: false,
    })
}

fn service(answer: Result<SessionOpened, SessionRefusal>) -> SessionService {
    SessionService {
        keeper: Arc::new(Keeper(answer)),
    }
}

#[tokio::test]
async fn an_opened_session_is_answered_with_its_run_and_the_record_of_its_door_and_no_key() {
    let opened = SessionOpened {
        session: "call-1".into(),
        run: "call-1.1".into(),
        record: "/data/runners/call-1.1.door".into(),
        notes: vec!["server x is held back".into()],
    };
    let answer = service(Ok(opened))
        .open_session(request("check the tests"))
        .await
        .expect("answered")
        .into_inner();
    let Some(wire::open_session_answer::Answer::Opened(o)) = answer.answer else {
        panic!("opened");
    };
    assert_eq!((o.session.as_str(), o.run.as_str()), ("call-1", "call-1.1"));
    assert_eq!(o.record, "/data/runners/call-1.1.door");
    assert_eq!(o.notes, ["server x is held back"]);
}

#[tokio::test]
async fn a_role_that_is_not_there_is_refused_with_the_roles_that_are() {
    let answer = service(Err(SessionRefusal::NoSuchRole {
        role: "default".into(),
        roles: vec!["developer".into(), "reviewer".into()],
    }))
    .open_session(request("check the tests"))
    .await
    .expect("answered")
    .into_inner();
    let Some(wire::open_session_answer::Answer::Refused(r)) = answer.answer else {
        panic!("refused");
    };
    assert_eq!(r.code, "no-such-role");
    assert_eq!(r.roles, ["developer", "reviewer"]);
}

#[tokio::test]
async fn a_daemon_that_cannot_answer_is_unavailable_and_a_request_with_no_text_is_no_call() {
    let away = service(Err(SessionRefusal::Unavailable { why: "away".into() }))
        .open_session(request("check the tests"))
        .await
        .expect_err("unavailable");
    assert_eq!(away.code(), tonic::Code::Unavailable);
    let empty = service(Err(SessionRefusal::Unavailable { why: String::new() }))
        .open_session(request(""))
        .await
        .expect_err("no call");
    assert_eq!(empty.code(), tonic::Code::InvalidArgument);
}

#[tokio::test]
async fn a_followed_session_is_sent_its_row_with_why_and_what_to_do() {
    use futures::StreamExt as _;
    let mut rows = service(Err(SessionRefusal::Unavailable { why: String::new() }))
        .follow_session(Request::new(wire::FollowSessionRequest {
            session: "call-1".into(),
        }))
        .await
        .expect("followed")
        .into_inner();
    let row = rows.next().await.expect("a row").expect("ok");
    assert_eq!(
        (row.state.as_str(), row.detail.as_str()),
        ("refused", "no-such-role")
    );
    assert_eq!(row.advice, "choose a role that is");
    assert!(rows.next().await.is_none());
}

#[tokio::test]
async fn a_request_over_the_limit_is_refused_with_its_size_and_the_limit_and_the_keeper_is_not_asked(
) {
    // The keeper would fail the test if it were asked: its text is not the one it checks for.
    let big = "x".repeat(600_000);
    let answer = service(Err(SessionRefusal::Unavailable {
        why: "asked".into(),
    }))
    .open_session(request(&big))
    .await
    .expect("answered")
    .into_inner();
    let Some(wire::open_session_answer::Answer::Refused(r)) = answer.answer else {
        panic!("refused");
    };
    assert_eq!(r.code, "too-large");
    assert_eq!(r.detail, "600000 524288");
}

#[tokio::test]
async fn a_following_that_cannot_read_the_list_is_an_error_status_that_says_why_and_not_the_end_of_the_rows(
) {
    use futures::StreamExt as _;
    let mut rows = service(Err(SessionRefusal::Unavailable { why: String::new() }))
        .follow_session(Request::new(wire::FollowSessionRequest {
            session: "unreadable".into(),
        }))
        .await
        .expect("a stream")
        .into_inner();
    let first = rows.next().await.expect("not ended in silence");
    let status = first.expect_err("an error status");
    assert_eq!(status.code(), tonic::Code::Internal);
    assert!(status.message().contains("cannot be read"), "{status:?}");
}
