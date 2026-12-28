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
