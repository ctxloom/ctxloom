use std::sync::{Arc, Mutex};

use futures::future::BoxFuture;
use runner_wire::wire::{Text, TextHeld};
use runner_wire::{AskError, RunnerAsks};

use super::*;

/// A daemon end that keeps what it was told as the daemon does: the latest turn's text, appended from the offset.
#[derive(Default)]
struct Daemon {
    held: Mutex<(String, u32, String)>,
    told: Mutex<Vec<(u32, u64, String)>>,
    away: Mutex<bool>,
}

impl RunnerAsks for Daemon {
    fn what_to_start(
        &self,
        _: runner_wire::wire::WhatToStart,
    ) -> BoxFuture<'_, Result<runner_wire::ToStart, AskError>> {
        unreachable!("not asked")
    }
    fn open_child(
        &self,
        _: String,
        _: runner_wire::wire::OpenChild,
    ) -> BoxFuture<'_, Result<runner_wire::wire::ChildOpened, AskError>> {
        unreachable!("not asked")
    }
    fn send_message(
        &self,
        _: String,
        _: runner_wire::wire::SendMessage,
    ) -> BoxFuture<'_, Result<runner_wire::wire::Sent, AskError>> {
        unreachable!("not asked")
    }
    fn stop_child(
        &self,
        _: String,
        _: runner_wire::wire::StopChild,
    ) -> BoxFuture<'_, Result<runner_wire::wire::ChildStopped, AskError>> {
        unreachable!("not asked")
    }
    fn clear_child(
        &self,
        _: String,
        _: runner_wire::wire::ClearChild,
    ) -> BoxFuture<'_, Result<runner_wire::wire::ChildCleared, AskError>> {
        unreachable!("not asked")
    }
    fn close_child(
        &self,
        _: String,
        _: runner_wire::wire::CloseChild,
    ) -> BoxFuture<'_, Result<runner_wire::wire::ChildClosed, AskError>> {
        unreachable!("not asked")
    }
    fn list_workers(&self) -> BoxFuture<'_, Result<runner_wire::wire::Workers, AskError>> {
        unreachable!("not asked")
    }
    fn text(&self, ask: Text) -> BoxFuture<'_, Result<TextHeld, AskError>> {
        Box::pin(async move {
            if *self.away.lock().unwrap() {
                return Err(AskError::DaemonAway);
            }
            self.told
                .lock()
                .unwrap()
                .push((ask.turn, ask.offset, ask.text.clone()));
            let mut held = self.held.lock().unwrap();
            if held.0 != ask.run || held.1 != ask.turn {
                *held = (ask.run.clone(), ask.turn, String::new());
            }
            let have = held.2.len() as u64;
            if ask.offset <= have && ask.offset + ask.text.len() as u64 > have {
                let skip = (have - ask.offset) as usize;
                held.2.push_str(&ask.text[skip..]);
            }
            Ok(TextHeld {
                run: held.0.clone(),
                turn: held.1,
                have: held.2.len() as u64,
            })
        })
    }
}

/// What a piece adds is what the record has: a piece told twice adds nothing, one that leaves a gap adds nothing, and the next turn
/// begins its own text.
#[test]
fn the_tail_is_the_text_of_the_latest_turn_and_a_repeat_adds_nothing() {
    let tail = Tail::default();
    tail.put("r.1", 1, 0, "two of ");
    tail.put("r.1", 1, 0, "two of ");
    tail.put("r.1", 1, 20, "gap");
    tail.put("r.1", 1, 7, "the tests");
    assert_eq!(
        tail.snapshot(),
        ("r.1".into(), 1, "two of the tests".into())
    );
    tail.put("r.1", 2, 0, "next");
    assert_eq!(tail.snapshot(), ("r.1".into(), 2, "next".into()));
    tail.put("r.1", 1, 0, "late");
    assert_eq!(
        tail.snapshot().2,
        "next",
        "a turn before is not begun again"
    );
}

/// Told in pieces over a daemon that was away: what it holds is asked, and only the rest is sent; nothing twice, nothing missing.
#[tokio::test]
async fn the_daemon_is_told_what_it_lacks_and_only_that() {
    let daemon = Arc::new(Daemon::default());
    let tail = Tail::default();
    let mut held = Held::default();
    tail.put("r.1", 1, 0, "one");
    tell(daemon.as_ref(), &tail, &mut held).await.unwrap();
    *daemon.away.lock().unwrap() = true;
    tail.put("r.1", 1, 3, "two");
    assert!(tell(daemon.as_ref(), &tail, &mut held).await.is_err());
    *daemon.away.lock().unwrap() = false;
    // The daemon came back with an empty memory.
    *daemon.held.lock().unwrap() = Default::default();
    tail.put("r.1", 1, 6, "three");
    tell(daemon.as_ref(), &tail, &mut held).await.unwrap();
    assert_eq!(daemon.held.lock().unwrap().2, "onetwothree");
    let told = daemon.told.lock().unwrap().clone();
    assert_eq!(told[0], (1, 0, "one".to_owned()));
    assert_eq!(
        told[1],
        (1, 0, "onetwothree".to_owned()),
        "from the start, after the daemon was away"
    );
    // Nothing is told twice once it holds all.
    tell(daemon.as_ref(), &tail, &mut held).await.unwrap();
    assert_eq!(
        daemon.told.lock().unwrap().len(),
        3,
        "a question only: it holds all"
    );
}

/// A daemon that holds an older turn is told the new one from its start.
#[tokio::test]
async fn a_turn_the_daemon_does_not_hold_is_told_from_its_start() {
    let daemon = Arc::new(Daemon::default());
    let tail = Tail::default();
    let mut held = Held::default();
    tail.put("r.1", 1, 0, "first");
    tell(daemon.as_ref(), &tail, &mut held).await.unwrap();
    tail.put("r.1", 2, 0, "second");
    tell(daemon.as_ref(), &tail, &mut held).await.unwrap();
    assert_eq!(
        daemon.held.lock().unwrap().clone(),
        ("r.1".into(), 2, "second".into())
    );
}
