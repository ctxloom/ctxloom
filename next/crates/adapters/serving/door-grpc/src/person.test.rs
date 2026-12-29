use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use bearer_token::Token;
use door_proto::agent::v1::agent_door_client::AgentDoorClient;
use door_proto::person::v1::person_door_client::PersonDoorClient;
use futures::future::BoxFuture;
use local_dial::pinned_channel;
use local_record::{Keepalive, PublicCert};
use local_serve::{DigestVerifier, LocalServer};
use local_tls::CertNames;
use tonic::metadata::{Ascii, MetadataValue};
use tonic::service::interceptor::InterceptedService;
use tonic::transport::Channel;
use tonic::{Code, Request, Status};
use worker_ports::{
    At, Cleared, Closed, DaemonStopped, DoorKeeper, Entry, EntryDetail, EntryDone, EntryKind,
    OpenWorker, Place, Role, RunId, SendTo, Sent, Setting, Started, State, StateKind, Stopped,
    TerminalOrder, WorkerDetail, WorkerRow,
};

use super::*;

/// What the keeper was asked, as `kind call-id detail`, and what it answers: a script of the daemon.
#[derive(Default)]
struct Keeper {
    asked: Mutex<Vec<String>>,
    /// How many of the next calls cannot be answered now.
    fail: Mutex<usize>,
    refuse_open: Mutex<Option<Refusal>>,
}

impl Keeper {
    fn note(&self, line: String) -> Result<(), PersonFailure> {
        self.asked.lock().unwrap().push(line);
        let mut fail = self.fail.lock().unwrap();
        if *fail > 0 {
            *fail -= 1;
            return Err(PersonFailure::Unavailable(DoorError::new("not yet")));
        }
        Ok(())
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

fn role() -> Role {
    Role {
        name: "developer".into(),
        program: "/bin/agent".into(),
        model: "m".into(),
        effort: "high".into(),
        settings: Some("{}".into()),
        same_folder: false,
        place: Place::Host,
    }
}

fn started() -> Started {
    Started {
        worker: "amber-quiet-heron".into(),
        run: RunId::from("run-1"),
        order: Some(TerminalOrder {
            worker: "amber-quiet-heron".into(),
            run: RunId::from("run-1"),
            role: role(),
            guidance: "be brief".into(),
            resume: None,
            directory: "/work".into(),
        }),
        prompts_off: true,
        notes: vec!["the project is not trusted".into()],
    }
}

fn row() -> WorkerRow {
    WorkerRow {
        name: "amber-quiet-heron".into(),
        role: "developer".into(),
        state: State {
            kind: StateKind::UsageLimit,
            until: Some(At::from_unix(Duration::from_secs(65_520))),
            ..State::of(StateKind::UsageLimit)
        },
        orchestrator: None,
        title: Some("lid conversion".into()),
    }
}

type Reply<T> = BoxFuture<'static, worker_ports::Reply<T>>;

impl PersonKeeper for Keeper {
    fn open_worker(&self, call: CallId, asked: OpenWorker) -> Reply<Started> {
        let one_off = asked
            .one_off
            .as_ref()
            .map_or_else(String::new, |text| format!(" one-off {text:?}"));
        let noted = self.note(format!(
            "open {call} {} {:?} {:?}{one_off}",
            asked.role, asked.title, asked.directory
        ));
        let refusal = self.refuse_open.lock().unwrap().clone();
        Box::pin(async move {
            noted?;
            refusal.map_or(Ok(started()), |r| Err(r.into()))
        })
    }
    fn resume_worker(&self, call: CallId, asked: worker_ports::ResumeWorker) -> Reply<Started> {
        let noted = self.note(format!("resume {call} {}", asked.worker));
        Box::pin(async move { noted.map(|()| started()) })
    }
    fn send(&self, call: CallId, asked: SendTo) -> Reply<Sent> {
        let noted = self.note(format!(
            "send {call} {} {:?} {}",
            asked.worker, asked.way, asked.text
        ));
        Box::pin(async move {
            noted.map(|()| Sent {
                message: worker_ports::MessageId::from("m1"),
                resumed: true,
            })
        })
    }
    fn observe_library(
        &self,
        call: CallId,
        library: String,
        files: Vec<worker_ports::LibraryFile>,
    ) -> Reply<worker_ports::LibraryObserved> {
        let noted = self.note(format!("observe {call} {library} {}", files.len()));
        Box::pin(async move { noted.map(|()| worker_ports::LibraryObserved { found: 2 }) })
    }
    fn record_library_change(
        &self,
        call: CallId,
        library: String,
        change: String,
        files: Vec<worker_ports::LibraryChange>,
    ) -> Reply<worker_ports::LibraryChangeRecorded> {
        let noted = self.note(format!(
            "record {call} {library} {change} {}",
            files
                .iter()
                .map(|f| f.file.as_str())
                .collect::<Vec<_>>()
                .join(",")
        ));
        Box::pin(
            async move { noted.map(|()| worker_ports::LibraryChangeRecorded { recorded: true }) },
        )
    }
    fn stop_worker(&self, call: CallId, worker: WorkerName) -> Reply<Stopped> {
        let noted = self.note(format!("stop {call} {worker}"));
        Box::pin(async move { noted.map(|()| Stopped { had_run: true }) })
    }
    fn clear_worker(&self, call: CallId, worker: WorkerName) -> Reply<Cleared> {
        let noted = self.note(format!("clear {call} {worker}"));
        Box::pin(async move {
            noted.map(|()| Cleared {
                had_run: true,
                waits: false,
            })
        })
    }
    fn close_worker(&self, call: CallId, worker: WorkerName) -> Reply<Closed> {
        let noted = self.note(format!("close {call} {worker}"));
        Box::pin(async move {
            noted.map(|()| Closed {
                worker,
                kept_worktree: Some("/trees/x".into()),
                kept_ignored: vec!["deploy.key".into()],
                not_removed: None,
                children: Vec::new(),
            })
        })
    }
    fn close_worker_with_children(&self, call: CallId, worker: WorkerName) -> Reply<Closed> {
        let noted = self.note(format!("close-with-children {call} {worker}"));
        Box::pin(async move {
            noted.map(|()| Closed {
                worker,
                kept_worktree: None,
                kept_ignored: Vec::new(),
                not_removed: None,
                children: vec![worker_ports::ClosedChild {
                    worker: "brisk-copper-moth".into(),
                    kept_worktree: Some("/trees/c".into()),
                    kept_ignored: vec!["a.key".into(), "b.key".into()],
                    not_removed: None,
                }],
            })
        })
    }
    fn list_workers(&self) -> Reply<Vec<WorkerRow>> {
        let noted = self.note("list".into());
        Box::pin(async move { noted.map(|()| vec![row()]) })
    }
    fn show_worker(&self, worker: WorkerName) -> Reply<WorkerDetail> {
        let noted = self.note(format!("show {worker}"));
        Box::pin(async move {
            noted?;
            Err(Refusal::NoSuchWorker {
                worker: worker.to_string(),
            }
            .into())
        })
    }
    fn transcript(&self, worker: WorkerName) -> Reply<worker_ports::Transcript> {
        let noted = self.note(format!("transcript {worker}"));
        Box::pin(async move { noted.map(|()| worker_ports::Transcript::default()) })
    }
    fn watch(
        &self,
        worker: WorkerName,
        cursor: worker_ports::WatchCursor,
    ) -> Reply<worker_ports::Watched> {
        let noted = self.note(format!(
            "watch {worker} {} {} {} {}",
            cursor.begun, cursor.after, cursor.turn, cursor.offset
        ));
        Box::pin(async move {
            noted?;
            Ok(worker_ports::Watched {
                items: vec![
                    worker_ports::WatchItem::Piece("one".into()),
                    worker_ports::WatchItem::Turn {
                        how: worker_ports::TurnHow::Cut,
                        text: "one".into(),
                        shown: true,
                    },
                    worker_ports::WatchItem::Closed,
                ],
                cursor: worker_ports::WatchCursor {
                    begun: true,
                    after: 4,
                    run: "r.1".into(),
                    turn: 2,
                    offset: 3,
                    check: 0,
                },
            })
        })
    }
    fn wait_stopped(&self, worker: WorkerName) -> Reply<bool> {
        let noted = self.note(format!("wait {worker}"));
        Box::pin(async move { noted.map(|()| true) })
    }
    fn list_inbox(&self, _: bool) -> Reply<Vec<Entry>> {
        let noted = self.note("inbox".into());
        Box::pin(async move { noted.map(|()| Vec::new()) })
    }
    fn show_entry(&self, name: String) -> Reply<EntryDetail> {
        let noted = self.note(format!("entry {name}"));
        Box::pin(async move {
            noted?;
            Err(Refusal::WrongKind {
                entry: name,
                kinds: vec![EntryKind::MayBeLost],
            }
            .into())
        })
    }
    fn answer_entry(&self, call: CallId, name: String, answer: String) -> Reply<EntryDone> {
        let noted = self.note(format!("answer {call} {name} {answer}"));
        Box::pin(async move {
            noted.map(|()| EntryDone {
                name,
                waits: true,
                late: false,
            })
        })
    }
    fn resend_entry(&self, call: CallId, name: String) -> Reply<EntryDone> {
        let noted = self.note(format!("resend {call} {name}"));
        Box::pin(async move {
            noted.map(|()| EntryDone {
                name,
                waits: false,
                late: false,
            })
        })
    }
    fn dismiss_entry(&self, call: CallId, name: String) -> Reply<EntryDone> {
        let noted = self.note(format!("dismiss {call} {name}"));
        Box::pin(async move {
            noted.map(|()| EntryDone {
                name,
                waits: false,
                late: true,
            })
        })
    }
    fn stop_daemon(&self, call: CallId, with_agents: bool) -> Reply<DaemonStopped> {
        let noted = self.note(format!("stop-daemon {call} {with_agents}"));
        Box::pin(async move {
            noted.map(|()| DaemonStopped {
                ended: 2,
                running: 1,
            })
        })
    }
    fn settings(&self) -> Reply<Vec<Setting>> {
        let noted = self.note("settings".into());
        Box::pin(async move {
            noted.map(|()| {
                vec![
                    Setting {
                        name: "ask.wait".into(),
                        value: SettingValue::Time(Duration::from_secs(300)),
                        file: None,
                    },
                    Setting {
                        name: "allow_prompts_off_on_host".into(),
                        value: SettingValue::Flag(true),
                        file: Some("/data/config.json".into()),
                    },
                ]
            })
        })
    }
}

/// The agent's keeper: it answers nothing, and the test asks that nothing reached it.
struct Silent;
impl DoorKeeper for Silent {
    fn report(
        &self,
        _: CallId,
        _: String,
        _: Vec<u8>,
    ) -> BoxFuture<'_, Result<Vec<u8>, DoorError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn ask(
        &self,
        _: CallId,
        _: String,
        _: Vec<u8>,
        _: Vec<String>,
    ) -> BoxFuture<'_, Result<worker_ports::AskAnswer, DoorError>> {
        Box::pin(async { Err(DoorError::new("none")) })
    }
    fn tool(
        &self,
        _: CallId,
        _: worker_ports::Tool,
    ) -> BoxFuture<'_, Result<worker_ports::ToolAnswer, DoorError>> {
        Box::pin(async { Err(DoorError::new("none")) })
    }
}

struct Served {
    server: LocalServer,
    cert: PublicCert,
}

/// The daemon's local server with the person's service, under the key `key`.
async fn serve(keeper: &Arc<Keeper>, key: &Token) -> Served {
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let identity = local_tls::mint(
        &CertNames::dialing(loopback),
        SystemTime::now(),
        Duration::from_secs(3600),
    )
    .unwrap();
    let cert = identity.public().clone();
    let server = LocalServer::builder(
        SocketAddr::new(loopback, 0),
        identity,
        DigestVerifier::new(key.digest()),
    )
    .add_service(person_door(Arc::clone(keeper) as Arc<dyn PersonKeeper>))
    .serve()
    .await
    .unwrap();
    Served { server, cert }
}

type Interceptor = Box<dyn FnMut(Request<()>) -> Result<Request<()>, Status> + Send>;

fn interceptor(key: &Token) -> Interceptor {
    let value: MetadataValue<Ascii> = format!("Bearer {}", key.to_text().as_str())
        .parse()
        .unwrap();
    Box::new(move |mut r: Request<()>| {
        r.metadata_mut().insert("authorization", value.clone());
        Ok(r)
    })
}

async fn channel(served: &Served) -> Channel {
    pinned_channel(
        &format!("https://{}", served.server.local_addr()),
        &served.cert,
        Duration::from_secs(5),
        Keepalive::default(),
    )
    .await
    .unwrap()
}

async fn person(
    served: &Served,
    key: &Token,
) -> PersonDoorClient<InterceptedService<Channel, Interceptor>> {
    PersonDoorClient::with_interceptor(channel(served).await, interceptor(key))
}

fn key(byte: u8) -> Token {
    Token::from_bytes([byte; 32])
}

#[tokio::test(flavor = "multi_thread")]
async fn a_one_off_request_reaches_the_keeper_with_its_text_and_a_worker_that_is_no_one_off_has_none(
) {
    let keeper = Arc::new(Keeper::default());
    let served = serve(&keeper, &key(1)).await;
    let mut client = person(&served, &key(1)).await;
    for (one_off, text) in [
        (true, "check the tests"),
        (false, "ignored without the flag"),
    ] {
        client
            .open_worker(wire::OpenWorkerRequest {
                call_id: "c-1".into(),
                role: "developer".into(),
                directory: "/work".into(),
                one_off,
                text: text.into(),
                ..wire::OpenWorkerRequest::default()
            })
            .await
            .unwrap();
    }
    assert_eq!(
        keeper.asked(),
        vec![
            "open c-1 developer None \"/work\" one-off \"check the tests\"",
            "open c-1 developer None \"/work\"",
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_that_changes_something_reaches_the_keeper_with_the_id_the_client_made() {
    let keeper = Arc::new(Keeper::default());
    let served = serve(&keeper, &key(1)).await;
    let mut client = person(&served, &key(1)).await;
    client
        .open_worker(wire::OpenWorkerRequest {
            call_id: "c-1".into(),
            role: "developer".into(),
            title: "lid conversion".into(),
            directory: "/work".into(),
            ..wire::OpenWorkerRequest::default()
        })
        .await
        .unwrap();
    client
        .send_to_worker(wire::SendRequest {
            call_id: "m1".into(),
            worker: "amber-quiet-heron".into(),
            way: agent::Way::Steer as i32,
            text: "check".into(),
        })
        .await
        .unwrap();
    client
        .stop_worker(wire::StopWorkerRequest {
            call_id: "c-3".into(),
            worker: "amber-quiet-heron".into(),
        })
        .await
        .unwrap();
    client
        .answer_entry(wire::AnswerEntryRequest {
            call_id: "c-4".into(),
            name: "calm-amber-otter".into(),
            answer: "allow-once".into(),
        })
        .await
        .unwrap();
    client
        .stop_daemon(wire::StopDaemonRequest {
            call_id: "c-5".into(),
            with_agents: true,
        })
        .await
        .unwrap();
    assert_eq!(
        keeper.asked(),
        vec![
            "open c-1 developer Some(\"lid conversion\") \"/work\"",
            "send m1 amber-quiet-heron Steer check",
            "stop c-3 amber-quiet-heron",
            "answer c-4 calm-amber-otter allow-once",
            "stop-daemon c-5 true",
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_answer_to_an_opening_holds_all_the_runner_needs() {
    let keeper = Arc::new(Keeper::default());
    let served = serve(&keeper, &key(1)).await;
    let mut client = person(&served, &key(1)).await;
    let answer = client
        .open_worker(wire::OpenWorkerRequest {
            call_id: "c-1".into(),
            role: "developer".into(),
            title: String::new(),
            directory: "/work".into(),
            ..wire::OpenWorkerRequest::default()
        })
        .await
        .unwrap()
        .into_inner();
    let Some(wire::open_worker_answer::Answer::Started(started)) = answer.answer else {
        panic!("no opening: {answer:?}");
    };
    assert!(started.prompts_off);
    assert_eq!(started.notes, ["the project is not trusted"]);
    assert_eq!(
        (started.worker.as_str(), started.run.as_str()),
        ("amber-quiet-heron", "run-1")
    );
    let order = started.order.unwrap();
    assert_eq!(order.guidance, "be brief");
    assert_eq!(order.directory, "/work");
    assert_eq!(order.conversation, "");
    let loadout = order.loadout.unwrap();
    assert_eq!(
        (
            loadout.role.as_str(),
            loadout.program.as_str(),
            loadout.model.as_str(),
            loadout.effort.as_str()
        ),
        ("developer", "/bin/agent", "m", "high")
    );
    assert_eq!(loadout.place, wire::Place::Host as i32);
    // No title was given: the keeper heard none.
    assert_eq!(keeper.asked(), vec!["open c-1 developer None \"/work\""]);
}

/// A refusal goes out as its reason and the names, and is an answer, not a failure of the call.
#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_is_a_typed_answer_with_the_names_a_sentence_needs() {
    let keeper = Arc::new(Keeper::default());
    *keeper.refuse_open.lock().unwrap() = Some(Refusal::NoSuchRole {
        role: "plan".into(),
        roles: vec!["developer".into(), "planner".into()],
    });
    let served = serve(&keeper, &key(1)).await;
    let mut client = person(&served, &key(1)).await;
    let answer = client
        .open_worker(wire::OpenWorkerRequest {
            call_id: "c-1".into(),
            role: "plan".into(),
            title: String::new(),
            directory: "/work".into(),
            ..wire::OpenWorkerRequest::default()
        })
        .await
        .unwrap()
        .into_inner();
    let Some(wire::open_worker_answer::Answer::Refused(refused)) = answer.answer else {
        panic!("not refused: {answer:?}");
    };
    assert_eq!(refused.reason, wire::Reason::NoSuchRole as i32);
    assert_eq!(refused.role, "plan");
    assert_eq!(refused.roles, vec!["developer", "planner"]);

    let shown = client
        .show_worker(wire::ShowWorkerRequest {
            worker: "x-y".into(),
        })
        .await
        .unwrap()
        .into_inner();
    let Some(wire::show_worker_answer::Answer::Refused(refused)) = shown.answer else {
        panic!("not refused");
    };
    assert_eq!(
        (refused.reason, refused.worker.as_str()),
        (wire::Reason::NoSuchWorker as i32, "x-y")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn lists_settings_and_the_state_of_a_worker_are_typed_and_carry_times() {
    let keeper = Arc::new(Keeper::default());
    let served = serve(&keeper, &key(1)).await;
    let mut client = person(&served, &key(1)).await;
    let workers = client
        .list_workers(wire::ListWorkersRequest {})
        .await
        .unwrap()
        .into_inner()
        .workers;
    let state = workers[0].state.unwrap();
    assert_eq!(state.kind, wire::StateKind::StateUsageLimit as i32);
    assert_eq!(state.until.unwrap().seconds, 65_520);
    assert_eq!(workers[0].title, "lid conversion");
    assert_eq!(workers[0].orchestrator, "");

    let settings = client
        .show_settings(wire::ShowSettingsRequest {})
        .await
        .unwrap()
        .into_inner();
    let Some(wire::show_settings_answer::Answer::Settings(settings)) = settings.answer else {
        panic!("no settings");
    };
    assert_eq!(settings.settings[0].file, "");
    assert_eq!(
        settings.settings[0].value,
        Some(wire::setting::Value::Time(prost_types::Duration {
            seconds: 300,
            nanos: 0
        }))
    );
    assert_eq!(
        settings.settings[1].value,
        Some(wire::setting::Value::Flag(true))
    );
    assert_eq!(settings.settings[1].file, "/data/config.json");
}

/// The keeper cannot answer now: the call fails as one that is repeated, and repeated under the same id it
/// reaches the keeper under that id again, which the keeper holds to be one call.
#[tokio::test(flavor = "multi_thread")]
async fn a_call_the_keeper_cannot_answer_now_is_unavailable_and_repeats_under_its_id() {
    let keeper = Arc::new(Keeper::default());
    *keeper.fail.lock().unwrap() = 1;
    let served = serve(&keeper, &key(1)).await;
    let mut client = person(&served, &key(1)).await;
    let request = wire::CloseWorkerRequest {
        call_id: "c-9".into(),
        worker: "amber-quiet-heron".into(),
        with_children: false,
    };
    let first = client.close_worker(request.clone()).await.unwrap_err();
    assert_eq!(first.code(), Code::Unavailable);
    let second = client.close_worker(request).await.unwrap().into_inner();
    assert!(
        matches!(second.answer, Some(wire::close_worker_answer::Answer::Closed(c)) if c.kept_worktree == "/trees/x" && c.kept_ignored == ["deploy.key"])
    );
    assert_eq!(
        keeper.asked(),
        vec!["close c-9 amber-quiet-heron", "close c-9 amber-quiet-heron"]
    );
}

/// A close that asks for the children too reaches the keeper's other call, and the answer names each child it closed.
#[tokio::test(flavor = "multi_thread")]
async fn a_close_with_children_reaches_the_keepers_close_with_children_and_names_the_children() {
    let keeper = Arc::new(Keeper::default());
    let served = serve(&keeper, &key(1)).await;
    let mut client = person(&served, &key(1)).await;
    let answer = client
        .close_worker(wire::CloseWorkerRequest {
            call_id: "c-1".into(),
            worker: "amber-quiet-heron".into(),
            with_children: true,
        })
        .await
        .unwrap()
        .into_inner();
    let Some(wire::close_worker_answer::Answer::Closed(closed)) = answer.answer else {
        panic!("{answer:?}")
    };
    assert_eq!(closed.children.len(), 1);
    assert_eq!(closed.children[0].worker, "brisk-copper-moth");
    assert_eq!(closed.children[0].kept_worktree, "/trees/c");
    assert_eq!(closed.children[0].kept_ignored, ["a.key", "b.key"]);
    assert_eq!(
        keeper.asked(),
        vec!["close-with-children c-1 amber-quiet-heron"]
    );
}

/// A refusal for open children names them.
#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_for_open_children_carries_their_names() {
    let refused = refused(Refusal::HasOpenChildren {
        worker: "amber-quiet-heron".into(),
        children: vec!["brisk-copper-moth".into(), "quiet-silver-fern".into()],
    });
    assert_eq!(refused.reason, wire::Reason::HasOpenChildren as i32);
    assert_eq!(refused.worker, "amber-quiet-heron");
    assert_eq!(refused.children, ["brisk-copper-moth", "quiet-silver-fern"]);
}

/// A call that changes something with no call id is wrong, and nothing of it reaches the keeper.
#[tokio::test(flavor = "multi_thread")]
async fn a_call_that_changes_something_without_an_id_is_refused_before_the_keeper() {
    let keeper = Arc::new(Keeper::default());
    let served = serve(&keeper, &key(1)).await;
    let mut client = person(&served, &key(1)).await;
    let status = client
        .stop_worker(wire::StopWorkerRequest {
            call_id: String::new(),
            worker: "a-b".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(status.code(), Code::InvalidArgument);
    let status = client
        .send_to_worker(wire::SendRequest {
            call_id: "m".into(),
            worker: "a-b".into(),
            way: 99,
            text: "x".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(status.code(), Code::InvalidArgument);
    assert_eq!(keeper.asked(), Vec::<String>::new());
}

// --- two services, two keys ----------------------------------------------------------------------------------------------------

/// The agent's key, shown to the person's service, reaches nothing: the same bare refusal as a key of nobody.
#[tokio::test(flavor = "multi_thread")]
async fn no_call_of_the_person_is_reachable_with_the_agents_key() {
    let keeper = Arc::new(Keeper::default());
    let served = serve(&keeper, &key(1)).await;
    let agents_key = key(2);
    let mut client = person(&served, &agents_key).await;
    let refused = [
        client
            .list_workers(wire::ListWorkersRequest {})
            .await
            .unwrap_err(),
        client
            .stop_worker(wire::StopWorkerRequest {
                call_id: "c".into(),
                worker: "a-b".into(),
            })
            .await
            .unwrap_err(),
        client
            .stop_daemon(wire::StopDaemonRequest {
                call_id: "c".into(),
                with_agents: true,
            })
            .await
            .unwrap_err(),
        client
            .show_settings(wire::ShowSettingsRequest {})
            .await
            .unwrap_err(),
        // RUN-PLACE-004: nothing that answers an ask, or looks at the inbox, is open to the agent's key.
        client
            .answer_entry(wire::AnswerEntryRequest {
                call_id: "c".into(),
                name: "calm-amber-otter".into(),
                answer: "allow-once".into(),
            })
            .await
            .unwrap_err(),
        client
            .show_entry(wire::ShowEntryRequest {
                name: "calm-amber-otter".into(),
            })
            .await
            .unwrap_err(),
        client
            .list_inbox(wire::ListInboxRequest { ended: true })
            .await
            .unwrap_err(),
        client
            .dismiss_entry(wire::DismissEntryRequest {
                call_id: "c".into(),
                name: "calm-amber-otter".into(),
            })
            .await
            .unwrap_err(),
    ];
    for status in refused {
        assert_eq!(status.code(), Code::Unauthenticated);
    }
    assert_eq!(keeper.asked(), Vec::<String>::new());
}

/// The person's key, shown to an agent's door, reaches nothing of it.
#[tokio::test(flavor = "multi_thread")]
async fn no_call_of_the_agent_is_reachable_with_the_persons_key() {
    let door = crate::open(
        Arc::new(Silent),
        crate::DoorSetup::new([2; 32], SystemTime::now()),
    )
    .await
    .unwrap();
    let record: local_record::Record = local_record::Record::decode(&door.record()).unwrap();
    let channel = pinned_channel(
        &record.endpoint.url(),
        &record.cert,
        Duration::from_secs(5),
        Keepalive::default(),
    )
    .await
    .unwrap();
    let mut agent = AgentDoorClient::with_interceptor(channel, interceptor(&key(1)));
    let status = agent
        .report(agent::ReportRequest {
            call_id: "c".into(),
            event: "Stop".into(),
            input: Vec::new(),
        })
        .await
        .unwrap_err();
    assert_eq!(status.code(), Code::Unauthenticated);
}

/// Even the right key of the person's service finds no call of the agent's there, nor the other way round: the services are
/// two, and a method of the one is not a path of the other.
#[tokio::test(flavor = "multi_thread")]
async fn the_persons_server_has_no_call_of_the_agent_even_under_its_own_key() {
    let keeper = Arc::new(Keeper::default());
    let served = serve(&keeper, &key(1)).await;
    let mut agent = AgentDoorClient::with_interceptor(channel(&served).await, interceptor(&key(1)));
    let status = agent
        .report(agent::ReportRequest {
            call_id: "c".into(),
            event: "Stop".into(),
            input: Vec::new(),
        })
        .await
        .unwrap_err();
    assert_eq!(status.code(), Code::Unimplemented);
    assert_eq!(keeper.asked(), Vec::<String>::new());
}

/// A watch is one call that carries the watcher's cursor to the keeper and brings back what came after it, with the cursor to go on from.
#[tokio::test(flavor = "multi_thread")]
async fn a_watch_carries_the_cursor_and_brings_back_items_and_the_next_cursor() {
    let keeper = Arc::new(Keeper::default());
    let served = serve(&keeper, &key(1)).await;
    let mut client = person(&served, &key(1)).await;
    let answer = client
        .watch_worker(wire::WatchRequest {
            worker: "amber-quiet-heron".into(),
            cursor: Some(wire::WatchCursor {
                begun: true,
                after: 1,
                run: "r.1".into(),
                turn: 2,
                offset: 1,
                check: 0,
            }),
        })
        .await
        .unwrap()
        .into_inner();
    let Some(wire::watch_answer::Answer::Watched(watched)) = answer.answer else {
        panic!("a watch is answered with what it brings: {answer:?}");
    };
    let kinds: Vec<&str> = watched
        .items
        .iter()
        .map(|i| match &i.item {
            Some(wire::watch_item::Item::Piece(_)) => "piece",
            Some(wire::watch_item::Item::Turn(t)) if t.shown => "turn shown",
            Some(wire::watch_item::Item::Turn(_)) => "turn",
            Some(wire::watch_item::Item::Closed(_)) => "closed",
            Some(wire::watch_item::Item::Left(_)) => "left",
            None => "none",
        })
        .collect();
    assert_eq!(kinds, ["piece", "turn shown", "closed"]);
    let cursor = watched.cursor.unwrap();
    assert_eq!((cursor.after, cursor.turn, cursor.offset), (4, 2, 3));
    assert!(keeper
        .asked
        .lock()
        .unwrap()
        .contains(&"watch amber-quiet-heron true 1 2 1".to_owned()));
}

/// What a command tells of a library goes through the door as ids and paths, under the call's id, and what the keeper answers comes back.
#[tokio::test(flavor = "multi_thread")]
async fn a_look_at_a_library_and_a_change_are_passed_to_the_keeper_under_their_ids() {
    let keeper = Arc::new(Keeper::default());
    let served = serve(&keeper, &key(1)).await;
    let mut client = person(&served, &key(1)).await;

    let looked = client
        .observe_library(wire::ObserveLibraryRequest {
            call_id: "c1".into(),
            library: "/work/.ctxloom".into(),
            files: vec![wire::LibraryFile {
                path: "config.yaml".into(),
                id: "abc".into(),
            }],
        })
        .await
        .unwrap()
        .into_inner();
    let Some(wire::observe_library_answer::Answer::Done(done)) = looked.answer else {
        panic!("not done");
    };
    assert_eq!(done.found, 2);

    let told = client
        .record_library_change(wire::RecordLibraryChangeRequest {
            call_id: "c2".into(),
            library: "/work/.ctxloom".into(),
            change: "ch1".into(),
            files: vec![wire::LibraryChange {
                file: "config.yaml".into(),
                before: "abc".into(),
                after: "def".into(),
            }],
        })
        .await
        .unwrap()
        .into_inner();
    let Some(wire::record_library_change_answer::Answer::Done(done)) = told.answer else {
        panic!("not done");
    };
    assert!(done.recorded);
    let seen = keeper.asked.lock().unwrap().clone();
    assert!(
        seen.contains(&"observe c1 /work/.ctxloom 1".to_string()),
        "{seen:?}"
    );
    assert!(
        seen.contains(&"record c2 /work/.ctxloom ch1 config.yaml".to_string()),
        "{seen:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_look_with_no_call_id_or_no_library_is_refused_before_it_reaches_the_keeper() {
    let keeper = Arc::new(Keeper::default());
    let served = serve(&keeper, &key(1)).await;
    let mut client = person(&served, &key(1)).await;

    let no_id = client
        .observe_library(wire::ObserveLibraryRequest {
            call_id: String::new(),
            library: "/w".into(),
            files: Vec::new(),
        })
        .await
        .unwrap_err();
    let no_library = client
        .record_library_change(wire::RecordLibraryChangeRequest {
            call_id: "c".into(),
            library: String::new(),
            change: "x".into(),
            files: Vec::new(),
        })
        .await
        .unwrap_err();

    assert_eq!(no_id.code(), tonic::Code::InvalidArgument);
    assert_eq!(no_library.code(), tonic::Code::InvalidArgument);
    assert_eq!(keeper.asked.lock().unwrap().clone(), Vec::<String>::new());
}
