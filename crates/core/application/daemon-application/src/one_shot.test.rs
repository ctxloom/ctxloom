//! The one-shots the daemon hosts (U4, T7): created and answered once placed
//! or ended, what they tell their watchers RECORDED on their run's stream,
//! their threads counted and joined. The host here tells what it is scripted
//! to inside its own call, so every order is forced, none waited for (the
//! race rule).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use daemon_proto::v1;
use run_application::{Done, Placement, RunError};
use run_control::Answer;

use super::*;

/// What the scripted host does inside `host`.
#[derive(Clone, Copy)]
enum Script {
    /// Placed, and still running: the test ends it through the kept `Told`.
    Placed,
    /// Refused before it was placed.
    Refused,
}

/// A host that follows its script and keeps the `Told` of each one-shot.
struct Scripted {
    script: Script,
    told: Arc<Mutex<Vec<Told>>>,
    asked: Arc<Mutex<Vec<HostRequest>>>,
}

fn placement(n: u8) -> Placement {
    Placement {
        run: format!("0195f0a4-7b1e-7000-8000-00000000000{n}"),
        session: format!("s{n}"),
        name: format!("projects/calm-otter/sessions/harp-{n}"),
        harp: format!("harp-{n}"),
        engine: "claude-code".to_string(),
        agent: format!("agent-{n}"),
        approval_timeout: Duration::from_secs(60 * u64::from(n)),
        interactive: n == 3,
        notices: Vec::new(),
    }
}

fn answer(text: &str) -> Done<Answer> {
    Done {
        result: Ok(Answer {
            harp: "h".to_string(),
            session: "s".to_string(),
            engine: "claude-code".to_string(),
            answer: text.to_string(),
        }),
        notices: vec![library_application::Notice::AgentNotDefinedYet {
            agent: "noticed".to_string(),
        }],
    }
}

impl OneShotHost for Scripted {
    fn host(&self, request: HostRequest, told: Told) -> Option<std::thread::JoinHandle<()>> {
        let n = u8::try_from(self.asked.lock().unwrap().len() + 1).unwrap();
        self.asked.lock().unwrap().push(request);
        match self.script {
            Script::Placed => told.placed(&placement(n)),
            Script::Refused => told.done(Done {
                result: Err(RunError::Refused(runs::RunRejection::NoPrompt)),
                notices: vec![library_application::Notice::AgentNotDefinedYet {
                    agent: "before".to_string(),
                }],
            }),
        }
        self.told.lock().unwrap().push(told);
        None
    }
}

fn hosting(script: Script) -> (OneShots, Arc<Mutex<Vec<Told>>>) {
    let told = Arc::new(Mutex::new(Vec::new()));
    let one_shots = OneShots::new(Box::new(Scripted {
        script,
        told: Arc::clone(&told),
        asked: Arc::new(Mutex::new(Vec::new())),
    }));
    (one_shots, told)
}

#[test]
fn test_create_answers_once_the_one_shot_is_placed() {
    let (one_shots, _) = hosting(Script::Placed);
    assert_eq!(
        one_shots.create(HostRequest::default()),
        Created::Placed(placement(1))
    );
}

#[test]
fn test_a_one_shot_that_ends_before_it_is_placed_answers_what_it_noticed_and_its_end() {
    let (one_shots, _) = hosting(Script::Refused);
    let Created::Ended(events) = one_shots.create(HostRequest::default()) else {
        panic!("it ended");
    };
    assert_eq!(events.len(), 2, "{events:?}");
    assert!(matches!(
        events[0].event,
        Some(v1::run_event::Event::Notice(_))
    ));
    assert!(matches!(
        events[1].event,
        Some(v1::run_event::Event::End(_))
    ));
}

// A placed one-shot's end is its run's own `RunEnded` (its host records it
// with the exit, before it lets its locks go): the daemon's `done` tells
// nobody more, and the call that created it was answered when it was placed.
#[test]
fn test_a_placed_one_shot_that_is_done_is_told_to_no_one_more() {
    let (one_shots, told) = hosting(Script::Placed);
    assert_eq!(
        one_shots.create(HostRequest::default()),
        Created::Placed(placement(1))
    );
    let told = told.lock().unwrap()[0].clone();
    told.done(answer("HELLO"));
    assert!(told.reply.lock().unwrap().is_none(), "nothing was told");
}

// The daemon counts the threads that host its one-shots and hands them over
// to be joined when it exits: forced with a thread held on a flag the test
// sets.
#[test]
fn test_the_hosting_threads_are_counted_and_handed_over() {
    struct Threaded(Arc<AtomicBool>);

    impl OneShotHost for Threaded {
        fn host(&self, _: HostRequest, told: Told) -> Option<std::thread::JoinHandle<()>> {
            told.placed(&placement(1));
            let release = Arc::clone(&self.0);
            std::thread::Builder::new()
                .spawn(move || {
                    while !release.load(Ordering::SeqCst) {
                        std::thread::yield_now();
                    }
                })
                .ok()
        }
    }

    let release = Arc::new(AtomicBool::new(false));
    let one_shots = OneShots::new(Box::new(Threaded(Arc::clone(&release))));
    let _ = one_shots.create(HostRequest::default());
    assert_eq!(one_shots.hosting(), 1);
    release.store(true, Ordering::SeqCst);
    let threads = one_shots.take_threads();
    assert_eq!(threads.len(), 1);
    for thread in threads {
        thread.join().unwrap();
    }
    assert_eq!(one_shots.hosting(), 0);
}
