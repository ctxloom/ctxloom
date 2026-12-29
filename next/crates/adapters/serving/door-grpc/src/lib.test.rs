use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use coded_diagnostic::catalog::check;
use door_proto::agent::v1 as wire;
use door_proto::agent::v1::agent_door_client::AgentDoorClient;
use futures::future::BoxFuture;
use local_dial::pinned_channel;
use local_record::{Keepalive, Record};
use tonic::metadata::{Ascii, MetadataValue};
use tonic::service::interceptor::InterceptedService;
use tonic::transport::Channel;
use tonic::{Code, Request, Status};
use worker_ports::{
    AskAnswer, CallId, DoorError, DoorKeeper, MessageId, Tool, ToolAnswer, Way, WorkerInfo,
    WorkerName,
};

use super::*;

/// What the keeper was asked, in order, as `kind call-id detail`.
#[derive(Default)]
struct Keeper {
    asked: Mutex<Vec<String>>,
    /// How many of the next calls fail with a `DoorError`, as a call whose answer is lost does.
    fail: Mutex<usize>,
    answer: Mutex<Option<ToolAnswer>>,
}

impl Keeper {
    fn note(&self, line: String) -> Result<(), DoorError> {
        self.asked.lock().unwrap().push(line);
        let mut fail = self.fail.lock().unwrap();
        if *fail > 0 {
            *fail -= 1;
            return Err(DoorError::new("the run is not recorded yet"));
        }
        Ok(())
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

impl DoorKeeper for Keeper {
    fn report(
        &self,
        call: CallId,
        event: String,
        input: Vec<u8>,
    ) -> BoxFuture<'_, Result<Vec<u8>, DoorError>> {
        let noted = self.note(format!("report {call} {event} {}", input.len()));
        Box::pin(async move { noted.map(|()| b"hook says".to_vec()) })
    }

    fn ask(
        &self,
        call: CallId,
        tool: String,
        input: Vec<u8>,
        _options: Vec<String>,
    ) -> BoxFuture<'_, Result<AskAnswer, DoorError>> {
        let noted = self.note(format!("ask {call} {tool}"));
        Box::pin(async move {
            noted.map(|()| AskAnswer::Allowed {
                input,
                option: "allow-once".into(),
            })
        })
    }

    fn tool(&self, call: CallId, tool: Tool) -> BoxFuture<'_, Result<ToolAnswer, DoorError>> {
        let noted = self.note(format!("tool {call} {tool:?}"));
        let answer = self.answer.lock().unwrap().clone();
        Box::pin(async move {
            noted.map(|()| {
                answer.unwrap_or(ToolAnswer::Workers(vec![WorkerInfo {
                    name: "brave-otter".into(),
                    role: "developer".into(),
                    orchestrator: "amber-quiet-heron".into(),
                    state: "open".into(),
                }]))
            })
        })
    }
}

type Interceptor = Box<dyn FnMut(Request<()>) -> Result<Request<()>, Status> + Send>;
type Wired = AgentDoorClient<InterceptedService<Channel, Interceptor>>;

async fn open_door(keeper: &Arc<Keeper>, byte: u8) -> RunningDoor {
    open(
        Arc::clone(keeper) as Arc<dyn DoorKeeper>,
        DoorSetup::new([byte; 32], SystemTime::now()),
    )
    .await
    .unwrap()
}

/// A client as the real one is made: from the record of the door, which `shown` replaces the key of.
async fn dial(door: &RunningDoor, shown: Option<&str>) -> Wired {
    let record: Record = Record::decode(&door.record()).unwrap();
    let channel = pinned_channel(
        &record.endpoint.url(),
        &record.cert,
        Duration::from_secs(5),
        Keepalive::default(),
    )
    .await
    .unwrap();
    let value: Option<MetadataValue<Ascii>> = shown.map(|s| s.parse().unwrap());
    let interceptor: Interceptor = Box::new(move |mut r: Request<()>| {
        if let Some(v) = &value {
            r.metadata_mut().insert("authorization", v.clone());
        }
        Ok(r)
    });
    AgentDoorClient::with_interceptor(channel, interceptor)
}

fn bearer(door: &RunningDoor) -> String {
    format!("Bearer {}", door.address().expose_key())
}

fn tool_call(call: &str, tool: wire::tool_request::Tool) -> wire::ToolRequest {
    wire::ToolRequest {
        call_id: call.into(),
        tool: Some(tool),
    }
}

/// Every error has a message that uses exactly its args, and every message has an error.
#[test]
fn the_catalog_has_a_message_for_every_error_and_no_other() {
    assert_eq!(check(EN_US.0, EN_US.1, &diagnostic_samples()), vec![]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_report_reaches_the_keeper_with_its_call_id_and_the_hooks_own_words() {
    let keeper = Arc::new(Keeper::default());
    let door = open_door(&keeper, 1).await;
    let mut client = dial(&door, Some(&bearer(&door))).await;
    let answered = client
        .report(wire::ReportRequest {
            call_id: "c-1".into(),
            event: "Stop".into(),
            input: br#"{"a":1}"#.to_vec(),
        })
        .await
        .unwrap()
        .into_inner();
    assert_eq!(answered.output, b"hook says");
    assert_eq!(keeper.asked(), vec!["report c-1 Stop 7"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ask_is_answered_as_the_keeper_answered_it() {
    let keeper = Arc::new(Keeper::default());
    let door = open_door(&keeper, 1).await;
    let mut client = dial(&door, Some(&bearer(&door))).await;
    let answered = client
        .ask_permission(wire::AskRequest {
            options: vec![],
            call_id: "c-2".into(),
            tool: "Bash".into(),
            input: b"{}".to_vec(),
        })
        .await
        .unwrap()
        .into_inner();
    assert_eq!(
        answered.answer,
        Some(wire::ask_answer::Answer::Allowed(
            wire::ask_answer::Allowed {
                input: b"{}".to_vec(),
                option: "allow-once".into()
            }
        ))
    );
}

/// Each tool reaches the keeper as the port's own type, with nothing of the sender in it.
#[tokio::test(flavor = "multi_thread")]
async fn each_tool_reaches_the_keeper_as_the_ports_type() {
    use wire::tool_request::Tool as T;
    let keeper = Arc::new(Keeper::default());
    let door = open_door(&keeper, 1).await;
    let mut client = dial(&door, Some(&bearer(&door))).await;
    let calls = [
        T::LaunchChild(wire::LaunchChild {
            role: "developer".into(),
            task: "fix".into(),
            directory: String::new(),
        }),
        T::SendMessage(wire::SendMessage {
            to: "brave-otter".into(),
            text: "hi".into(),
            way: wire::Way::Urgent as i32,
        }),
        T::SendMessage(wire::SendMessage {
            to: "brave-otter".into(),
            text: "hi".into(),
            way: wire::Way::Unspecified as i32,
        }),
        T::ListWorkers(wire::ListWorkers {}),
        T::StopChild(wire::StopChild {
            worker: "brave-otter".into(),
        }),
        T::CloseChild(wire::CloseChild {
            worker: "brave-otter".into(),
            with_children: true,
        }),
    ];
    for (n, call) in calls.into_iter().enumerate() {
        client
            .use_tool(tool_call(&format!("t-{n}"), call))
            .await
            .unwrap();
    }
    let expected = [
        Tool::LaunchChild {
            role: "developer".into(),
            task: "fix".into(),
            directory: String::new(),
        },
        Tool::SendMessage {
            to: "brave-otter".into(),
            text: "hi".into(),
            way: Way::Urgent,
        },
        Tool::SendMessage {
            to: "brave-otter".into(),
            text: "hi".into(),
            way: Way::Wake,
        },
        Tool::ListWorkers,
        Tool::StopChild {
            worker: "brave-otter".into(),
        },
        Tool::CloseChild {
            worker: "brave-otter".into(),
            with_children: true,
        },
    ];
    let wanted: Vec<String> = expected
        .iter()
        .enumerate()
        .map(|(n, t)| format!("tool t-{n} {t:?}"))
        .collect();
    assert_eq!(keeper.asked(), wanted);
}

/// A child that is not the caller's own is refused by the daemon, and the refusal comes through the answer.
#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_of_a_stop_comes_through_the_answer_with_what_to_do() {
    let keeper = Arc::new(Keeper::default());
    *keeper.answer.lock().unwrap() = Some(ToolAnswer::Refused {
        why: "quiet-silver-fern is not your child".into(),
        what_to_do: "stop only the children you launched".into(),
    });
    let door = open_door(&keeper, 1).await;
    let mut client = dial(&door, Some(&bearer(&door))).await;
    let answered = client
        .use_tool(tool_call(
            "t-1",
            wire::tool_request::Tool::StopChild(wire::StopChild {
                worker: "quiet-silver-fern".into(),
            }),
        ))
        .await
        .unwrap()
        .into_inner();
    assert_eq!(
        answered.answer,
        Some(wire::tool_answer::Answer::Refused(
            wire::tool_answer::Refused {
                why: "quiet-silver-fern is not your child".into(),
                what_to_do: "stop only the children you launched".into()
            }
        ))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_other_answers_of_a_tool_are_told_as_they_are() {
    let keeper = Arc::new(Keeper::default());
    let door = open_door(&keeper, 1).await;
    let mut client = dial(&door, Some(&bearer(&door))).await;
    for (given, expected) in [
        (
            ToolAnswer::Launched {
                worker: "brave-otter".into(),
                notes: vec!["a note".into()],
            },
            wire::tool_answer::Answer::Launched(wire::tool_answer::Launched {
                worker: "brave-otter".into(),
                notes: vec!["a note".into()],
            }),
        ),
        (
            ToolAnswer::Sent {
                message: MessageId::from("m-1"),
            },
            wire::tool_answer::Answer::Sent(wire::tool_answer::Sent {
                message_id: "m-1".into(),
            }),
        ),
        (
            ToolAnswer::Stopped {
                worker: WorkerName::from("brave-otter"),
            },
            wire::tool_answer::Answer::Stopped(wire::tool_answer::Stopped {
                worker: "brave-otter".into(),
            }),
        ),
        (
            ToolAnswer::Closed {
                worker: WorkerName::from("brave-otter"),
                children: vec![WorkerName::from("quiet-silver-fern")],
                kept: vec![worker_ports::KeptTree {
                    worker: WorkerName::from("quiet-silver-fern"),
                    folder: "/trees/quiet-silver-fern".into(),
                    ignored: vec!["deploy.key".into()],
                    not_removed_why: Some("a lock holds it".into()),
                }],
            },
            wire::tool_answer::Answer::Closed(wire::tool_answer::Closed {
                worker: "brave-otter".into(),
                children: vec!["quiet-silver-fern".into()],
                kept: vec![wire::tool_answer::KeptTree {
                    worker: "quiet-silver-fern".into(),
                    folder: "/trees/quiet-silver-fern".into(),
                    ignored: vec!["deploy.key".into()],
                    not_removed_why: "a lock holds it".into(),
                }],
            }),
        ),
    ] {
        *keeper.answer.lock().unwrap() = Some(given);
        let answered = client
            .use_tool(tool_call(
                "t",
                wire::tool_request::Tool::ListWorkers(wire::ListWorkers {}),
            ))
            .await
            .unwrap()
            .into_inner();
        assert_eq!(answered.answer, Some(expected));
    }
}

/// RUN-PLACE-004: a wrong, a missing, a malformed and another run's key all get one and the same
/// answer, and nothing of the call reaches the keeper.
#[tokio::test(flavor = "multi_thread")]
async fn every_key_but_the_runs_own_gets_the_same_answer_before_anything_is_read() {
    let keeper = Arc::new(Keeper::default());
    let other_keeper = Arc::new(Keeper::default());
    let door = open_door(&keeper, 1).await;
    let other = open_door(&other_keeper, 2).await;
    let wrong = format!("Bearer {}", "0".repeat(64));
    let mut answers = Vec::new();
    for shown in [
        None,
        Some(wrong),
        Some("Bearer not-a-key".to_owned()),
        Some("Basic abc".to_owned()),
        Some(bearer(&other)),
    ] {
        let mut client = dial(&door, shown.as_deref()).await;
        // A call whose body could not even be read, and a good one: the gate comes first.
        let status = client
            .use_tool(tool_call(
                "t",
                wire::tool_request::Tool::StopChild(wire::StopChild { worker: "x".into() }),
            ))
            .await
            .unwrap_err();
        let ask = client
            .ask_permission(wire::AskRequest {
                options: vec![],
                call_id: "a".into(),
                tool: "Bash".into(),
                input: vec![],
            })
            .await
            .unwrap_err();
        answers.push((
            status.code(),
            status.message().to_owned(),
            ask.code(),
            ask.message().to_owned(),
        ));
    }
    assert_eq!(answers[0].0, Code::Unauthenticated);
    assert!(answers.iter().all(|a| a == &answers[0]), "{answers:?}");
    assert_eq!(keeper.asked(), Vec::<String>::new());
    assert_eq!(other_keeper.asked(), Vec::<String>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_without_an_id_or_a_name_is_refused_and_not_passed_on() {
    let keeper = Arc::new(Keeper::default());
    let door = open_door(&keeper, 1).await;
    let mut client = dial(&door, Some(&bearer(&door))).await;
    let no_id = client
        .report(wire::ReportRequest {
            call_id: String::new(),
            event: "Stop".into(),
            input: vec![],
        })
        .await
        .unwrap_err();
    let no_worker = client
        .use_tool(tool_call(
            "t",
            wire::tool_request::Tool::StopChild(wire::StopChild {
                worker: String::new(),
            }),
        ))
        .await
        .unwrap_err();
    let no_tool = client
        .use_tool(wire::ToolRequest {
            call_id: "t".into(),
            tool: None,
        })
        .await
        .unwrap_err();
    let bad_way = client
        .use_tool(tool_call(
            "t",
            wire::tool_request::Tool::SendMessage(wire::SendMessage {
                to: "a".into(),
                text: "b".into(),
                way: 42,
            }),
        ))
        .await
        .unwrap_err();
    for status in [&no_id, &no_worker, &no_tool, &bad_way] {
        assert_eq!(status.code(), Code::InvalidArgument);
    }
    assert_eq!(no_id.message(), "door-grpc-missing-call-id");
    assert_eq!(no_worker.message(), "door-grpc-missing-field field=worker");
    assert_eq!(bad_way.message(), "door-grpc-unknown-way value=42");
    assert_eq!(keeper.asked(), Vec::<String>::new());
}

/// RUN-LIFE-001: a call whose answer was lost is repeated under its call id, and the keeper sees the same id twice.
#[tokio::test(flavor = "multi_thread")]
async fn a_call_the_keeper_could_not_answer_is_unavailable_and_the_repeat_has_the_same_id() {
    let keeper = Arc::new(Keeper::default());
    *keeper.fail.lock().unwrap() = 1;
    let door = open_door(&keeper, 1).await;
    let mut client = dial(&door, Some(&bearer(&door))).await;
    let request = wire::ReportRequest {
        call_id: "c-9".into(),
        event: "Stop".into(),
        input: vec![],
    };
    let lost = client.report(request.clone()).await.unwrap_err();
    assert_eq!(lost.code(), Code::Unavailable);
    let repeated = client.report(request).await.unwrap().into_inner();
    assert_eq!(repeated.output, b"hook says");
    assert_eq!(
        keeper.asked(),
        vec!["report c-9 Stop 0", "report c-9 Stop 0"]
    );
}

/// The key is in no `Debug`, no error and no display of the door's own types.
#[tokio::test(flavor = "multi_thread")]
async fn the_key_is_in_no_debug_and_no_error() {
    let keeper = Arc::new(Keeper::default());
    let door = open_door(&keeper, 3).await;
    let key = door.address().expose_key().to_owned();
    assert_eq!(key.len(), 64);
    let setup = DoorSetup::new([3; 32], SystemTime::now());
    let record: Record = Record::decode(&door.record()).unwrap();
    let written = DoorGrpcError::CannotWriteRecord {
        path: "/x".into(),
        ext_err_txt: "denied".into(),
    };
    for text in [
        format!("{door:?}"),
        format!("{:?}", door.address()),
        format!("{setup:?}"),
        format!("{record:?}"),
        written.to_string(),
    ] {
        assert!(!text.contains(&key), "{text}");
    }
}

/// The record a runner writes for its agent is for its owner alone, and holds what a client needs.
#[tokio::test(flavor = "multi_thread")]
async fn the_record_file_is_private_and_holds_the_runs_key() {
    let keeper = Arc::new(Keeper::default());
    let door = open_door(&keeper, 4).await;
    let fs = file_system::Rooted::temp().unwrap();
    let path = std::path::Path::new("/door.json");
    door.write_record(&fs, path).unwrap();
    let bytes = file_system::Fs::read(&fs, path).unwrap();
    let record: Record = Record::decode(&bytes).unwrap();
    assert_eq!(
        record.bearer.to_text().as_str(),
        door.address().expose_key()
    );
    let meta = file_system::Fs::metadata(&fs, path).unwrap();
    assert_eq!(meta.mode, Some(os::Mode::PRIVATE_FILE));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stopped_door_answers_no_more() {
    let keeper = Arc::new(Keeper::default());
    let door = open_door(&keeper, 5).await;
    let mut client = dial(&door, Some(&bearer(&door))).await;
    door.stop_within(Duration::from_secs(1)).await.unwrap();
    let gone = client
        .report(wire::ReportRequest {
            call_id: "c".into(),
            event: "Stop".into(),
            input: vec![],
        })
        .await
        .unwrap_err();
    assert_ne!(gone.code(), Code::Ok);
    assert_eq!(keeper.asked(), Vec::<String>::new());
}
