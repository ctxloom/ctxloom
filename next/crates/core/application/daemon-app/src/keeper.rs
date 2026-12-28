//! The person's door: what `ctxloom run`, `seat`, `inbox` and `daemon stop` ask of the daemon, answered from the seat's commands and
//! from the projections. A call that changes something is done once under the client's id. A refusal is typed; the client words it.

use std::path::PathBuf;
use std::time::Duration;

use angzarr_embedded::Answer;
use futures::future::BoxFuture;
use futures::FutureExt as _;
use seat::domain::{
    AnswerAskRefuses, AskHow, Caller, ClearSeatRefuses, Origin, ResumeSeatRefuses,
    RetitleSeatRefuses, SeatClient, SeatEvent, SendToSeatRefuses, StopSeatRefuses,
};
use seat_list::{
    ended_after, entries, list, mark_entry, messages_of, row_named, runs_of, turn_has_ended,
    turns_of, Marks,
};
use seat_ports::{
    At, CallId, Cleared, Closed, ClosedChild, DaemonStopped, DoorError, Entry, EntryDetail,
    EntryDone, EntryKind, NotRemoved, OpenSeat, PersonFailure, PersonKeeper, Refusal, Reply,
    ResumeSeat, Retitled, SeatDetail, SeatName, SeatRow, SendTo, Sent, Setting, Started, Stopped,
    TerminalOrder, Transcript, Turn, WatchCursor, Watched, Way,
};
use seat_rules::{seat_root, MessageId};
use words::domain::Way as WordsWay;

use crate::closing::Unclosable;
use crate::core::{command_id, person_call, text_of, times_of, Core, Denied, Opened, Opening};
use crate::default_close_tree::site_of;
use crate::shop::{root, LIMIT};
use crate::watching::{next, Known, Recorded};
use crate::work::stamp;

/// How long a person's answer waits, on ctxloom's clock, to hear how the run took it, before the call says that it waits. [inferred]
const ANSWER_WAIT: Duration = Duration::from_secs(5);

/// Reached when the seat has taken a person's message and its sender has not been told: a scenario holds or kills the daemon here.
pub const TOOK_MESSAGE: seat_ports::Moment = seat_ports::Moment::new("daemon-took-message");

/// How long a stop whose time is over on the clock is given, in real time, for an end that is on its way.
const END_ON_ITS_WAY: std::time::Duration = std::time::Duration::from_secs(3);

/// What a close kept of a seat's worktree: where, and the small ignored files that are the reason (none when it is unsaved work).
#[derive(Default)]
struct Kept {
    folder: Option<std::path::PathBuf>,
    ignored: Vec<String>,
    /// The folder could not be taken back, and why.
    not_removed: Option<NotRemoved>,
}

/// The person's door to the daemon.
#[derive(Clone)]
pub struct Keeper {
    core: Core,
}

fn unavailable(why: impl ToString) -> PersonFailure {
    PersonFailure::Unavailable(DoorError::new(why.to_string()))
}

fn is_closed(seat: &str) -> PersonFailure {
    Refusal::IsClosed {
        seat: seat.to_owned(),
    }
    .into()
}

fn no_seat(seat: &str) -> PersonFailure {
    Refusal::NoSuchSeat {
        seat: seat.to_owned(),
    }
    .into()
}

fn way_of(way: Way) -> WordsWay {
    match way {
        Way::Wake => WordsWay::Wake,
        Way::Steer => WordsWay::Steer,
        Way::Urgent => WordsWay::Urgent,
        Way::Interrupt => WordsWay::Interrupt,
    }
}

/// A word for how an ask ended, as the seat says it.
fn ask_how(how: AskHow) -> &'static str {
    match how {
        AskHow::Answered => "answered",
        AskHow::Declined => "declined",
        AskHow::Closed => "closed",
    }
}

fn person() -> Caller {
    Caller {
        origin: Origin::Person,
        seat: String::new(),
    }
}

/// The daemon's own: it stops every agent, a one-off request's among them, which nobody else may name.
fn daemon() -> Caller {
    Caller {
        origin: Origin::Daemon,
        seat: String::new(),
    }
}

fn at_of(moment: angzarr_embedded::Timestamp) -> At {
    At::from_unix(Duration::from_secs(
        u64::try_from(moment.as_second()).unwrap_or(0),
    ))
}

/// What a refusal of opening says to the person.
fn denied(denied: Denied) -> PersonFailure {
    match denied {
        Denied::Config(refusal) => refusal.into(),
        Denied::NoSuchRole(role) => Refusal::NoSuchRole {
            role,
            roles: Vec::new(),
        }
        .into(),
        Denied::NoContainer(role) => Refusal::NoContainer { role }.into(),
        Denied::PromptsOff(role) => Refusal::PromptsOff { role }.into(),
        Denied::NoOrchestrator(seat) | Denied::NoWorktree(seat) => no_seat(&seat),
        Denied::OrchestratorClosed(seat) => is_closed(&seat),
        Denied::TooLarge { what, size, limit } => Refusal::TooLarge { what, size, limit }.into(),
        Denied::IdUsed(id) => Refusal::IdUsed { id }.into(),
        Denied::Unavailable(why) => unavailable(why),
    }
}

/// The number of a run (`NAME.N`), 0 for one that has none.
fn run_number(run: &str) -> u64 {
    run.rsplit_once('.')
        .and_then(|(_, n)| n.parse::<u64>().ok())
        .unwrap_or(0)
}

impl Keeper {
    pub fn new(core: Core) -> Keeper {
        Keeper { core }
    }

    fn pool(&self) -> &angzarr_store_sqlite::sqlx::SqlitePool {
        &self.core.pool
    }

    fn order_of(&self, opened: &Opened, resume: &str, directory: PathBuf) -> TerminalOrder {
        TerminalOrder {
            seat: SeatName::from(opened.name.as_str()),
            run: opened.run.as_str().into(),
            role: opened.admitted.role.clone(),
            guidance: opened.admitted.guidance.clone(),
            resume: (!resume.is_empty()).then(|| resume.into()),
            directory,
        }
    }

    async fn do_open(&self, call: CallId, asked: OpenSeat) -> Reply<Started> {
        let (opening, task) = match asked.one_off {
            Some(text) => (
                Opening::OneOff {
                    directory: asked.directory.clone(),
                },
                Some(text_of(call.as_str(), &text, WordsWay::Wake, "you")),
            ),
            None => (
                Opening::Terminal {
                    directory: asked.directory.clone(),
                    title: asked.title.unwrap_or_default(),
                },
                None,
            ),
        };
        let opened = self
            .core
            .open(call.as_str(), &asked.role, opening, task)
            .await
            .map_err(denied)?;
        Ok(Started {
            seat: SeatName::from(opened.name.as_str()),
            run: opened.run.as_str().into(),
            prompts_off: opened.admitted.prompts_off,
            order: Some(self.order_of(&opened, "", asked.directory)),
        })
    }

    async fn do_resume(&self, call: CallId, asked: ResumeSeat) -> Reply<Started> {
        let seat = asked.seat.as_str();
        let facts = self.core.facts(seat).await.map_err(unavailable)?;
        if !facts.opened {
            return Err(no_seat(seat));
        }
        let config = &self.core.work.outside.config;
        let admitted = config.admit(&facts.loadout.role)?;
        let settings = config.times()?;
        let shop = self.core.shop().ok_or_else(|| unavailable("not started"))?;
        let answer = SeatClient::new(shop)
            .resume_seat(root(seat))
            .times(times_of(&settings))
            .send(command_id(call.as_str(), &format!("resume/{seat}")), LIMIT)
            .await
            .map_err(unavailable)?;
        let events = match answer {
            Answer::Accepted(accepted) => accepted.events().map_err(unavailable)?,
            Answer::Refused(ResumeSeatRefuses::NoSuchSeat(_)) => return Err(no_seat(seat)),
            Answer::Refused(ResumeSeatRefuses::IsClosed(_)) => return Err(is_closed(seat)),
            Answer::Refused(ResumeSeatRefuses::SeatInUse(in_use)) => {
                return Err(Refusal::SeatInUse {
                    seat: asked.seat,
                    since: at_of(in_use.since),
                    orchestrator: (!in_use.orchestrator.is_empty())
                        .then(|| SeatName::from(in_use.orchestrator.as_str())),
                }
                .into())
            }
        };
        let wished = events
            .into_iter()
            .find_map(|e| match e {
                SeatEvent::RunWished(w) => Some(w),
                _ => None,
            })
            .ok_or_else(|| unavailable("the seat wished no run"))?;
        let opened = Opened {
            name: seat.to_owned(),
            run: wished.run,
            admitted: admitted.clone(),
            loadout: loadout_of(&admitted, &facts),
            notice: Vec::new(),
        };
        // [inferred] A child goes on in the background, as a child: the daemon starts its runner on pipes, and no terminal is given
        // an order. A seat of a person goes on in the terminal that asked.
        let order = (!facts.child).then(|| self.order_of(&opened, &wished.resume, asked.directory));
        Ok(Started {
            seat: asked.seat,
            run: opened.run.as_str().into(),
            prompts_off: admitted.prompts_off,
            order,
        })
    }

    async fn do_send(&self, call: CallId, asked: SendTo) -> Reply<Sent> {
        let text = text_of(call.as_str(), &asked.text, way_of(asked.way), "you");
        self.core
            .fits(asked.seat.as_str(), &text)
            .await
            .map_err(denied)?;
        let answer = self
            .core
            .send(call.as_str(), asked.seat.as_str(), text, person())
            .await
            .map_err(unavailable)?;
        match answer {
            Answer::Accepted(accepted) => {
                // The seat has the message, and the sender has not been told: a scenario holds or kills the daemon here.
                self.core.work.outside.moments.reached(TOOK_MESSAGE);
                Ok(Sent {
                    message: MessageId::from(call.as_str()),
                    resumed: crate::core::woke(&accepted.events().map_err(unavailable)?),
                })
            }
            Answer::Refused(SendToSeatRefuses::NoSuchSeat(_)) => Err(no_seat(asked.seat.as_str())),
            Answer::Refused(SendToSeatRefuses::IsClosed(_)) => Err(is_closed(asked.seat.as_str())),
        }
    }

    /// The moment a stop that is asked for now is ended by force.
    fn stop_by(&self) -> angzarr_embedded::Timestamp {
        let wait = self
            .core
            .work
            .outside
            .config
            .times()
            .map_or(Duration::from_secs(10), |t| t.stop_wait);
        let now = self.core.work.outside.clock.now();
        stamp(now.checked_add(wait).unwrap_or(now))
    }

    async fn do_stop(&self, call: CallId, seat: SeatName) -> Reply<Stopped> {
        self.stop_as(call, seat, person()).await
    }

    async fn stop_as(&self, call: CallId, seat: SeatName, caller: Caller) -> Reply<Stopped> {
        let shop = self.core.shop().ok_or_else(|| unavailable("not started"))?;
        let answer = SeatClient::new(shop)
            .stop_seat(root(seat.as_str()))
            .caller(caller)
            .stop_by(self.stop_by())
            .send(
                command_id(call.as_str(), &format!("stop/{}", seat.as_str())),
                LIMIT,
            )
            .await
            .map_err(unavailable)?;
        match answer {
            // The seat decided: it asked a stop of a run that lives, or it had none. What the list shows is not looked at.
            Answer::Accepted(accepted) => Ok(Stopped {
                had_run: accepted
                    .events()
                    .map_err(unavailable)?
                    .iter()
                    .any(|e| matches!(e, seat::domain::SeatEvent::StopWished(_))),
            }),
            Answer::Refused(StopSeatRefuses::NoSuchSeat(_)) => Err(no_seat(seat.as_str())),
            Answer::Refused(StopSeatRefuses::IsClosed(_)) => Err(is_closed(seat.as_str())),
            Answer::Refused(StopSeatRefuses::NotYourChild(_)) => {
                Err(unavailable("a person may stop any seat"))
            }
        }
    }

    async fn do_retitle(&self, call: CallId, seat: SeatName, title: String) -> Reply<Retitled> {
        let shop = self.core.shop().ok_or_else(|| unavailable("not started"))?;
        // A title that is not given is asked of the model: with none named, nobody would be asked, and the answer must not say so.
        // [inferred] Refused as "not built" (the daemon does not do it as it is set), which the client does not repeat.
        if title.trim().is_empty() && self.core.work.outside.config.title_model().is_empty() {
            return Err(PersonFailure::NotBuilt(DoorError::new(format!(
                "no title is made without a model: the setting `{}` names none. Name one, or give the title as text",
                crate::ports::TITLE_MODEL
            ))));
        }
        let answer = SeatClient::new(shop)
            .retitle_seat(root(seat.as_str()))
            .title(title)
            .caller(person())
            .send(
                command_id(call.as_str(), &format!("retitle/{}", seat.as_str())),
                LIMIT,
            )
            .await
            .map_err(unavailable)?;
        match answer {
            Answer::Accepted(accepted) => {
                let events = accepted.events().map_err(unavailable)?;
                Ok(Retitled {
                    set: events
                        .iter()
                        .any(|e| matches!(e, seat::domain::SeatEvent::TitleSet(_))),
                    asked: events
                        .iter()
                        .any(|e| matches!(e, seat::domain::SeatEvent::TitleWanted(_))),
                })
            }
            Answer::Refused(RetitleSeatRefuses::NoSuchSeat(_)) => Err(no_seat(seat.as_str())),
            Answer::Refused(RetitleSeatRefuses::IsClosed(_)) => Err(is_closed(seat.as_str())),
            Answer::Refused(RetitleSeatRefuses::NotThePerson(_)) => {
                Err(unavailable("only a person sets a title"))
            }
        }
    }

    async fn do_clear(&self, call: CallId, seat: SeatName) -> Reply<Cleared> {
        let shop = self.core.shop().ok_or_else(|| unavailable("not started"))?;
        let answer = SeatClient::new(shop)
            .clear_seat(root(seat.as_str()))
            .caller(person())
            .send(
                command_id(call.as_str(), &format!("clear/{}", seat.as_str())),
                LIMIT,
            )
            .await
            .map_err(unavailable)?;
        match answer {
            Answer::Accepted(accepted) => {
                let wished = accepted.events().map_err(unavailable)?.iter().any(
                    |e| matches!(e, seat::domain::SeatEvent::ClearWished(c) if !c.run.is_empty()),
                );
                // A second clear of a run that is being cleared records nothing, and the run is still there: it is not "no run".
                let under_way = !wished
                    && self
                        .core
                        .facts(seat.as_str())
                        .await
                        .map_err(unavailable)?
                        .clearing
                        .is_some();
                Ok(Cleared {
                    had_run: wished || under_way,
                })
            }
            Answer::Refused(ClearSeatRefuses::NoSuchSeat(_)) => Err(no_seat(seat.as_str())),
            Answer::Refused(ClearSeatRefuses::IsClosed(_)) => Err(is_closed(seat.as_str())),
            Answer::Refused(ClearSeatRefuses::NotClearable(_)) => Err(Refusal::NotClearable {
                seat: seat.to_string(),
            }
            .into()),
            Answer::Refused(ClearSeatRefuses::NotYourChild(_)) => {
                Err(unavailable("a person may clear any seat that is a child"))
            }
        }
    }

    /// The time for a stop is over on ctxloom's clock: an end that was already on its way (the agent has gone, and its end is being
    /// recorded) is given a moment of real time to be there, so that a clock that jumps past the time does not call a stop that
    /// is done "not over". `[inferred]` The moment is [`END_ON_ITS_WAY`].
    ///
    /// When 3 seconds are not enough, the answer is "not over": the person's `seat stop` ends with a failure that says the stop
    /// was asked and its time passed, that the seat is stopping still, and where to look again (`seat show`). The stop goes on
    /// all the same: the daemon has ended the runner and its agent by force, and the run's end is recorded when it comes.
    async fn ended_on_its_way(
        &self,
        seat: &str,
        ends: &mut tokio::sync::watch::Receiver<u64>,
    ) -> Reply<bool> {
        let until = tokio::time::Instant::now() + END_ON_ITS_WAY;
        loop {
            let facts = self.core.facts(seat).await.map_err(unavailable)?;
            if facts.live().is_none() {
                return Ok(true);
            }
            match tokio::time::timeout_at(until, ends.changed()).await {
                Ok(Ok(())) => {}
                _ => return Ok(false),
            }
        }
    }

    /// Waits until the seat has no run that lives, or until `by` (the moment its stop is ended by force) if there is one. True
    /// when the run ended. Told when a run ends, never looking at an interval: it subscribes, then looks, then waits.
    async fn wait_end(&self, seat: &str, bounded: bool) -> Reply<bool> {
        let mut ends = self.core.work.ends();
        loop {
            let facts = self.core.facts(seat).await.map_err(unavailable)?;
            if !facts.opened {
                return Err(no_seat(seat));
            }
            if facts.live().is_none() {
                return Ok(true);
            }
            let deadline = facts.stop_by.filter(|_| bounded).map(at_of);
            match deadline {
                Some(at) => {
                    let clock = self.core.work.outside.clock.clone();
                    tokio::select! {
                        changed = ends.changed() => if changed.is_err() { return Ok(false) },
                        () = clock.sleep_until(at) => return self.ended_on_its_way(seat, &mut ends).await,
                    }
                }
                None => {
                    if ends.changed().await.is_err() {
                        return Ok(false);
                    }
                }
            }
        }
    }

    /// The turns the transcript holds, and those that only a kept record holds: a turn that was told to no daemon, and, of a run whose
    /// runner is gone, the turn that the runner was cut off in. Only what the transcript does not hold.
    async fn do_transcript(&self, seat: SeatName) -> Reply<Transcript> {
        let name = seat.as_str();
        // A one-off request is no seat, and is named by its run: its record is on record, and is read by the run's name.
        let of_run = crate::work::seat_of(name);
        let row = match row_named(self.pool(), name).await.map_err(unavailable)? {
            Some(row) if !row.one_off => Some(row),
            _ if of_run != name => row_named(self.pool(), of_run)
                .await
                .map_err(unavailable)?
                .filter(|r| r.one_off),
            _ => None,
        };
        let row = row.ok_or_else(|| no_seat(name))?;
        if row.one_off {
            return Ok(Transcript {
                turns: turns_of(self.pool(), &row.root)
                    .await
                    .map_err(unavailable)?,
                behind: false,
            });
        }
        let root = seat_root(name);
        let turns = turns_of(self.pool(), &root).await.map_err(unavailable)?;
        let (held, _) = ended_after(self.pool(), &root, 0)
            .await
            .map_err(unavailable)?;
        let facts = self.core.facts(name).await.map_err(unavailable)?;
        let lock_held = self.core.work.outside.locks.is_held(&seat).unwrap_or(true);
        let number = run_number;
        let mut all: Vec<(u64, u32, Turn)> = turns
            .into_iter()
            .zip(&held)
            .map(|(turn, key)| (number(&key.run), key.turn, turn))
            .collect();
        let last = facts.wished.last().cloned();
        let mut behind = false;
        for run in &facts.wished {
            // The runner of a run that a later one followed is gone; that of the latest is gone when nobody holds the seat's lock. A runner that
            // lives has told the daemon what it can, and what it kept while the daemon was away (it tells it again after a wait) is read from
            // its record all the same, the turns that ended and no more: a turn that runs is no cut turn.
            let live = lock_held && Some(run) == last.as_ref();
            let runner = if live {
                seat_ports::Runner::Lives
            } else {
                seat_ports::Runner::Gone
            };
            let record = match self.core.work.kept(run, runner).await {
                crate::work::Kept::Read(record) => record,
                crate::work::Kept::Behind => {
                    behind = true;
                    continue;
                }
                crate::work::Kept::None => continue,
            };
            let told = |turn: u32| held.iter().any(|k| &k.run == run && k.turn == turn);
            for done in record.finished.iter().filter(|f| !told(f.turn)) {
                let messages = messages_of(self.pool(), &root, &done.messages)
                    .await
                    .map_err(unavailable)?;
                let how = match done.how {
                    words::domain::TurnEnd::Answered => seat_ports::TurnHow::Answered,
                    words::domain::TurnEnd::Failed => seat_ports::TurnHow::Failed,
                    words::domain::TurnEnd::Cut => seat_ports::TurnHow::Cut,
                    words::domain::TurnEnd::Limit => seat_ports::TurnHow::Limit,
                };
                all.push((
                    number(run),
                    done.turn,
                    Turn {
                        messages,
                        text: done.text.clone(),
                        how,
                        cut: how == seat_ports::TurnHow::Cut,
                    },
                ));
            }
            if let Some(cut) = record
                .cut
                .filter(|_| !live)
                .filter(|c| !told(c.turn) && !record.finished.iter().any(|f| f.turn == c.turn))
            {
                let messages = messages_of(self.pool(), &root, &cut.messages)
                    .await
                    .map_err(unavailable)?;
                all.push((
                    number(run),
                    cut.turn,
                    Turn {
                        messages,
                        text: cut.text,
                        how: seat_ports::TurnHow::Cut,
                        cut: true,
                    },
                ));
            }
        }
        all.sort_by_key(|(run, turn, _)| (*run, *turn));
        Ok(Transcript {
            turns: all.into_iter().map(|(_, _, turn)| turn).collect(),
            behind,
        })
    }

    /// What a watcher is shown next, waiting until there is something. Subscribed first, looked at second, waited for third: a turn
    /// that ends or a piece that comes in between is not missed.
    async fn do_watch(&self, seat: SeatName, mut cursor: WatchCursor) -> Reply<Watched> {
        let name = seat.as_str();
        let work = &self.core.work;
        let mut news = work.texts.changes();
        let mut ends = work.ends();
        loop {
            news.borrow_and_update();
            ends.borrow_and_update();
            let facts = self.core.facts(name).await.map_err(unavailable)?;
            if !facts.opened {
                return Err(no_seat(name));
            }
            let root = seat_root(name);
            let (ended, last) = ended_after(self.pool(), &root, cursor.after)
                .await
                .map_err(unavailable)?;
            let open = work.texts.of(name);
            let open_ended = match &open {
                Some(o) => turn_has_ended(self.pool(), &root, &o.run, o.turn)
                    .await
                    .map_err(unavailable)?,
                None => false,
            };
            let recorded = if facts.live().is_none() {
                self.recorded_turns(&ended, open.as_ref()).await
            } else {
                Vec::new()
            };
            let known = Known {
                ended: if cursor.begun { &ended } else { &[] },
                last,
                open: open.as_ref(),
                open_ended,
                live: facts.live().is_some(),
                closed: facts.closed,
                recorded: &recorded,
            };
            let (items, next_cursor) = next(&cursor, &known);
            if !items.is_empty() {
                return Ok(Watched {
                    items,
                    cursor: next_cursor,
                });
            }
            cursor = next_cursor;
            // A watch that has nothing to show waits: a test that must have a watcher in place before anything happens waits for this.
            work.outside
                .moments
                .reached(seat_ports::Moment::of_seat(name, "watching"));
            tokio::select! {
                changed = news.changed() => if changed.is_err() { return Err(unavailable("the daemon is ending")) },
                changed = ends.changed() => if changed.is_err() { return Err(unavailable("the daemon is ending")) },
            }
        }
    }

    /// The record's text of the ended turns whose text the daemon let go, where the runner of their run is gone: read only then.
    async fn recorded_turns(
        &self,
        ended: &[seat_list::Ended],
        open: Option<&crate::open_text::Open>,
    ) -> Vec<Recorded> {
        let mut recorded = Vec::new();
        for turn in ended
            .iter()
            .filter(|e| e.pieces > 0 && open.is_none_or(|o| o.run != e.run || o.turn != e.turn))
        {
            let Some(read) = self.core.work.recorded(&turn.run).await else {
                continue;
            };
            if let Some(done) = read.finished.iter().find(|f| f.turn == turn.turn) {
                recorded.push(Recorded {
                    run: turn.run.clone(),
                    turn: turn.turn,
                    text: done.text.clone(),
                });
            }
        }
        recorded
    }

    /// What became of a closed seat's worktree: where it is kept, if it is. The seat is closed when its run is over; the worktree is
    /// given back by the reactor, and asked again here it says what became of it, never both at once.
    async fn kept_of(&self, seat: &str) -> Reply<Kept> {
        self.core.work.texts.forget(seat);
        self.wait_end(seat, false).await?;
        let facts = self.core.facts(seat).await.map_err(unavailable)?;
        Ok(match facts.worktree.as_ref() {
            Some(w) if matches!(w.record, seat::domain::WorktreeRecord::Made(_)) => {
                let closed = self
                    .core
                    .work
                    .close_tree(site_of(&self.core.work, seat))
                    .await;
                match closed {
                    Ok(tree_ports::Closed::Kept {
                        folder, because, ..
                    }) => match because {
                        tree_ports::KeptBecause::SmallIgnored { files } => Kept {
                            folder: Some(folder),
                            ignored: files,
                            not_removed: None,
                        },
                        // What git would not remove: the folder stays, and not for unsaved work.
                        tree_ports::KeptBecause::GitRefused { why } => Kept {
                            not_removed: Some(NotRemoved {
                                folder: folder.clone(),
                                why,
                            }),
                            folder: Some(folder),
                            ignored: Vec::new(),
                        },
                        _ => Kept {
                            folder: Some(folder),
                            ..Kept::default()
                        },
                    },
                    // The close itself failed (git, a lock, no right): the seat is closed, and the folder may still be there.
                    Err(error) => Kept {
                        not_removed: Some(NotRemoved {
                            folder: facts
                                .worktree
                                .as_ref()
                                .and_then(|w| match &w.record {
                                    seat::domain::WorktreeRecord::Made(made) => {
                                        Some(std::path::PathBuf::from(&made.folder))
                                    }
                                    _ => None,
                                })
                                .unwrap_or_default(),
                            why: error.to_string(),
                        }),
                        ..Kept::default()
                    },
                    _ => Kept::default(),
                }
            }
            _ => Kept::default(),
        })
    }

    async fn do_close(&self, call: CallId, seat: SeatName, with_children: bool) -> Reply<Closed> {
        let order = self
            .core
            .close_family(seat.as_str(), person(), call.as_str(), with_children)
            .await
            .map_err(|refused| match refused {
                Unclosable::NoSuchSeat(seat) => no_seat(&seat),
                Unclosable::IsClosed(seat) => is_closed(&seat),
                Unclosable::NotYourChild(_) => unavailable("a person may close any seat"),
                Unclosable::OpenChildren { seat, children } => {
                    Refusal::HasOpenChildren { seat, children }.into()
                }
                Unclosable::Unavailable(why) => unavailable(why),
            })?;
        let mut children = Vec::new();
        let mut kept_here = Kept::default();
        for closed in order {
            let kept = self.kept_of(&closed).await?;
            if closed == seat.as_str() {
                kept_here = kept;
            } else {
                children.push(ClosedChild {
                    seat: SeatName::from(closed.as_str()),
                    kept_worktree: kept.folder,
                    kept_ignored: kept.ignored,
                    not_removed: kept.not_removed,
                });
            }
        }
        Ok(Closed {
            seat,
            kept_worktree: kept_here.folder,
            kept_ignored: kept_here.ignored,
            not_removed: kept_here.not_removed,
            children,
        })
    }

    async fn do_entry(&self, name: &str) -> Reply<seat_list::EntryRow> {
        let found = entries(self.pool())
            .await
            .map_err(unavailable)?
            .into_iter()
            .find(|e| e.entry.name == name);
        found.ok_or_else(|| {
            Refusal::NoSuchEntry {
                entry: name.to_owned(),
            }
            .into()
        })
    }

    /// The person answers an ask. The answer is recorded in the seat first, and only then passed on to the run, which holds the turn
    /// and decides: it may refuse it as too late (the ask ended), and then the person is told so. A runner that cannot be reached
    /// is told of too: the answer is recorded and waits, and the same answer given again is passed on again.
    async fn do_answer(&self, call: CallId, name: String, option: String) -> Reply<EntryDone> {
        let row = self.do_entry(&name).await?;
        if let Some((how, since)) = row.mark {
            return Err(Refusal::EntryEnded {
                entry: name,
                since,
                how: how.word().to_owned(),
            }
            .into());
        }
        if row.entry.kind != EntryKind::Permission {
            return Err(Refusal::WrongKind {
                entry: name,
                kinds: vec![EntryKind::Permission],
            }
            .into());
        }
        let shop = self.core.shop().ok_or_else(|| unavailable("not started"))?;
        // Subscribed before the record is made: an end that comes at once is not missed.
        let mut ends = self.core.work.ends();
        let now = self.core.work.outside.clock.now();
        let until = now.checked_add(ANSWER_WAIT).unwrap_or(now);
        let recorded = SeatClient::new(shop)
            .answer_ask(root(&row.seat))
            .call(row.message.clone())
            .option(option.clone())
            .caller(person())
            .at(stamp(now))
            .send(command_id(call.as_str(), "answer"), LIMIT)
            .await
            .map_err(unavailable)?;
        match recorded {
            Answer::Accepted(_) => {}
            Answer::Refused(AnswerAskRefuses::AskOver(over)) => {
                return Err(Refusal::EntryEnded {
                    entry: name,
                    since: at_of(over.at),
                    how: ask_how(over.how).to_owned(),
                }
                .into())
            }
            Answer::Refused(AnswerAskRefuses::NotAnOption(not)) => {
                return Err(Refusal::NotAnOption {
                    entry: name,
                    options: not.options,
                }
                .into())
            }
            Answer::Refused(_) => return Err(unavailable("the ask could not be answered")),
        }
        // The record is made; the daemon passes it on by itself (`reactor-answer-to-run`). The person's call waits for how it came out
        // for a short time of ctxloom's clock, and otherwise says that the answer waits.
        Ok(
            match self
                .await_end(&row.seat, &row.message, until, &mut ends)
                .await?
            {
                None => EntryDone {
                    name,
                    waits: true,
                    late: false,
                },
                Some(how) => EntryDone {
                    name,
                    waits: false,
                    late: how != AskHow::Answered,
                },
            },
        )
    }

    /// How the ask of `call` ended, once it has: told when an ask ends, never looking at an interval. `None` when the clock reaches
    /// `until` (the moment the answer was made and [`ANSWER_WAIT`]) first.
    async fn await_end(
        &self,
        seat: &str,
        call: &str,
        until: At,
        ends: &mut tokio::sync::watch::Receiver<u64>,
    ) -> Reply<Option<AskHow>> {
        let clock = self.core.work.outside.clock.clone();
        loop {
            let facts = self.core.facts(seat).await.map_err(unavailable)?;
            if let Some(how) = facts.ask_ends.get(call) {
                return Ok(Some(*how));
            }
            tokio::select! {
                changed = ends.changed() => if changed.is_err() { return Ok(None) },
                () = clock.sleep_until(until) => return Ok(None),
            }
        }
    }

    async fn do_resend(&self, _call: CallId, name: String) -> Reply<EntryDone> {
        let row = self.do_entry(&name).await?;
        if let Some((how, since)) = row.mark {
            return Err(Refusal::EntryEnded {
                entry: name,
                since,
                how: how.word().to_owned(),
            }
            .into());
        }
        if row.entry.kind != EntryKind::MayBeLost {
            return Err(Refusal::WrongKind {
                entry: name,
                kinds: vec![EntryKind::MayBeLost],
            }
            .into());
        }
        // The message is given to the seat again, as the person's wish: a message of its own, under this call's id.
        let sender = row.sender.clone();
        let from = if sender == row.seat || sender == "you" {
            "you"
        } else {
            sender.as_str()
        };
        // Named by the entry, not by the call: a resend that is repeated (the daemon died after it sent and before it marked the entry) is
        // a new call with a new id, and is the same message to the seat, which holds it once.
        let id = format!("resend/{name}");
        let text = text_of(&id, &row.entry.what, WordsWay::Wake, from);
        let answer = self
            .core
            .send(&id, &row.seat, text, person())
            .await
            .map_err(unavailable)?;
        match answer {
            Answer::Refused(SendToSeatRefuses::NoSuchSeat(_)) => return Err(no_seat(&row.seat)),
            Answer::Refused(SendToSeatRefuses::IsClosed(_)) => return Err(is_closed(&row.seat)),
            Answer::Accepted(_) => {}
        }
        self.mark(&name, Marks::Resent).await?;
        Ok(EntryDone {
            name,
            waits: false,
            late: false,
        })
    }

    async fn mark(&self, name: &str, how: Marks) -> Reply<()> {
        let now = self.core.work.outside.clock.now();
        mark_entry(self.pool(), name, how, now)
            .await
            .map_err(unavailable)
    }

    async fn do_dismiss(&self, name: String) -> Reply<EntryDone> {
        let row = self.do_entry(&name).await?;
        if let Some((how, since)) = row.mark {
            return Err(Refusal::EntryEnded {
                entry: name,
                since,
                how: how.word().to_owned(),
            }
            .into());
        }
        // An ask is waited for: it ends by its answer, its time or its turn, and the person cannot put it away.
        if row.entry.kind == EntryKind::Permission {
            return Err(Refusal::WrongKind {
                entry: name,
                kinds: vec![EntryKind::Permission],
            }
            .into());
        }
        self.mark(&name, Marks::Dismissed).await?;
        Ok(EntryDone {
            name,
            waits: false,
            late: false,
        })
    }

    async fn do_stop_daemon(&self, call: CallId, with_agents: bool) -> Reply<DaemonStopped> {
        let rows = list(self.pool()).await.map_err(unavailable)?;
        if !with_agents {
            let running = rows.iter().filter(|r| r.live).count();
            return Ok(DaemonStopped {
                ended: 0,
                running: u32::try_from(running).unwrap_or(u32::MAX),
            });
        }
        // A seat is to be stopped when its agent lives, or when its restart is due (it would run again at the next start of the daemon). A
        // seat that is closed meanwhile, or one that is not there any more, is no reason to leave the others; a seat that was opened after
        // the list was read is found by reading it again, until a pass finds none that was not stopped.
        let (mut ended, mut running) = (0_u32, 0_u32);
        let mut asked: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        let mut rows = rows;
        self.core.work.outside.moments.reached(STOP_LISTED);
        for _ in 0..MOST_PASSES {
            let to_stop: Vec<(String, bool)> = rows
                .iter()
                .filter(|r| !r.closed && !r.stopped && (r.live || r.due_at > 0))
                .filter(|r| !asked.contains(&r.name))
                .map(|r| (r.name.clone(), r.live))
                .collect();
            // A seat that is stopping or closing already, and whose agent lives yet, is not stopped again: it is waited for and
            // counted, as the others are (the list shows it as stopped as soon as the stop is recorded, while the run takes its grace).
            let to_wait: Vec<String> = rows
                .iter()
                .filter(|r| (r.closed || r.stopped) && r.live)
                .filter(|r| !asked.contains(&r.name))
                .map(|r| r.name.clone())
                .collect();
            if to_stop.is_empty() && to_wait.is_empty() {
                break;
            }
            let mut waiting = Vec::new();
            for seat in &to_wait {
                asked.insert(seat.clone());
                waiting.push((seat, true));
            }
            for (seat, live) in &to_stop {
                asked.insert(seat.clone());
                let id = CallId::from(format!("{}/{seat}", call.as_str()));
                match self
                    .stop_as(id, SeatName::from(seat.as_str()), daemon())
                    .await
                {
                    // The list may be older than the seat: a restart that fell due since is a run that lives now, and the seat says so.
                    Ok(stopped) => waiting.push((seat, *live || stopped.had_run)),
                    // Closed or gone meanwhile: nothing is left of it to stop.
                    Err(PersonFailure::Refused(_)) => {}
                    Err(other) => return Err(other),
                }
            }
            for (seat, live) in waiting {
                match (live, self.wait_end(seat, true).await) {
                    (true, Ok(true)) => ended += 1,
                    (true, _) => running += 1,
                    (false, _) => {}
                }
            }
            rows = list(self.pool()).await.map_err(unavailable)?;
        }
        Ok(DaemonStopped { ended, running })
    }
}

/// The stop of the daemon has read the list and has stopped none of its seats yet: a test holds here to let a restart fall due.
pub const STOP_LISTED: seat_ports::Moment = seat_ports::Moment::new("daemon-stop-listed");

/// How many times the list is read again for seats that were opened while the daemon was stopping the others.
const MOST_PASSES: usize = 8;

fn loadout_of(
    admitted: &crate::ports::Admitted,
    facts: &crate::facts::SeatFacts,
) -> words::domain::Loadout {
    crate::core::loadout_of(admitted, &facts.folder(), &facts.loadout.branch)
}

/// The call as the daemon holds it, the person's own.
fn scoped(call: CallId) -> CallId {
    CallId::from(person_call(call.as_str()))
}

impl PersonKeeper for Keeper {
    fn open_seat(&self, call: CallId, asked: OpenSeat) -> BoxFuture<'_, Reply<Started>> {
        self.do_open(scoped(call), asked).boxed()
    }

    fn resume_seat(&self, call: CallId, asked: ResumeSeat) -> BoxFuture<'_, Reply<Started>> {
        self.do_resume(scoped(call), asked).boxed()
    }

    fn send(&self, call: CallId, asked: SendTo) -> BoxFuture<'_, Reply<Sent>> {
        self.do_send(scoped(call), asked).boxed()
    }

    fn stop_seat(&self, call: CallId, seat: SeatName) -> BoxFuture<'_, Reply<Stopped>> {
        self.do_stop(scoped(call), seat).boxed()
    }

    fn clear_seat(&self, call: CallId, seat: SeatName) -> BoxFuture<'_, Reply<Cleared>> {
        self.do_clear(scoped(call), seat).boxed()
    }

    fn retitle_seat(
        &self,
        call: CallId,
        seat: SeatName,
        title: String,
    ) -> BoxFuture<'_, Reply<Retitled>> {
        self.do_retitle(scoped(call), seat, title).boxed()
    }

    fn close_seat(&self, call: CallId, seat: SeatName) -> BoxFuture<'_, Reply<Closed>> {
        self.do_close(scoped(call), seat, false).boxed()
    }

    fn close_seat_with_children(
        &self,
        call: CallId,
        seat: SeatName,
    ) -> BoxFuture<'_, Reply<Closed>> {
        self.do_close(scoped(call), seat, true).boxed()
    }

    fn list_seats(&self) -> BoxFuture<'_, Reply<Vec<SeatRow>>> {
        async move {
            let rows = list(self.pool()).await.map_err(unavailable)?;
            Ok(rows
                .iter()
                .filter(|r| !r.one_off)
                .map(seat_list::ListRow::row)
                .collect())
        }
        .boxed()
    }

    fn show_seat(&self, seat: SeatName) -> BoxFuture<'_, Reply<SeatDetail>> {
        async move {
            let row = row_named(self.pool(), seat.as_str())
                .await
                .map_err(unavailable)?
                .filter(|r| !r.one_off)
                .ok_or_else(|| no_seat(seat.as_str()))?;
            let runs = runs_of(self.pool(), &row.root).await.map_err(unavailable)?;
            let mut detail = row.detail(&runs);
            detail.children = list(self.pool())
                .await
                .map_err(unavailable)?
                .iter()
                .filter(|other| other.orchestrator == seat.as_str())
                .map(|other| SeatName::from(other.name.as_str()))
                .collect();
            Ok(detail)
        }
        .boxed()
    }

    fn transcript(&self, seat: SeatName) -> BoxFuture<'_, Reply<Transcript>> {
        self.do_transcript(seat).boxed()
    }

    fn watch(&self, seat: SeatName, cursor: WatchCursor) -> BoxFuture<'_, Reply<Watched>> {
        self.do_watch(seat, cursor).boxed()
    }

    fn wait_stopped(&self, seat: SeatName) -> BoxFuture<'_, Reply<bool>> {
        async move {
            let row = row_named(self.pool(), seat.as_str())
                .await
                .map_err(unavailable)?;
            if row.is_some_and(|r| r.one_off) {
                return Err(no_seat(seat.as_str()));
            }
            self.wait_end(seat.as_str(), true).await
        }
        .boxed()
    }

    fn list_inbox(&self, ended: bool) -> BoxFuture<'_, Reply<Vec<Entry>>> {
        async move {
            let rows = entries(self.pool()).await.map_err(unavailable)?;
            Ok(rows
                .into_iter()
                .filter(|r| ended || r.mark.is_none())
                .map(|r| r.entry)
                .collect())
        }
        .boxed()
    }

    fn show_entry(&self, name: String) -> BoxFuture<'_, Reply<EntryDetail>> {
        async move {
            let row = self.do_entry(&name).await?;
            if let Some((how, since)) = row.mark {
                return Err(Refusal::EntryEnded {
                    entry: name,
                    since,
                    how: how.word().to_owned(),
                }
                .into());
            }
            Ok(EntryDetail {
                detail: row.entry.what.clone(),
                options: row.options.clone(),
                entry: row.entry,
            })
        }
        .boxed()
    }

    fn answer_entry(
        &self,
        call: CallId,
        name: String,
        answer: String,
    ) -> BoxFuture<'_, Reply<EntryDone>> {
        self.do_answer(call, name, answer).boxed()
    }

    fn resend_entry(&self, call: CallId, name: String) -> BoxFuture<'_, Reply<EntryDone>> {
        self.do_resend(scoped(call), name).boxed()
    }

    fn dismiss_entry(&self, _: CallId, name: String) -> BoxFuture<'_, Reply<EntryDone>> {
        self.do_dismiss(name).boxed()
    }

    fn stop_daemon(&self, call: CallId, with_agents: bool) -> BoxFuture<'_, Reply<DaemonStopped>> {
        self.do_stop_daemon(scoped(call), with_agents).boxed()
    }

    fn settings(&self) -> BoxFuture<'_, Reply<Vec<Setting>>> {
        async move {
            self.core
                .work
                .outside
                .config
                .listing()
                .map_err(PersonFailure::from)
        }
        .boxed()
    }
}
