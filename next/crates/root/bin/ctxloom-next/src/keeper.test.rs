use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use file_system::{Fs, Perms};
use test_dir::TestDir;
use worker_ports::{EntryKind, SettingValue};

use super::*;

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap())
}

fn put(dir: &TestDir, name: &str, text: &str) {
    let path = dir.path().join(name);
    fs().create_dir_all(path.parent().unwrap(), os::Mode::DIR)
        .unwrap();
    fs().write_atomic(&path, text.as_bytes(), Perms::Exact(os::Mode::PRIVATE_FILE))
        .unwrap();
}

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

/// The new core's keeper: one entry, `the-entry`, and a stop that ended two runs and left three.
struct Sessions;

impl SessionKeeper for Sessions {
    fn open_session(
        &self,
        _: CallId,
        _: worker_ports::OpenSession,
    ) -> BoxFuture<'_, Result<worker_ports::SessionOpened, worker_ports::SessionRefusal>> {
        unreachable!("the person's door opens no session")
    }

    fn follow(
        &self,
        _: String,
    ) -> futures::stream::BoxStream<'static, Result<worker_ports::SessionRow, String>> {
        Box::pin(futures::stream::empty())
    }

    fn list_inbox(&self, _: bool) -> BoxFuture<'_, Reply<Vec<Entry>>> {
        Box::pin(std::future::ready(Ok(vec![entry("the-entry")])))
    }

    fn show_entry(&self, n: String) -> BoxFuture<'_, Reply<EntryDetail>> {
        Box::pin(std::future::ready(match n.as_str() {
            "the-entry" => Ok(EntryDetail {
                entry: entry("the-entry"),
                detail: "detail".into(),
                options: vec![],
            }),
            _ => Err(no_such(&n)),
        }))
    }

    fn answer_entry(&self, _: CallId, n: String, _: String) -> BoxFuture<'_, Reply<EntryDone>> {
        Box::pin(std::future::ready(match n.as_str() {
            "the-entry" => Ok(EntryDone {
                name: n,
                waits: false,
                late: true,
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

    fn transcript(&self, name: String) -> BoxFuture<'_, Reply<Transcript>> {
        Box::pin(std::future::ready(Err(PersonFailure::Refused(
            Refusal::NoSuchWorker { worker: name },
        ))))
    }
}

/// What the library history was told, in order.
#[derive(Default)]
struct Told(Mutex<Vec<String>>);

impl LibraryHistory for Told {
    fn observe(
        &self,
        call: String,
        library: String,
        files: Vec<LibraryFile>,
    ) -> BoxFuture<'_, Result<LibraryObserved, String>> {
        self.0
            .lock()
            .unwrap()
            .push(format!("observe {call} {library} {}", files.len()));
        Box::pin(std::future::ready(Ok(LibraryObserved { found: 1 })))
    }

    fn record(
        &self,
        library: String,
        change: String,
        files: Vec<LibraryChange>,
    ) -> BoxFuture<'_, Result<LibraryChangeRecorded, String>> {
        self.0
            .lock()
            .unwrap()
            .push(format!("record {library} {change} {}", files.len()));
        Box::pin(std::future::ready(Err("the store is away".to_owned())))
    }
}

fn door(dir: &TestDir) -> (PersonDoor, Arc<Told>) {
    let told = Arc::new(Told::default());
    let door = PersonDoor::new(fs(), dir.path(), Arc::new(Sessions), told.clone());
    (door, told)
}

#[tokio::test]
async fn the_settings_are_read_from_the_data_directory_with_their_source() {
    let dir = TestDir::new("keeper-settings");
    put(&dir, "config.json", r#"{"stop.wait":"30s"}"#);
    let settings = door(&dir).0.settings().await.unwrap();
    let stop = settings.iter().find(|s| s.name == "stop.wait").unwrap();
    assert_eq!(stop.value, SettingValue::Time(Duration::from_secs(30)));
    assert_eq!(
        stop.file.as_deref(),
        Some(dir.path().join("config.json").as_path())
    );
    assert_eq!(
        settings.iter().find(|s| s.name == "ask.wait").unwrap().file,
        None
    );
}

#[tokio::test]
async fn a_fault_in_the_settings_file_is_a_refusal_that_names_the_file_and_the_key() {
    let dir = TestDir::new("keeper-bad-settings");
    put(&dir, "config.json", r#"{"stop.wait":"soon"}"#);
    let Err(PersonFailure::Refused(Refusal::ConfigInvalid { file, key, .. })) =
        door(&dir).0.settings().await
    else {
        panic!("not refused");
    };
    assert!(file.ends_with("config.json"));
    assert_eq!(key, "stop.wait");
}

#[tokio::test]
async fn the_inbox_is_the_new_cores_and_an_entry_it_has_not_is_no_such_entry() {
    let dir = TestDir::new("keeper-inbox");
    let (door, _) = door(&dir);
    let listed = door.list_inbox(false).await.expect("listed");
    assert_eq!(
        listed.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
        ["the-entry"]
    );
    assert_eq!(
        door.show_entry("the-entry".into()).await.unwrap().detail,
        "detail"
    );
    let answered = door
        .answer_entry(CallId::from("c"), "the-entry".into(), "allow".into())
        .await
        .unwrap();
    assert!(answered.late);
    assert_eq!(
        door.show_entry("none".into()).await.unwrap_err(),
        no_such("none")
    );
    assert_eq!(
        door.answer_entry(CallId::from("c"), "none".into(), "allow".into())
            .await
            .unwrap_err(),
        no_such("none")
    );
}

#[tokio::test]
async fn a_stop_of_the_daemon_is_the_new_cores_count() {
    let dir = TestDir::new("keeper-stop");
    let stopped = door(&dir)
        .0
        .stop_daemon(CallId::from("s"), true)
        .await
        .unwrap();
    assert_eq!((stopped.ended, stopped.running), (2, 3));
}

#[tokio::test]
async fn the_library_is_looked_at_and_changed_through_the_new_cores_history() {
    let dir = TestDir::new("keeper-library");
    let (door, told) = door(&dir);
    let looked = door
        .observe_library(CallId::from("look"), "/lib".into(), vec![])
        .await
        .unwrap();
    assert_eq!(looked.found, 1);
    // A history that cannot record says so as a call to repeat: nothing is told as done.
    let failed = door
        .record_library_change(CallId::from("c"), "/lib".into(), "edit-1".into(), vec![])
        .await
        .unwrap_err();
    assert!(
        matches!(failed, PersonFailure::Unavailable(_)),
        "{failed:?}"
    );
    assert_eq!(
        *told.0.lock().unwrap(),
        ["observe look /lib 0", "record /lib edit-1 0"]
    );
}

/// The workers are the workers' door's: the list of this door holds none, and no name is a worker here.
#[tokio::test]
async fn no_worker_is_this_doors_and_the_list_is_empty() {
    let dir = TestDir::new("keeper-workers");
    let (door, _) = door(&dir);
    let call = || CallId::from("c");
    let worker = || WorkerName::from("x-y");
    assert!(door.list_workers().await.unwrap().is_empty());
    let missing = |what: &str, failure: PersonFailure| {
        assert_eq!(
            failure,
            PersonFailure::Refused(Refusal::NoSuchWorker {
                worker: "x-y".to_owned()
            }),
            "{what}"
        );
    };
    missing("show", door.show_worker(worker()).await.unwrap_err());
    missing(
        "stop",
        door.stop_worker(call(), worker()).await.unwrap_err(),
    );
    missing(
        "clear",
        door.clear_worker(call(), worker()).await.unwrap_err(),
    );
    missing(
        "close",
        door.close_worker(call(), worker()).await.unwrap_err(),
    );
    missing("wait", door.wait_stopped(worker()).await.unwrap_err());
    missing("transcript", door.transcript(worker()).await.unwrap_err());
}
