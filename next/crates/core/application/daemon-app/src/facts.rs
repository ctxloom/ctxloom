//! What a worker's own events say, folded: the little that the outside world's work needs to decide on (is this a child, did the
//! run's runner ever report itself, what waits for the next run). A stream is read whole; no state of it is kept in memory
//! between calls, so a daemon that was killed knows exactly what one that was not does.

use std::collections::{BTreeMap, BTreeSet};

use words::domain::{Loadout, Text};
use worker::domain::{Kind, WorkerEvent, Worktree, WorktreeRecord};

/// How the close of a worker's worktree ended, as the worker's event records it: the answer to the person is read from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeRecord {
    pub end: worker::domain::TreeEnd,
    /// The folder that stays (kept, or failed to remove).
    pub folder: String,
    /// The small ignored files that keep it.
    pub ignored: Vec<String>,
    /// Why git could not remove it, when that is the reason.
    pub why: String,
}

impl TreeRecord {
    pub fn of(end: worker::domain::TreeEnd) -> TreeRecord {
        TreeRecord {
            end,
            folder: String::new(),
            ignored: Vec::new(),
            why: String::new(),
        }
    }
}

/// What the events of one worker say.
#[derive(Clone, Debug, Default)]
pub struct WorkerFacts {
    pub opened: bool,
    pub name: String,
    pub child: bool,
    pub orchestrator: String,
    pub loadout: Loadout,
    pub worktree: Option<Worktree>,
    /// The runs wished so far, in order, and the one of them that lives: wished and not ended.
    pub wished: Vec<String>,
    pub ended: BTreeSet<String>,
    /// The runs whose runner reported itself, with its process number.
    pub connected: BTreeMap<String, u32>,
    /// The protocol version each run's runner reported that it speaks.
    pub protocols: BTreeMap<String, u32>,
    /// The conversation each run was wished to go on in, and what it was wished to be given again.
    pub resume: BTreeMap<String, String>,
    pub again: BTreeMap<String, Vec<String>>,
    /// Of those, the ones whose run before ended on purpose (a stop).
    pub cut: BTreeMap<String, Vec<String>>,
    /// Every message the worker accepted, once, in the order it was.
    pub texts: Vec<Text>,
    /// The ids that wait for a run, as the worker's own mail says it, in its order.
    pub waiting: Vec<String>,
    /// The run whose conversation is being cleared: it ends when its turn has.
    pub clearing: Option<String>,
    /// The runs whose stop was found overdue.
    pub overdue: BTreeSet<String>,
    /// The runs that told the worker that they took the stop wished of them, and the clear.
    pub stop_taken: BTreeSet<String>,
    pub clear_taken: BTreeSet<String>,
    pub stopped: bool,
    /// When the stop that was wished last is ended by force.
    pub stop_by: Option<angzarr_embedded::Timestamp>,
    pub closing: bool,
    pub closed: bool,
    /// The run whose agent raised each ask, by the call.
    pub asks: BTreeMap<String, String>,
    /// How each ask that has ended ended, by the call.
    pub ask_ends: BTreeMap<String, worker::domain::AskHow>,
    /// The tries of a title whose call was recorded: conversation and try.
    pub title_called: BTreeSet<(u32, u32)>,
    /// How the close of the worktree ended, once it has: ctxloom does not close it again.
    pub tree_ended: Option<TreeRecord>,
    /// The call that closed the worker, and the worker that call closes, when the worker's own close says so.
    pub closed_under: Option<(String, String)>,
    /// The turns that the worker has been told of, by run and ordinal (the ordinal 0 is a turn of no ordinal, and is not counted).
    pub turns_told: BTreeSet<(String, u32)>,
}

impl WorkerFacts {
    pub fn of(events: &[WorkerEvent]) -> WorkerFacts {
        let mut facts = WorkerFacts::default();
        for event in events {
            facts.fold(event);
        }
        // What waits is what the worker's own rules say: the same fold, not a second one.
        facts.waiting = worker::default_worker::DefaultWorker::waiting_after(events);
        facts
    }

    /// The run that lives: the last that was wished, if its end was not recorded.
    pub fn live(&self) -> Option<&str> {
        self.wished
            .last()
            .filter(|run| !self.ended.contains(*run))
            .map(String::as_str)
    }

    /// Whether the runner of this run has reported itself.
    pub fn was_connected(&self, run: &str) -> bool {
        self.connected.contains_key(run)
    }

    /// Whether the runner of `run` speaks a version that this daemon cannot talk to. A runner that has not said which it speaks is
    /// not taken for one.
    pub fn cannot_talk_to(&self, run: &str) -> bool {
        self.protocols
            .get(run)
            .is_some_and(|version| !runner_wire::compatible(*version, runner_wire::spoken()))
    }

    /// The folder whose library the role is read from: the one the opening recorded; for a worker opened before it was recorded, the
    /// worker's own folder.
    pub fn library_folder(&self) -> String {
        match self.loadout.library_folder.is_empty() {
            true => self.folder(),
            false => self.loadout.library_folder.clone(),
        }
    }

    pub fn folder(&self) -> String {
        match self.worktree.as_ref().map(|w| &w.record) {
            Some(WorktreeRecord::Made(made)) => made.folder.clone(),
            Some(WorktreeRecord::Without(without)) => without.folder.clone(),
            None => self.loadout.folder.clone(),
        }
    }

    /// What waits to be given to the agent of `run`, in the order the worker wants it given: what was given before and not
    /// answered first, then what never was given.
    pub fn texts_for(&self, run: &str) -> Vec<Text> {
        let again = self.again.get(run).cloned().unwrap_or_default();
        self.waiting
            .iter()
            .filter_map(|id| self.texts.iter().find(|t| &t.id == id))
            .map(|text| {
                let mut text = text.clone();
                // No mark says that it is given again: the same id says it. What is given again is a wake, as the worker's mailbox gives it
                // back: the run's own order is the order of giving, not of the urgency that each had the first time.
                if again.contains(&text.id) {
                    text.way = words::domain::Way::Wake;
                }
                text
            })
            .collect()
    }

    /// The ids among what `run` is given again that its run before ended on purpose with: if the agent's conversation holds one, the turn
    /// that took it was cut and is not gone on with.
    pub fn cut_for(&self, run: &str) -> Vec<String> {
        self.cut.get(run).cloned().unwrap_or_default()
    }

    /// The bytes of the texts that wait for the agent, all together.
    pub fn waiting_bytes(&self) -> usize {
        self.waiting
            .iter()
            .filter_map(|id| self.texts.iter().find(|t| &t.id == id))
            .map(|t| t.text.len())
            .sum()
    }

    fn fold(&mut self, event: &WorkerEvent) {
        match event {
            WorkerEvent::TitleCalled(e) => {
                self.title_called.insert((e.key, e.attempt));
            }
            WorkerEvent::WorkerOpened(e) => {
                self.opened = true;
                self.name.clone_from(&e.name);
                self.child = e.kind == Kind::Child;
                self.orchestrator.clone_from(&e.orchestrator);
                self.loadout = e.loadout.clone();
                self.worktree = Some(e.worktree.clone());
            }
            WorkerEvent::MessageAccepted(e) => {
                if !self.texts.iter().any(|t| t.id == e.text.id) {
                    self.texts.push(e.text.clone());
                }
            }
            WorkerEvent::RunWished(e) => {
                self.wished.push(e.run.clone());
                self.resume.insert(e.run.clone(), e.resume.clone());
                self.again.insert(e.run.clone(), e.again.clone());
                self.cut.insert(e.run.clone(), e.cut.clone());
                self.stopped = false;
                // A stop that was asked of an earlier run is not asked of this one.
                self.stop_by = None;
            }
            WorkerEvent::RunnerConnected(e) => {
                self.connected.insert(e.run.clone(), e.pid);
                self.protocols.insert(e.run.clone(), e.protocol);
            }
            WorkerEvent::ClearWished(e) if !e.run.is_empty() => self.clearing = Some(e.run.clone()),
            WorkerEvent::RunEnded(e) => {
                self.ended.insert(e.run.clone());
                if self.clearing.as_deref() == Some(e.run.as_str()) {
                    self.clearing = None;
                }
            }
            WorkerEvent::StopOverdue(e) => {
                self.overdue.insert(e.run.clone());
            }
            WorkerEvent::StopWished(e) => self.stop_by = Some(e.stop_by),
            WorkerEvent::StopTaken(e) => {
                self.stop_taken.insert(e.run.clone());
            }
            WorkerEvent::ClearTaken(e) => {
                self.clear_taken.insert(e.run.clone());
            }
            WorkerEvent::WorkerStopped(_) => self.stopped = true,
            WorkerEvent::CloseAsked(e) => {
                self.closing = true;
                if !e.call.is_empty() {
                    self.closed_under
                        .get_or_insert_with(|| (e.call.clone(), e.family.clone()));
                }
            }
            WorkerEvent::WorkerClosed(e) => {
                self.closed = true;
                if !e.call.is_empty() {
                    self.closed_under
                        .get_or_insert_with(|| (e.call.clone(), e.family.clone()));
                }
            }
            WorkerEvent::TurnDone(e) if e.turn > 0 => {
                self.turns_told.insert((e.run.clone(), e.turn));
            }
            WorkerEvent::TreeEnded(e) => {
                self.tree_ended.get_or_insert_with(|| TreeRecord {
                    end: e.end,
                    folder: e.folder.clone(),
                    ignored: e.ignored.clone(),
                    why: e.why.clone(),
                });
            }
            WorkerEvent::AskEnded(e) => {
                self.ask_ends.entry(e.call.clone()).or_insert(e.how);
            }
            WorkerEvent::AskRaised(e) => {
                self.asks.insert(e.call.clone(), e.run.clone());
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use words::domain::Way;

    fn text(id: &str, way: Way) -> Text {
        Text {
            id: id.into(),
            text: id.into(),
            way,
            from: "you".into(),
            retry: false,
        }
    }

    /// What was given before is given again as wakes, in the order it was given: a steer that was joined to a turn does not pass the
    /// wake that began it.
    #[test]
    fn what_is_given_again_is_given_as_wakes_in_the_order_it_was_given_and_marked_as_nothing() {
        let facts = WorkerFacts {
            texts: vec![
                text("check", Way::Wake),
                text("docs", Way::Steer),
                text("new", Way::Steer),
            ],
            waiting: vec!["check".into(), "docs".into(), "new".into()],
            again: BTreeMap::from([(
                "run.2".to_owned(),
                vec!["check".to_owned(), "docs".to_owned()],
            )]),
            ..WorkerFacts::default()
        };
        let given = facts.texts_for("run.2");
        let seen: Vec<_> = given
            .iter()
            .map(|t| (t.id.as_str(), t.retry, t.way))
            .collect();
        assert_eq!(
            seen,
            [
                ("check", false, Way::Wake),
                ("docs", false, Way::Wake),
                ("new", false, Way::Steer)
            ]
        );
    }

    /// What a stop cut is told of the next run's order, apart from what a crash lost.
    #[test]
    fn what_a_stop_cut_is_named_in_the_order_of_the_run_that_is_given_it_again() {
        let events = [worker::domain::WorkerEvent::from(
            worker::domain::RunWished {
                run: "run.2".to_owned(),
                why: worker::domain::Wish::Resumed,
                resume: "conv".to_owned(),
                again: vec!["a".to_owned(), "b".to_owned()],
                since: angzarr_embedded::Timestamp::UNIX_EPOCH,
                cut: vec!["a".to_owned()],
            },
        )];
        let facts = WorkerFacts::of(&events);
        assert_eq!(facts.cut_for("run.2"), ["a"]);
        assert!(facts.cut_for("run.3").is_empty());
    }

    /// A turn that the worker was told of is not told again from the run's record (a turn of no ordinal is not counted).
    #[test]
    fn the_turns_that_the_worker_was_told_of_are_known_by_run_and_ordinal() {
        let done = |turn| {
            worker::domain::WorkerEvent::from(worker::domain::TurnDone {
                run: "run.1".to_owned(),
                messages: vec!["a".to_owned()],
                how: words::domain::TurnEnd::Answered,
                text: String::new(),
                turn,
                pieces: 0,
            })
        };
        let facts = WorkerFacts::of(&[done(1), done(0)]);
        assert_eq!(
            facts.turns_told.iter().cloned().collect::<Vec<_>>(),
            [("run.1".to_owned(), 1)]
        );
    }

    #[test]
    fn a_worker_opened_before_the_library_folder_was_recorded_reads_the_library_of_its_own_folder()
    {
        let mut facts = WorkerFacts::default();
        facts.loadout.folder = "/work/own".to_owned();
        assert_eq!(facts.library_folder(), "/work/own");
        facts.loadout.library_folder = "/work/boss".to_owned();
        assert_eq!(facts.library_folder(), "/work/boss");
    }
}
