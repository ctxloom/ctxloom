use std::path::Path;

use futures::poll;

use worker_ports::PersonFailure;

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
    let reply = switch.list_workers().await;
    assert!(matches!(reply, Err(PersonFailure::NoBus(_))), "{reply:?}");
    let reply = switch.stop_daemon(CallId::from("x"), false).await;
    assert!(matches!(reply, Err(PersonFailure::NoBus(_))), "{reply:?}");
}

/// A daemon whose bus answers, with no worker: the list is empty, which is then true.
struct Answering(InterimKeeper);

macro_rules! like_interim {
    ($($name:ident($($arg:ident: $ty:ty),*) -> $out:ty;)+) => {
        $(fn $name(&self $(, $arg: $ty)*) -> BoxFuture<'_, Reply<$out>> {
            self.0.$name($($arg),*)
        })+
    };
}

impl PersonKeeper for Answering {
    fn list_workers(&self) -> BoxFuture<'_, Reply<Vec<WorkerRow>>> {
        Box::pin(std::future::ready(Ok(Vec::new())))
    }
    like_interim! {
        open_worker(c: CallId, a: OpenWorker) -> Started;
        resume_worker(c: CallId, a: ResumeWorker) -> Started;
        send(c: CallId, a: SendTo) -> Sent;
        stop_worker(c: CallId, s: WorkerName) -> Stopped;
        clear_worker(c: CallId, s: WorkerName) -> Cleared;
        close_worker(c: CallId, s: WorkerName) -> Closed;
        close_worker_with_children(c: CallId, s: WorkerName) -> Closed;
        show_worker(s: WorkerName) -> WorkerDetail;
        transcript(s: WorkerName) -> Transcript;
        wait_stopped(s: WorkerName) -> bool;
        list_inbox(e: bool) -> Vec<Entry>;
        show_entry(n: String) -> EntryDetail;
        answer_entry(c: CallId, n: String, a: String) -> EntryDone;
        resend_entry(c: CallId, n: String) -> EntryDone;
        dismiss_entry(c: CallId, n: String) -> EntryDone;
        stop_daemon(c: CallId, w: bool) -> DaemonStopped;
        settings() -> Vec<Setting>;
    }
}

/// A bus that is held for a moment: the call that comes meanwhile waits for the daemon and is answered by it, in truth ("no workers" of a
/// new home), and meets no `NoBus` in a normal start. Only a bus that is away for the whole patience is met with it.
#[tokio::test]
async fn a_call_that_comes_while_the_bus_is_held_for_a_moment_gets_the_answer_of_the_daemon_not_no_bus(
) {
    let switch = Arc::new(Switch::waiting(interim(), Duration::from_secs(60)));
    let asking = tokio::spawn({
        let switch = Arc::clone(&switch);
        async move { switch.list_workers().await }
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

// ---- the inbox, from the two cores, one after the other

use worker_ports::{EntryKind, Refusal, SessionKeeper};

fn entry(name: &str) -> Entry {
    Entry {
        name: name.to_owned(),
        kind: EntryKind::Permission,
        from: WorkerName::from("w"),
        until: None,
        what: format!("Bash: {name}"),
        how: None,
    }
}

fn no_such(name: &str) -> PersonFailure {
    PersonFailure::Refused(Refusal::NoSuchEntry {
        entry: name.to_owned(),
    })
}

/// The old core's inbox: one entry, `old-entry`.
struct OldInbox(Answering);

impl PersonKeeper for OldInbox {
    fn list_workers(&self) -> BoxFuture<'_, Reply<Vec<WorkerRow>>> {
        self.0.list_workers()
    }
    fn open_worker(&self, c: CallId, a: OpenWorker) -> BoxFuture<'_, Reply<Started>> {
        self.0.open_worker(c, a)
    }
    fn resume_worker(&self, c: CallId, a: ResumeWorker) -> BoxFuture<'_, Reply<Started>> {
        self.0.resume_worker(c, a)
    }
    fn send(&self, c: CallId, a: SendTo) -> BoxFuture<'_, Reply<Sent>> {
        self.0.send(c, a)
    }
    fn stop_worker(&self, c: CallId, s: WorkerName) -> BoxFuture<'_, Reply<Stopped>> {
        self.0.stop_worker(c, s)
    }
    fn clear_worker(&self, c: CallId, s: WorkerName) -> BoxFuture<'_, Reply<Cleared>> {
        self.0.clear_worker(c, s)
    }
    fn close_worker(&self, c: CallId, s: WorkerName) -> BoxFuture<'_, Reply<Closed>> {
        self.0.close_worker(c, s)
    }
    fn close_worker_with_children(&self, c: CallId, s: WorkerName) -> BoxFuture<'_, Reply<Closed>> {
        self.0.close_worker_with_children(c, s)
    }
    fn show_worker(&self, s: WorkerName) -> BoxFuture<'_, Reply<WorkerDetail>> {
        self.0.show_worker(s)
    }
    fn transcript(&self, s: WorkerName) -> BoxFuture<'_, Reply<Transcript>> {
        self.0.transcript(s)
    }
    fn wait_stopped(&self, s: WorkerName) -> BoxFuture<'_, Reply<bool>> {
        self.0.wait_stopped(s)
    }
    fn resend_entry(&self, c: CallId, n: String) -> BoxFuture<'_, Reply<EntryDone>> {
        self.0.resend_entry(c, n)
    }
    fn dismiss_entry(&self, c: CallId, n: String) -> BoxFuture<'_, Reply<EntryDone>> {
        self.0.dismiss_entry(c, n)
    }
    fn stop_daemon(&self, _: CallId, _: bool) -> BoxFuture<'_, Reply<DaemonStopped>> {
        Box::pin(std::future::ready(Ok(DaemonStopped {
            ended: 1,
            running: 1,
        })))
    }
    fn settings(&self) -> BoxFuture<'_, Reply<Vec<Setting>>> {
        self.0.settings()
    }
    fn list_inbox(&self, _: bool) -> BoxFuture<'_, Reply<Vec<Entry>>> {
        Box::pin(std::future::ready(Ok(vec![entry("old-entry")])))
    }
    fn show_entry(&self, n: String) -> BoxFuture<'_, Reply<EntryDetail>> {
        Box::pin(std::future::ready(match n.as_str() {
            "old-entry" => Ok(EntryDetail {
                entry: entry("old-entry"),
                detail: "old".into(),
                options: vec![],
            }),
            _ => Err(no_such(&n)),
        }))
    }
    fn answer_entry(&self, c: CallId, n: String, _: String) -> BoxFuture<'_, Reply<EntryDone>> {
        let _ = c;
        Box::pin(std::future::ready(match n.as_str() {
            "old-entry" => Ok(EntryDone {
                name: n,
                waits: false,
                late: false,
            }),
            _ => Err(no_such(&n)),
        }))
    }
}

/// The new core's inbox: one entry, `new-entry`.
struct NewInbox;

impl SessionKeeper for NewInbox {
    fn open_session(
        &self,
        _: CallId,
        _: worker_ports::OpenSession,
    ) -> BoxFuture<'_, Result<worker_ports::SessionOpened, worker_ports::SessionRefusal>> {
        unreachable!("the inbox opens no session")
    }
    fn follow(
        &self,
        _: String,
    ) -> futures::stream::BoxStream<'static, Result<worker_ports::SessionRow, String>> {
        Box::pin(futures::stream::empty())
    }
    fn list_inbox(&self, _: bool) -> BoxFuture<'_, Reply<Vec<Entry>>> {
        Box::pin(std::future::ready(Ok(vec![entry("new-entry")])))
    }
    fn show_entry(&self, n: String) -> BoxFuture<'_, Reply<EntryDetail>> {
        Box::pin(std::future::ready(match n.as_str() {
            "new-entry" => Ok(EntryDetail {
                entry: entry("new-entry"),
                detail: "new".into(),
                options: vec![],
            }),
            _ => Err(no_such(&n)),
        }))
    }
    fn stop_all(&self, _: CallId, _: bool) -> BoxFuture<'_, Reply<DaemonStopped>> {
        Box::pin(std::future::ready(Ok(DaemonStopped {
            ended: 2,
            running: 3,
        })))
    }
    fn answer_entry(&self, _: CallId, n: String, _: String) -> BoxFuture<'_, Reply<EntryDone>> {
        Box::pin(std::future::ready(match n.as_str() {
            "new-entry" => Ok(EntryDone {
                name: n,
                waits: false,
                late: true,
            }),
            _ => Err(no_such(&n)),
        }))
    }
}

fn both() -> Switch {
    let switch =
        Switch::waiting(interim(), Duration::from_secs(60)).with_sessions(Arc::new(NewInbox));
    switch.fill(Arc::new(OldInbox(Answering(interim()))));
    switch
}

#[tokio::test]
async fn the_inbox_lists_the_old_cores_entries_and_then_the_new_cores() {
    let listed = both().list_inbox(false).await.expect("listed");
    let names: Vec<&str> = listed.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["old-entry", "new-entry"]);
}

#[tokio::test]
async fn an_entry_is_shown_and_answered_by_the_core_that_has_it() {
    let switch = both();
    assert_eq!(
        switch.show_entry("old-entry".into()).await.unwrap().detail,
        "old"
    );
    assert_eq!(
        switch.show_entry("new-entry".into()).await.unwrap().detail,
        "new"
    );
    let old = switch
        .answer_entry(CallId::from("c1"), "old-entry".into(), "allow".into())
        .await
        .unwrap();
    assert!(!old.late);
    let new = switch
        .answer_entry(CallId::from("c2"), "new-entry".into(), "allow".into())
        .await
        .unwrap();
    assert!(new.late, "the answer of the new core is the new core's");
}

#[tokio::test]
async fn a_name_that_neither_core_has_is_no_such_entry() {
    let switch = both();
    assert_eq!(
        switch.show_entry("none".into()).await.unwrap_err(),
        no_such("none")
    );
    assert_eq!(
        switch
            .answer_entry(CallId::from("c3"), "none".into(), "allow".into())
            .await
            .unwrap_err(),
        no_such("none")
    );
}

#[tokio::test]
async fn a_daemon_stop_adds_the_runs_of_the_new_core_to_those_of_the_old() {
    let stopped = both()
        .stop_daemon(CallId::from("s"), true)
        .await
        .expect("stopped");
    assert_eq!((stopped.ended, stopped.running), (3, 4));
}
