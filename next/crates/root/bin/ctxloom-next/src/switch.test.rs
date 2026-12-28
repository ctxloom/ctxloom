use std::path::Path;

use futures::poll;

use seat_ports::PersonFailure;

use super::*;

fn interim() -> InterimKeeper {
    InterimKeeper::new(
        Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap()),
        Path::new("/nowhere"),
    )
}

#[tokio::test]
async fn a_call_that_arrives_before_the_daemon_is_given_to_it_when_it_comes() {
    let switch = Switch::waiting(interim(), Duration::from_secs(60));
    let mut waiting = Box::pin(switch.daemon());
    assert!(poll!(&mut waiting).is_pending(), "nothing answers yet");
    let real: Arc<dyn PersonKeeper> = Arc::new(interim());
    switch.fill(Arc::clone(&real));
    let got = waiting.await.expect("the daemon that came");
    assert!(Arc::ptr_eq(&got, &real));
}

#[tokio::test]
async fn a_daemon_that_is_there_is_not_waited_for_and_the_first_one_stays() {
    let switch = Switch::waiting(interim(), Duration::from_secs(60));
    let first: Arc<dyn PersonKeeper> = Arc::new(interim());
    switch.fill(Arc::clone(&first));
    switch.fill(Arc::new(interim()));
    let got = switch.daemon().await.expect("there");
    assert!(Arc::ptr_eq(&got, &first));
    assert!(switch.now().is_some());
}

#[tokio::test]
async fn a_daemon_that_does_not_come_leaves_the_interim_answer() {
    let switch = Switch::waiting(interim(), Duration::from_millis(1));
    assert!(switch.daemon().await.is_none());
    // A bus that never comes: no call is answered with something that is not true.
    let reply = switch.list_seats().await;
    assert!(matches!(reply, Err(PersonFailure::NoBus(_))), "{reply:?}");
    let reply = switch.stop_daemon(CallId::from("x"), false).await;
    assert!(matches!(reply, Err(PersonFailure::NoBus(_))), "{reply:?}");
}

/// A daemon whose bus answers, with no seat: the list is empty, which is then true.
struct Answering(InterimKeeper);

macro_rules! like_interim {
    ($($name:ident($($arg:ident: $ty:ty),*) -> $out:ty;)+) => {
        $(fn $name(&self $(, $arg: $ty)*) -> BoxFuture<'_, Reply<$out>> {
            self.0.$name($($arg),*)
        })+
    };
}

impl PersonKeeper for Answering {
    fn list_seats(&self) -> BoxFuture<'_, Reply<Vec<SeatRow>>> {
        Box::pin(std::future::ready(Ok(Vec::new())))
    }
    like_interim! {
        open_seat(c: CallId, a: OpenSeat) -> Started;
        resume_seat(c: CallId, a: ResumeSeat) -> Started;
        send(c: CallId, a: SendTo) -> Sent;
        stop_seat(c: CallId, s: SeatName) -> Stopped;
        clear_seat(c: CallId, s: SeatName) -> Cleared;
        close_seat(c: CallId, s: SeatName) -> Closed;
        close_seat_with_children(c: CallId, s: SeatName) -> Closed;
        show_seat(s: SeatName) -> SeatDetail;
        transcript(s: SeatName) -> Transcript;
        wait_stopped(s: SeatName) -> bool;
        list_inbox(e: bool) -> Vec<Entry>;
        show_entry(n: String) -> EntryDetail;
        answer_entry(c: CallId, n: String, a: String) -> EntryDone;
        resend_entry(c: CallId, n: String) -> EntryDone;
        dismiss_entry(c: CallId, n: String) -> EntryDone;
        stop_daemon(c: CallId, w: bool) -> DaemonStopped;
        settings() -> Vec<Setting>;
    }
}

/// A bus that is held for a moment: the call that comes meanwhile waits for the daemon and is answered by it, in truth ("no seats" of a
/// new home), and meets no `NoBus` in a normal start. Only a bus that is away for the whole patience is met with it.
#[tokio::test]
async fn a_call_that_comes_while_the_bus_is_held_for_a_moment_gets_the_answer_of_the_daemon_not_no_bus(
) {
    let switch = Arc::new(Switch::waiting(interim(), Duration::from_secs(60)));
    let asking = tokio::spawn({
        let switch = Arc::clone(&switch);
        async move { switch.list_seats().await }
    });
    // The call is in its wait; the bus comes after a moment, and the daemon with it.
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!asking.is_finished(), "waits for the daemon");
    switch.fill(Arc::new(Answering(interim())));
    let rows = asking
        .await
        .expect("a task")
        .expect("answered by the daemon");
    assert!(rows.is_empty());
}
