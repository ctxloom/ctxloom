//! The agent's door as the runner answers it: a tool is the daemon's request under the call's id; a refusal is the agent's
//! answer, in words and with what to do; a daemon that does not answer is the door's failure, which the agent repeats.

use std::sync::{Arc, Mutex};

use super::{HookSink, RunnerDoor};
use futures::future::BoxFuture;
use runner_wire::wire::{
    ChildCleared, ChildClosed, ChildOpened, ChildStopped, ClearChild, CloseChild, OpenChild,
    SendMessage, Sent, StopChild, WorkerInfo, Workers,
};
use runner_wire::{AskError, Refusal, RunnerAsks};
use worker_ports::{CallId, DoorKeeper, Tool, ToolAnswer, Way, WorkerName};

#[derive(Default)]
struct Daemon {
    calls: Mutex<Vec<(String, String)>>,
    refuses: Mutex<Option<AskError>>,
}

impl Daemon {
    fn noted(&self, call: &str, what: &str) -> Result<(), AskError> {
        self.calls
            .lock()
            .unwrap()
            .push((call.to_owned(), what.to_owned()));
        match self.refuses.lock().unwrap().clone() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

impl RunnerAsks for Daemon {
    fn open_child(
        &self,
        call: String,
        ask: OpenChild,
    ) -> BoxFuture<'_, Result<ChildOpened, AskError>> {
        Box::pin(async move {
            self.noted(
                &call,
                &format!("open {} {} {}", ask.role, ask.task, ask.directory),
            )?;
            Ok(ChildOpened {
                worker: "quiet-fox".into(),
                notes: vec!["quiet-fox works in your folder".into()],
            })
        })
    }
    fn send_message(
        &self,
        call: String,
        ask: SendMessage,
    ) -> BoxFuture<'_, Result<Sent, AskError>> {
        Box::pin(async move {
            self.noted(&call, &format!("send {} {} {}", ask.to, ask.text, ask.way))?;
            Ok(Sent {
                message: "m1".into(),
            })
        })
    }
    fn stop_child(
        &self,
        call: String,
        ask: StopChild,
    ) -> BoxFuture<'_, Result<ChildStopped, AskError>> {
        Box::pin(async move {
            self.noted(&call, &format!("stop {}", ask.worker))?;
            Ok(ChildStopped { worker: ask.worker })
        })
    }
    fn clear_child(
        &self,
        call: String,
        ask: ClearChild,
    ) -> BoxFuture<'_, Result<ChildCleared, AskError>> {
        Box::pin(async move {
            self.noted(&call, &format!("clear {}", ask.worker))?;
            Ok(ChildCleared {
                worker: ask.worker,
                waits: false,
            })
        })
    }
    fn close_child(
        &self,
        call: String,
        ask: CloseChild,
    ) -> BoxFuture<'_, Result<ChildClosed, AskError>> {
        Box::pin(async move {
            self.noted(&call, &format!("close {}", ask.worker))?;
            Ok(ChildClosed {
                worker: ask.worker,
                children: Vec::new(),
                kept: Vec::new(),
            })
        })
    }
    fn list_workers(&self) -> BoxFuture<'_, Result<Workers, AskError>> {
        Box::pin(async move {
            self.noted("", "list")?;
            Ok(Workers {
                workers: vec![WorkerInfo {
                    name: "quiet-fox".into(),
                    role: "worker".into(),
                    orchestrator: "amber-quiet-heron".into(),
                    state: "idle".into(),
                }],
            })
        })
    }
}

fn door() -> (RunnerDoor, Arc<Daemon>) {
    let daemon = Arc::new(Daemon::default());
    (RunnerDoor::new(daemon.clone()), daemon)
}

/// Each of the five tools is the daemon's request, under the call's id, with what the agent said and nothing of who says it.
#[tokio::test]
async fn each_tool_is_a_request_to_the_daemon_under_the_calls_id() {
    let (door, daemon) = door();
    let launched = door
        .tool(
            CallId::from("c1"),
            Tool::LaunchChild {
                role: "worker".into(),
                task: "look".into(),
                directory: String::new(),
            },
        )
        .await
        .expect("answered");
    assert_eq!(
        launched,
        ToolAnswer::Launched {
            worker: WorkerName::from("quiet-fox"),
            notes: vec!["quiet-fox works in your folder".into()],
        }
    );
    door.tool(
        CallId::from("c2"),
        Tool::SendMessage {
            to: WorkerName::from("quiet-fox"),
            text: "hi".into(),
            way: Way::Steer,
        },
    )
    .await
    .expect("answered");
    door.tool(
        CallId::from("c3"),
        Tool::StopChild {
            worker: WorkerName::from("quiet-fox"),
        },
    )
    .await
    .expect("answered");
    door.tool(
        CallId::from("c4"),
        Tool::CloseChild {
            worker: WorkerName::from("quiet-fox"),
            with_children: false,
        },
    )
    .await
    .expect("answered");
    let workers = door
        .tool(CallId::from("c5"), Tool::ListWorkers)
        .await
        .expect("answered");
    let ToolAnswer::Workers(workers) = workers else {
        panic!("workers")
    };
    assert_eq!(workers[0].name.as_str(), "quiet-fox");
    let calls = daemon.calls.lock().unwrap().clone();
    assert_eq!(
        calls,
        [
            ("c1".to_owned(), "open worker look ".to_owned()),
            (
                "c2".to_owned(),
                format!(
                    "send quiet-fox hi {}",
                    words_v2::wire::Urgency::Steer as i32
                )
            ),
            ("c3".to_owned(), "stop quiet-fox".to_owned()),
            ("c4".to_owned(), "close quiet-fox".to_owned()),
            (String::new(), "list".to_owned()),
        ]
    );
}

/// The same call, repeated by the agent, reaches the daemon under the same id: the daemon's recognising it is what makes the repeat
/// change nothing twice.
#[tokio::test]
async fn a_repeated_call_is_the_same_request() {
    let (door, daemon) = door();
    for _ in 0..2 {
        door.tool(
            CallId::from("same"),
            Tool::StopChild {
                worker: WorkerName::from("quiet-fox"),
            },
        )
        .await
        .expect("answered");
    }
    let calls = daemon.calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0], calls[1]);
}

/// A worker that is not the caller's child is a refusal that the agent reads, with what to do: not a failure of the door.
#[tokio::test]
async fn a_refusal_of_the_daemon_is_an_answer_with_the_reason_and_what_to_do() {
    let (door, daemon) = door();
    *daemon.refuses.lock().unwrap() = Some(AskError::Refused(Refusal::NotYourChild {
        worker: "quiet-fox".into(),
    }));
    let answer = door
        .tool(
            CallId::from("c1"),
            Tool::StopChild {
                worker: WorkerName::from("quiet-fox"),
            },
        )
        .await
        .expect("answered");
    let ToolAnswer::Refused { why, what_to_do } = answer else {
        panic!("a refusal")
    };
    assert!(
        why.contains("quiet-fox") && why.contains("not a child of yours"),
        "{why}"
    );
    assert!(what_to_do.contains("own children"), "{what_to_do}");
}

/// With the daemon away the door cannot answer now, and says so as its own failure: the agent's call is the same call when it repeats.
#[tokio::test]
async fn with_the_daemon_away_the_door_cannot_answer_now() {
    let (door, daemon) = door();
    *daemon.refuses.lock().unwrap() = Some(AskError::DaemonAway);
    let answer = door
        .tool(
            CallId::from("c1"),
            Tool::LaunchChild {
                role: "worker".into(),
                task: "t".into(),
                directory: String::new(),
            },
        )
        .await;
    assert!(answer.is_err());
}

/// What a hook reports needs nothing of the daemon, and a permission is denied, in words, by a door that has no desk to put it to.
#[tokio::test]
async fn a_hook_is_answered_by_the_runner_and_a_permission_is_denied() {
    let (door, daemon) = door();
    let printed = door
        .report(CallId::from("h"), "Stop".into(), b"{}".to_vec())
        .await
        .expect("answered");
    assert!(printed.is_empty());
    let asked = door
        .ask(CallId::from("a"), "Bash".into(), b"{}".to_vec(), vec![])
        .await
        .expect("answered");
    assert!(matches!(asked, worker_ports::AskAnswer::Denied { .. }));
    assert!(daemon.calls.lock().unwrap().is_empty());
}

/// What a hook reports goes to the sink the runner fills once its agent's body is there, in the order it came; a report before
/// there is a sink is heard by nobody, and is answered all the same.
#[tokio::test]
async fn a_hooks_report_goes_to_the_sink_once_there_is_one() {
    struct Sink(std::sync::Mutex<Vec<(String, String, Vec<u8>)>>);
    impl HookSink for Sink {
        fn heard(
            &self,
            call: CallId,
            event: String,
            payload: Vec<u8>,
        ) -> futures::future::BoxFuture<'static, Vec<u8>> {
            self.0
                .lock()
                .unwrap()
                .push((call.to_string(), event, payload));
            Box::pin(std::future::ready(Vec::new()))
        }
    }
    let (door, _) = door();
    assert_eq!(
        door.report(CallId::from("h0"), "Stop".into(), b"{}".to_vec())
            .await
            .expect("answered"),
        Vec::<u8>::new()
    );
    let sink = Arc::new(Sink(Default::default()));
    assert!(door.hooks().set(sink.clone()).is_ok());
    for (call, event) in [("h1", "SessionStart"), ("h2", "Stop")] {
        let answer = door
            .report(CallId::from(call), event.into(), event.as_bytes().to_vec())
            .await
            .expect("answered");
        assert!(answer.is_empty());
    }
    let heard = sink.0.lock().unwrap().clone();
    assert_eq!(
        heard,
        [
            (
                "h1".to_owned(),
                "SessionStart".to_owned(),
                b"SessionStart".to_vec()
            ),
            ("h2".to_owned(), "Stop".to_owned(), b"Stop".to_vec())
        ]
    );
}
