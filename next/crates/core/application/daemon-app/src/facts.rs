//! What a seat's own events say, folded: the little that the outside world's work needs to decide on (is this a child, did the
//! run's runner ever report itself, what waits for the next run). A stream is read whole; no state of it is kept in memory
//! between calls, so a daemon that was killed knows exactly what one that was not does.

use std::collections::{BTreeMap, BTreeSet};

use seat::domain::{Kind, SeatEvent, Worktree, WorktreeRecord};
use seat::words::{Loadout, Text};

/// What the events of one seat say.
#[derive(Clone, Debug, Default)]
pub struct SeatFacts {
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
    /// The conversation each run was wished to go on in, and what it was wished to be given again.
    pub resume: BTreeMap<String, String>,
    pub again: BTreeMap<String, Vec<String>>,
    /// Every message the seat accepted, once, in the order it was.
    pub texts: Vec<Text>,
    /// The ids of those given to an agent, and not given back.
    pub waiting: Vec<String>,
    pub stopped: bool,
    /// When the stop that was wished last is ended by force.
    pub stop_by: Option<angzarr_embedded::Timestamp>,
    pub closing: bool,
    pub closed: bool,
}

impl SeatFacts {
    pub fn of(events: &[SeatEvent]) -> SeatFacts {
        let mut facts = SeatFacts::default();
        for event in events {
            facts.fold(event);
        }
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

    pub fn folder(&self) -> String {
        match self.worktree.as_ref().map(|w| &w.record) {
            Some(WorktreeRecord::Made(made)) => made.folder.clone(),
            Some(WorktreeRecord::Without(without)) => without.folder.clone(),
            None => self.loadout.folder.clone(),
        }
    }

    /// What waits to be given to the agent of `run`, in the order the seat wants it given: what was given before and not
    /// answered first, each marked as a retry, then what never was given.
    pub fn texts_for(&self, run: &str) -> Vec<Text> {
        let again = self.again.get(run).cloned().unwrap_or_default();
        let find = |id: &String| self.texts.iter().find(|t| &t.id == id).cloned();
        let mut given: Vec<Text> = again
            .iter()
            .filter_map(find)
            .map(|mut t| {
                t.retry = true;
                t
            })
            .collect();
        for id in &self.waiting {
            if !again.contains(id) {
                given.extend(find(id));
            }
        }
        given
    }

    fn fold(&mut self, event: &SeatEvent) {
        match event {
            SeatEvent::SeatOpened(e) => {
                self.opened = true;
                self.name.clone_from(&e.name);
                self.child = e.kind == Kind::Child;
                self.orchestrator.clone_from(&e.orchestrator);
                self.loadout = e.loadout.clone();
                self.worktree = Some(e.worktree.clone());
            }
            SeatEvent::MessageAccepted(e) => {
                if !self.texts.iter().any(|t| t.id == e.text.id) {
                    self.texts.push(e.text.clone());
                    self.waiting.push(e.text.id.clone());
                }
            }
            SeatEvent::RunWished(e) => {
                self.wished.push(e.run.clone());
                self.resume.insert(e.run.clone(), e.resume.clone());
                self.again.insert(e.run.clone(), e.again.clone());
                // What was given and not answered waits again.
                let back: Vec<String> = e
                    .again
                    .iter()
                    .filter(|id| !self.waiting.contains(id))
                    .cloned()
                    .collect();
                self.waiting.splice(0..0, back);
                self.stopped = false;
            }
            SeatEvent::RunnerConnected(e) => {
                self.connected.insert(e.run.clone(), e.pid);
            }
            SeatEvent::HandedOver(e) => self.waiting.retain(|id| id != &e.message),
            SeatEvent::RunEnded(e) => {
                self.ended.insert(e.run.clone());
            }
            SeatEvent::StopWished(e) => self.stop_by = Some(e.stop_by),
            SeatEvent::SeatStopped(_) => self.stopped = true,
            SeatEvent::CloseAsked(_) => self.closing = true,
            SeatEvent::SeatClosed(_) => self.closed = true,
            _ => {}
        }
    }
}
