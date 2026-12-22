//! The permission asks (step 8 U4): recorded by the daemon with what only
//! it knows, named under the root's project, read back and waited on; and
//! the client's naming of an ask, its answer and its withdrawal.

use std::sync::{Arc, Mutex};

use daemon_ports::{Called, DaemonApi, Daemons, Unreached};
use daemon_proto::v1;
use prost::Message;
use sessions::SessionName;

use super::*;

const ROOT_NAME: &str = "projects/calm-quiet-heron/sessions/amber-quiet-heron";
fn uid(name: &str) -> String {
    SessionName::parse(name).unwrap().uid()
}

const CHILD_NAME: &str = "projects/calm-quiet-heron/sessions/brisk-copper-moth";

/// What the fake daemon saw, and what it answers.
#[derive(Default)]
struct Seen {
    asked: Vec<String>,
    books: Vec<angzarr_embedded::v1::ReferenceBook>,
    listed: Vec<v1::Approval>,
    got: Vec<v1::Approval>,
    refuse: Option<prost_types::Any>,
}

#[derive(Clone)]
struct Fake(Arc<Mutex<Seen>>);

impl DaemonApi for Fake {
    async fn get_daemon(&self, _: v1::GetDaemonRequest) -> Result<v1::Daemon, Called> {
        unreachable!()
    }
    async fn stop_daemon(&self, _: v1::StopDaemonRequest) -> Result<v1::Daemon, Called> {
        unreachable!()
    }
    async fn resolve_project(&self, _: v1::ResolveProjectRequest) -> Result<v1::Project, Called> {
        unreachable!()
    }
    async fn get_project(&self, r: v1::GetProjectRequest) -> Result<v1::Project, Called> {
        self.0
            .lock()
            .unwrap()
            .asked
            .push(format!("project {}", r.name));
        Ok(v1::Project {
            root: format!("/srv/{}", r.name.trim_start_matches("projects/")),
            name: r.name,
            ..v1::Project::default()
        })
    }
    async fn get_session(&self, _: v1::GetSessionRequest) -> Result<v1::Session, Called> {
        unreachable!()
    }
    async fn list_sessions(
        &self,
        _: v1::ListSessionsRequest,
    ) -> Result<v1::ListSessionsResponse, Called> {
        unreachable!()
    }
    async fn search_sessions(
        &self,
        _: v1::SearchSessionsRequest,
    ) -> Result<v1::ListSessionsResponse, Called> {
        unreachable!()
    }
    async fn get_approval(&self, r: v1::GetApprovalRequest) -> Result<v1::Approval, Called> {
        let mut seen = self.0.lock().unwrap();
        seen.asked.push(format!("get {}", r.name));
        Ok(match seen.got.len() {
            0 => v1::Approval {
                name: r.name,
                ..v1::Approval::default()
            },
            1 => seen.got[0].clone(),
            _ => seen.got.remove(0),
        })
    }
    async fn list_approvals(
        &self,
        r: v1::ListApprovalsRequest,
    ) -> Result<v1::ListApprovalsResponse, Called> {
        let mut seen = self.0.lock().unwrap();
        seen.asked
            .push(format!("list {} {} {}", r.parent, r.root, r.waiting));
        Ok(v1::ListApprovalsResponse {
            approvals: seen.listed.clone(),
            ..v1::ListApprovalsResponse::default()
        })
    }
    async fn create_approval(&self, r: v1::CreateApprovalRequest) -> Result<v1::Approval, Called> {
        self.0.lock().unwrap().asked.push(format!(
            "create {} {} {} {} {}",
            r.parent, r.session, r.engine_request_id, r.tool_name, r.input_json
        ));
        Ok(v1::Approval::default())
    }
    async fn wait_approval(
        &self,
        r: v1::WaitApprovalRequest,
        until: crate::Until,
    ) -> Result<v1::Approval, Called> {
        self.0
            .lock()
            .unwrap()
            .asked
            .push(format!("wait {} {}", r.name, until.seconds));
        Ok(v1::Approval::default())
    }
    async fn record(&self, book: angzarr_embedded::v1::ReferenceBook) -> Result<bool, Called> {
        let mut seen = self.0.lock().unwrap();
        // The fake daemon names every write it takes "handle", a fact's as a command's.
        seen.asked.push("handle".to_string());
        seen.books.push(book);
        Ok(true)
    }
    async fn answer_approval(
        &self,
        r: v1::AnswerApprovalRequest,
    ) -> Result<v1::AnswerApprovalResponse, Called> {
        let mut seen = self.0.lock().unwrap();
        seen.asked.push(format!(
            "answer {} {} [{}] {}",
            r.name, r.option, r.message, r.request_id
        ));
        if let Some(refusal) = seen.refuse.clone() {
            return Err(Called::Refused { code: 9, refusal });
        }
        Ok(v1::AnswerApprovalResponse {
            approval: Some(v1::Approval {
                name: r.name,
                state: "answered".to_string(),
                ..v1::Approval::default()
            }),
            applied: Some(true),
        })
    }
}

struct Reached(Arc<Mutex<Seen>>);

impl Daemons for Reached {
    type Api = Fake;

    async fn serving(&self) -> Result<Option<Fake>, Unreached> {
        unreachable!()
    }

    async fn reach(&self) -> Result<Fake, Unreached> {
        Ok(Fake(Arc::clone(&self.0)))
    }
}

fn ids() -> crate::RequestIds {
    let n = Arc::new(Mutex::new(0));
    Box::new(move || {
        let mut n = n.lock().unwrap();
        *n += 1;
        format!("id-{n}")
    })
}

fn user() -> (Caller<Reached>, Arc<Mutex<Seen>>) {
    let seen = Arc::new(Mutex::new(Seen::default()));
    let caller = Caller::user(
        Reached(Arc::clone(&seen)),
        "projects/calm-quiet-heron",
        v1::Caller::default(),
        ids(),
    )
    .unwrap();
    (caller, seen)
}

fn waiting(ask: &str, child: &str) -> v1::Approval {
    v1::Approval {
        name: format!("projects/calm-quiet-heron/approvals/{ask}"),
        child: child.to_string(),
        engine: "claude-code".to_string(),
        state: "waiting".to_string(),
        uid: "0b0b0b0b-0b0b-4b0b-8b0b-0b0b0b0b0b0b:toolu_1".to_string(),
        options: ["allow-once", "deny"]
            .iter()
            .map(|id| v1::ApprovalOption {
                id: id.to_string(),
                ..v1::ApprovalOption::default()
            })
            .collect(),
        ..v1::Approval::default()
    }
}

fn api_refusal(error: CallError) -> ApiRejection {
    match error {
        CallError::Refused(Rejection::Api(api)) => api,
        other => panic!("not the daemon's refusal: {other:?}"),
    }
}

fn run_refusal(error: CallError) -> RunRejection {
    match error {
        CallError::Refused(Rejection::Runs(refused)) => refused,
        other => panic!("not a run's refusal: {other:?}"),
    }
}

/// Listing approvals asks for this project's waiting asks, narrowed to the root
/// session's full name when a harp is given.
#[tokio::test]
async fn the_listing_is_this_projects_waiting_asks_under_a_root_named_by_its_harp() {
    let (caller, seen) = user();
    caller.list_approvals(None).await.unwrap();
    caller
        .list_approvals(Some("amber-quiet-heron"))
        .await
        .unwrap();
    assert_eq!(
        seen.lock().unwrap().asked,
        [
            "list projects/calm-quiet-heron  true".to_string(),
            format!("list projects/calm-quiet-heron {ROOT_NAME} true"),
        ]
    );
}

fn ask(word: &str) -> AnswerTarget {
    AnswerTarget::Ask(word.to_string())
}

fn session(harp: &str) -> AnswerTarget {
    AnswerTarget::Session(harp.to_string())
}

/// An ask target is an ask id and a session target is a harp, whatever the text looks like: the
/// kind is the caller's, never read from the text's shape.
#[tokio::test]
async fn a_target_kind_is_taken_as_given_not_guessed_from_the_text() {
    let (caller, seen) = user();
    // A harp-shaped word given as an ASK is asked for as an ask (the daemon refuses it), and
    // never looked up as a session.
    caller.approval(&ask("brisk-copper-moth")).await.unwrap();
    assert_eq!(
        seen.lock().unwrap().asked,
        ["get projects/calm-quiet-heron/approvals/brisk-copper-moth"]
    );
    // An ask-shaped word given as a SESSION is looked up as a session: it never reaches `get`.
    seen.lock().unwrap().asked.clear();
    let _ = caller.approval(&session("ask-tidy-wren")).await;
    assert!(
        !seen
            .lock()
            .unwrap()
            .asked
            .iter()
            .any(|call| call.starts_with("get ")),
        "{:?}",
        seen.lock().unwrap().asked
    );
}

/// An ask is found by its own name, or by the harp of the one session with a
/// waiting ask; no waiting ask or two are refused, the second naming both asks.
#[tokio::test]
async fn an_ask_is_named_by_its_name_or_by_its_harp_while_one_waits() {
    let (caller, seen) = user();
    caller.approval(&ask("ask-tidy-wren")).await.unwrap();
    assert_eq!(
        seen.lock().unwrap().asked,
        ["get projects/calm-quiet-heron/approvals/ask-tidy-wren"]
    );
    let none = caller
        .approval(&session("brisk-copper-moth"))
        .await
        .unwrap_err();
    assert_eq!(
        api_refusal(none),
        ApiRejection::ApprovalNoneWaiting {
            harp: "brisk-copper-moth".to_string()
        }
    );
    seen.lock().unwrap().listed = vec![
        waiting("ask-a-b", CHILD_NAME),
        waiting("ask-c-d", ROOT_NAME),
    ];
    let one = caller
        .approval(&session("brisk-copper-moth"))
        .await
        .unwrap();
    assert_eq!(one.name, "projects/calm-quiet-heron/approvals/ask-a-b");
    seen.lock()
        .unwrap()
        .listed
        .push(waiting("ask-e-f", CHILD_NAME));
    let two = caller
        .approval(&session("brisk-copper-moth"))
        .await
        .unwrap_err();
    assert_eq!(
        api_refusal(two),
        ApiRejection::ApprovalAmbiguous {
            harp: "brisk-copper-moth".to_string(),
            asks: vec!["ask-a-b".to_string(), "ask-e-f".to_string()],
        }
    );
}

/// The client names the ask and the option, and mints the answer's id; the
/// daemon owns the key and the ask's stream.
#[tokio::test]
async fn an_answer_names_the_ask_its_option_and_message_and_the_id_minted_for_it() {
    let (caller, seen) = user();
    let answered = caller
        .answer_approval(&waiting("ask-a-b", CHILD_NAME), "deny", "not yet")
        .await
        .unwrap();
    assert!(answered.applied);
    assert_eq!(answered.approval.state, "answered");
    assert_eq!(
        seen.lock().unwrap().asked,
        [format!(
            "answer projects/calm-quiet-heron/approvals/{} deny [not yet] id-1",
            waiting("ask-a-b", CHILD_NAME).uid
        )]
    );
}

/// B1: an answer prepared for an ask listed as `-2` names the ask by its
/// request id, so the ask that takes the name after it settles is never
/// the one answered.
#[tokio::test]
async fn an_answer_for_a_widened_name_is_sent_by_the_ask_id_not_the_listed_name() {
    let (caller, seen) = user();
    let widened = waiting("ask-tidy-wren-2", CHILD_NAME);
    caller.answer_approval(&widened, "deny", "").await.unwrap();
    let asked = seen.lock().unwrap().asked.clone();
    assert!(!asked[0].contains("ask-tidy-wren-2"), "{asked:?}");
    assert!(asked[0].contains(&widened.uid), "{asked:?}");
}

/// An ask of another project is answered by its own full name, wherever the
/// command runs.
#[tokio::test]
async fn an_answer_to_another_projects_ask_names_it_in_full() {
    let (caller, seen) = user();
    let mut ask = waiting("ask-broken-pursuit", CHILD_NAME);
    ask.name = format!("{OTHER}/approvals/ask-broken-pursuit");
    caller.answer_approval(&ask, "deny", "").await.unwrap();
    assert_eq!(
        seen.lock().unwrap().asked,
        [format!("answer {OTHER}/approvals/{} deny [] id-1", ask.uid)]
    );
}

/// The daemon's refusals of an answer are the runs domain's, typed with
/// what they say, read back as they came.
#[tokio::test]
async fn a_refused_answer_is_the_runs_domains_typed_refusal_read_back() {
    let (caller, seen) = user();
    seen.lock().unwrap().refuse = Some(
        prost_types::Any::from_msg(&runs_proto::v1::AskIsSettled {
            request_id: "toolu_1".to_string(),
            how: "answered (allow-once)".to_string(),
        })
        .unwrap(),
    );
    let refused = caller
        .answer_approval(&waiting("ask-a-b", CHILD_NAME), "deny", "")
        .await
        .unwrap_err();
    assert_eq!(
        run_refusal(refused),
        RunRejection::AskSettled {
            request_id: "toolu_1".to_string(),
            how: "answered (allow-once)".to_string()
        }
    );
}

/// An ask's stream is the one its uid names: a uid that is no UUID is refused,
/// and no fact is recorded on the nil UUID's stream, where every such ask's
/// withdrawal would meet.
#[tokio::test]
async fn a_withdrawal_of_an_ask_whose_uid_is_no_uuid_is_refused_and_sends_nothing() {
    let seen = Arc::new(Mutex::new(Seen::default()));
    let caller = Caller::new(
        Reached(Arc::clone(&seen)),
        CHILD_NAME,
        v1::Caller::default(),
        ids(),
    )
    .unwrap();
    let mut ask = waiting("ask-a-b", CHILD_NAME);
    ask.uid = "not a uuid".to_string();
    let refused = caller
        .withdraw_approval(&ask, "AbortError")
        .await
        .unwrap_err();
    assert!(
        matches!(
            refused,
            crate::CallError::Refused(daemon_api_contract::Rejection::Api(
                daemon_api_contract::ApiRejection::StreamIdInvalid { ref id }
            )) if id == "not a uuid"
        ),
        "{refused:?}"
    );
    assert!(seen.lock().unwrap().books.is_empty(), "nothing was sent");
}

/// A session's ask, wait and withdrawal each reach the daemon as that session's
/// own call, the withdrawal as a keyed fact carrying the reason.
#[tokio::test]
async fn a_sessions_ask_wait_and_withdrawal_reach_the_daemon_as_its_own() {
    let seen = Arc::new(Mutex::new(Seen::default()));
    let caller = Caller::new(
        Reached(Arc::clone(&seen)),
        CHILD_NAME,
        v1::Caller::default(),
        ids(),
    )
    .unwrap();
    caller
        .create_approval("Bash", r#"{"command":"ls"}"#, "toolu_1")
        .await
        .unwrap();
    caller
        .wait_approval(
            "projects/calm-quiet-heron/approvals/ask-a-b",
            crate::Until {
                seconds: 360,
                nanos: 0,
            },
        )
        .await
        .unwrap();
    let withdrawn = caller
        .withdraw_approval(&waiting("ask-a-b", CHILD_NAME), "AbortError")
        .await
        .unwrap();
    assert!(withdrawn);
    let seen = seen.lock().unwrap();
    assert_eq!(
        seen.asked,
        [
            format!(
                "create projects/calm-quiet-heron {} toolu_1 Bash {{\"command\":\"ls\"}}",
                uid(CHILD_NAME)
            ),
            "wait projects/calm-quiet-heron/approvals/ask-a-b 360".to_string(),
            "handle".to_string(),
        ]
    );
    let page = seen.books[0].page.as_ref().unwrap();
    match page.provenance.as_ref() {
        Some(angzarr_embedded::v1::fact_page::Provenance::External(origin)) => {
            assert_eq!(
                origin.external_id,
                "ask-withdrawn:0b0b0b0b-0b0b-4b0b-8b0b-0b0b0b0b0b0b:toolu_1"
            );
            let withdrawn = runs_proto::v1::RecordRunAskWithdrawn::decode(
                page.payload.as_ref().unwrap().value.as_ref(),
            )
            .unwrap();
            assert_eq!(withdrawn.reason, "AbortError");
        }
        other => panic!("not a fact: {other:?}"),
    }
}

/// A user caller has no session to ask as, so creating an approval fails
/// without calling the daemon.
#[tokio::test]
async fn the_user_has_no_session_to_ask_as() {
    let (caller, seen) = user();
    assert!(caller.create_approval("Bash", "{}", "t").await.is_err());
    assert!(seen.lock().unwrap().asked.is_empty());
}

/// A settled ask's refusal is read back as how it was settled; any other error is none.
#[test]
fn a_settled_refusal_is_read_back_as_how_it_was_settled() {
    let refused = CallError::Refused(Rejection::Runs(RunRejection::AskSettled {
        request_id: "toolu_1".to_string(),
        how: "expired".to_string(),
    }));
    assert_eq!(settled_of(&refused), Some("expired".to_string()));
    let other = CallError::Refused(Rejection::Runs(RunRejection::AskUnknown {
        request_id: "toolu_1".to_string(),
    }));
    assert_eq!(settled_of(&other), None);
}

/// The client's approvals reads, as session-cli reaches them
/// (`ApprovalAnswers`): each asks the daemon.
#[tokio::test]
async fn the_answers_port_reads_through_the_daemon() {
    let (caller, seen) = user();
    ApprovalAnswers::list_approvals(&caller, None)
        .await
        .unwrap();
    let got = ApprovalAnswers::approval(&caller, &ask("ask-tidy-wren"))
        .await
        .unwrap();
    assert_eq!(
        got.name,
        "projects/calm-quiet-heron/approvals/ask-tidy-wren"
    );
    let asked = seen.lock().unwrap().asked.clone();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert!(asked[0].starts_with("list "), "{asked:?}");
    assert!(asked[1].starts_with("get "), "{asked:?}");
}

// A stream's pages read from its start are a book whose next sequence
// follows its last page; none, the next is 0.

/// An ask's short name is the last segment of its resource name.
#[test]
fn an_ask_is_named_by_the_last_part_of_its_name() {
    let approval = v1::Approval {
        name: "projects/p/approvals/ask-a-b".to_string(),
        ..v1::Approval::default()
    };
    assert_eq!(ask_of(&approval), "ask-a-b");
}

// ------------------------------------------------------------- the client

const OTHER: &str = "projects/stipulate-unmade-pedicure";

/// An ask given by another project's full name is read there, not under the
/// caller's project.
#[tokio::test]
async fn an_ask_of_another_project_is_named_by_its_full_name_and_read_there() {
    let (caller, seen) = user();
    let name = format!("{OTHER}/approvals/ask-broken-pursuit");
    let got = caller.approval(&ask(&name)).await.unwrap();
    assert_eq!(got.name, name);
    assert_eq!(seen.lock().unwrap().asked, [format!("get {name}")]);
}

fn anywhere() -> (Caller<Reached>, Arc<Mutex<Seen>>) {
    let seen = Arc::new(Mutex::new(Seen::default()));
    let caller = Caller::user_anywhere(Reached(Arc::clone(&seen)), v1::Caller::default(), ids());
    (caller, seen)
}

/// A caller outside any project can still read an ask given by its full name.
#[tokio::test]
async fn an_ask_is_named_in_full_from_a_directory_in_no_project() {
    let (caller, seen) = anywhere();
    let name = format!("{OTHER}/approvals/ask-broken-pursuit");
    let got = caller.approval(&ask(&name)).await.unwrap();
    assert_eq!(got.name, name);
    assert_eq!(seen.lock().unwrap().asked, [format!("get {name}")]);
}

/// Outside a project a bare ask name or a harp cannot be resolved, so the call
/// is refused asking for the full name, and the daemon is not called.
#[tokio::test]
async fn a_bare_ask_name_or_a_harp_outside_a_project_is_refused_naming_the_full_name() {
    let (caller, seen) = anywhere();
    for target in [ask("ask-broken-pursuit"), session("brisk-copper-moth")] {
        let (AnswerTarget::Ask(word) | AnswerTarget::Session(word)) = &target;
        let refused = caller.approval(&target).await.unwrap_err();
        assert!(
            matches!(
                api_refusal(refused),
                ApiRejection::ApprovalNeedsProject { word: ref w } if w == word
            ),
            "{word}"
        );
    }
    assert!(seen.lock().unwrap().asked.is_empty());
}

/// An approval is named in full by its project and its request id, whatever name it is listed
/// under; one with no request id is named as it is.
#[test]
fn an_approval_is_named_in_full_by_its_request_id() {
    let listed = waiting("ask-tidy-wren-2", CHILD_NAME);
    assert_eq!(
        full_name(&listed),
        "projects/calm-quiet-heron/approvals/0b0b0b0b-0b0b-4b0b-8b0b-0b0b0b0b0b0b:toolu_1"
    );
    let bare = v1::Approval {
        uid: String::new(),
        ..listed
    };
    assert_eq!(
        full_name(&bare),
        "projects/calm-quiet-heron/approvals/ask-tidy-wren-2"
    );
}
