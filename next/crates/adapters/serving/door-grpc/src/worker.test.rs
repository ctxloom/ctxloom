use std::sync::Arc;

use door_proto::workerdoor::v1::worker_answer::Answer;
use door_proto::workerdoor::v1::worker_door_server::WorkerDoor;
use futures::future::BoxFuture;
use futures::StreamExt as _;
use tonic::Request;
use worker_ports::{CallId, WorkerCall, WorkerDone, WorkerFailure, WorkerKeeper};

use super::*;

/// A keeper whose call says something and then waits to be let go before it answers.
struct Speaks {
    go: tokio::sync::Mutex<Option<tokio::sync::oneshot::Receiver<()>>>,
}

impl WorkerKeeper for Speaks {
    fn call(&self, _: CallId, _: WorkerCall) -> BoxFuture<'_, Result<WorkerDone, WorkerFailure>> {
        Box::pin(async { Ok(WorkerDone::default()) })
    }

    fn call_saying(
        &self,
        _: CallId,
        _: WorkerCall,
        say: futures::channel::mpsc::UnboundedSender<String>,
    ) -> BoxFuture<'_, Result<WorkerDone, WorkerFailure>> {
        Box::pin(async move {
            let _ = say.unbounded_send("the run before is being cleaned up".to_owned());
            let go = self.go.lock().await.take().expect("one call");
            let _ = go.await;
            Ok(WorkerDone {
                worker: "calm-newt".to_owned(),
                ..WorkerDone::default()
            })
        })
    }
}

#[tokio::test]
async fn a_note_that_the_call_says_while_it_waits_comes_before_its_answer() {
    let (go, release) = tokio::sync::oneshot::channel();
    let service = WorkerService {
        keeper: Arc::new(Speaks {
            go: tokio::sync::Mutex::new(Some(release)),
        }),
    };
    let mut stream = service
        .resume_worker(Request::new(wire::ResumeWorkerRequest {
            call_id: "c".to_owned(),
            worker: "calm-newt".to_owned(),
            may_miss: false,
        }))
        .await
        .expect("a stream")
        .into_inner();
    let first = tokio::time::timeout(std::time::Duration::from_secs(5), stream.next())
        .await
        .expect("it speaks while the call waits")
        .expect("a message")
        .expect("not an error");
    assert!(
        matches!(&first.answer, Some(Answer::Said(note)) if note.contains("being cleaned up")),
        "{first:?}"
    );
    let _ = go.send(());
    let second = stream
        .next()
        .await
        .expect("the answer")
        .expect("not an error");
    assert!(
        matches!(&second.answer, Some(Answer::Done(d)) if d.worker == "calm-newt"),
        "{second:?}"
    );
}
