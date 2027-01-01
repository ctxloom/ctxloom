use super::*;
use std::sync::Mutex;

#[test]
fn the_run_that_goes_on_is_the_first_of_the_next_session() {
    assert_eq!(
        successor("wren.1.1"),
        Some(("wren.2".to_owned(), "wren.2.1".to_owned()))
    );
    assert_eq!(
        successor("wren.2.4"),
        Some(("wren.3".to_owned(), "wren.3.1".to_owned()))
    );
}

#[test]
fn a_run_of_no_worker_goes_on_nowhere() {
    assert_eq!(successor("call-1.1"), None);
    assert_eq!(successor("wren.x.1"), None);
    assert_eq!(successor(""), None);
}

#[test]
fn the_record_of_the_run_that_goes_on_lies_beside_the_one_before() {
    assert_eq!(
        record_of("/data/doors/wren.1.1.door".as_ref(), "wren.2.1"),
        std::path::PathBuf::from("/data/doors/wren.2.1.door")
    );
}

/// What a run was told, in order, for the tests of what is held between two runs.
#[derive(Default)]
struct Told(Mutex<Vec<String>>);

impl RunRecord for Told {
    fn tell(&self, seen: Seen) -> BoxFuture<'_, Result<(), RecordError>> {
        self.0.lock().unwrap().push(format!("{seen:?}"));
        Box::pin(async { Ok(()) })
    }
}

fn exit() -> Seen {
    Seen::AgentExited {
        code: Some(0),
        signal: None,
        detail: String::new(),
    }
}

fn turn() -> Seen {
    Seen::TurnStarted {
        names: Vec::new(),
        prompt: String::new(),
        joins: false,
    }
}

#[tokio::test]
async fn what_the_body_hears_after_a_clear_is_told_to_the_run_that_goes_on_in_order_and_not_to_the_one_before(
) {
    let (before, after) = (Arc::new(Told::default()), Arc::new(Told::default()));
    let current = Current::new(Arc::clone(&before));
    current.tell(turn()).await.expect("told");
    assert!(
        current.hold().is_some(),
        "the first hold has the run before"
    );
    current.tell(turn()).await.expect("kept");
    current.tell(exit()).await.expect("kept");
    assert_eq!(
        before.0.lock().unwrap().len(),
        1,
        "told to a run that is over"
    );
    assert!(after.0.lock().unwrap().is_empty(), "told before it began");
    current.release(Arc::clone(&after)).await.expect("released");
    let told = after.0.lock().unwrap().clone();
    assert_eq!(told, [format!("{:?}", turn()), format!("{:?}", exit())]);
    current.tell(turn()).await.expect("told");
    assert_eq!(
        after.0.lock().unwrap().len(),
        3,
        "after the release it goes there at once"
    );
    assert_eq!(before.0.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn what_is_heard_after_a_second_clear_is_kept_for_the_run_of_that_clear() {
    let (first, second) = (Arc::new(Told::default()), Arc::new(Told::default()));
    let current = Current::new(Arc::new(Told::default()));
    assert!(current.hold().is_some());
    current.tell(turn()).await.expect("kept");
    assert!(
        current.hold().is_none(),
        "the run before is not the run that is held"
    );
    current.tell(exit()).await.expect("kept");
    current.release(Arc::clone(&first)).await.expect("released");
    assert_eq!(*first.0.lock().unwrap(), [format!("{:?}", turn())]);
    current.tell(turn()).await.expect("kept");
    current
        .release(Arc::clone(&second))
        .await
        .expect("released");
    assert_eq!(
        *second.0.lock().unwrap(),
        [format!("{:?}", exit()), format!("{:?}", turn())]
    );
    assert_eq!(first.0.lock().unwrap().len(), 1);
}
