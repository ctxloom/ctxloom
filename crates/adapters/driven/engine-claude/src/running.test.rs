//! What claude's own files in a worker's home say about the processes it runs: a claim for each file, and "I cannot
//! tell" for a file that is damaged or that this adapter does not know, never "none".

use std::path::Path;
use std::sync::Arc;

use engine_ports::{CannotTell, Leftover, RunningAgents};
use file_system::{Fs, Perms, Rooted};
use os::Mode;

use crate::Processes;

const HOME: &str = "/worker/home";

fn rig() -> (Arc<Rooted>, Processes) {
    let fs = Arc::new(Rooted::temp().unwrap());
    let processes = Processes::new(fs.clone());
    (fs, processes)
}

fn put(fs: &Rooted, rel: &str, text: &str) {
    let path = Path::new(HOME).join(rel);
    fs.create_dir_all(path.parent().unwrap(), Mode::from_bits(0o755))
        .unwrap();
    fs.write_atomic(&path, text.as_bytes(), Perms::Exact(Mode::from_bits(0o600)))
        .unwrap();
}

/// The file as claude writes it (the keys of a real one, tokens left out).
fn file(pid: u32, proc_start: &str) -> String {
    format!(
        r#"{{"pid":{pid},"sessionId":"S1","cwd":"/work","startedAt":1,"procStart":"{proc_start}","version":"2.1.358","kind":"sdk-cli","status":"idle"}}"#
    )
}

/// A worker whose program never ran has no folder of its own: nothing is left, and that is known.
#[test]
fn a_home_that_claude_never_ran_in_has_no_claims() {
    let (_fs, processes) = rig();
    assert_eq!(processes.running(Path::new(HOME)), Ok(Vec::new()));
}

/// Each file of the folder is one claim, by number and by the start of the process as the file says it.
#[test]
fn each_file_is_a_claim_by_number_and_start() {
    let (fs, processes) = rig();
    put(&fs, "sessions/4242.json", &file(4242, "991122"));
    put(&fs, "sessions/77.json", &file(77, "5"));
    assert_eq!(
        processes.running(Path::new(HOME)),
        Ok(vec![
            Leftover {
                pid: 77,
                started: "5".to_string(),
                place: String::new()
            },
            Leftover {
                pid: 4242,
                started: "991122".to_string(),
                place: String::new()
            },
        ])
    );
}

/// A file that does not parse is a file whose agent might still run: the answer is an error naming it.
#[test]
fn a_damaged_file_is_not_a_worker_with_nothing_left() {
    let (fs, processes) = rig();
    put(&fs, "sessions/4242.json", "{\"pid\":4242,");
    let error = processes.running(Path::new(HOME)).unwrap_err();
    assert!(error.path.ends_with("sessions/4242.json"), "{error:?}");
}

/// A file without the start of its process, or whose number is not the one in its name, is not what this adapter knows.
#[test]
fn a_file_of_another_shape_is_an_error_too() {
    for (name, text) in [
        ("4242.json", r#"{"pid":4242,"sessionId":"S1"}"#),
        ("4242.json", &file(4243, "1")),
        ("4242.json", r#"{"pid":"4242","procStart":"1"}"#),
        ("4242.json", "[]"),
        ("4242.json", r#"{"pid":4242,"procStart":""}"#),
    ] {
        let (fs, processes) = rig();
        put(&fs, &format!("sessions/{name}"), text);
        let error: CannotTell = processes.running(Path::new(HOME)).unwrap_err();
        assert!(
            error.path.ends_with("sessions/4242.json"),
            "{text}: {error:?}"
        );
    }
}

/// Something in the folder that is not `<number>.json` is unknown to this adapter: it cannot tell what it hides.
#[test]
fn an_unknown_entry_in_the_folder_is_an_error() {
    for name in ["notes.txt", "4242.json.tmp", "sub/1.json", "-5.json"] {
        let (fs, processes) = rig();
        put(&fs, "sessions/4242.json", &file(4242, "1"));
        put(&fs, &format!("sessions/{name}"), "x");
        assert!(processes.running(Path::new(HOME)).is_err(), "{name}");
    }
}
