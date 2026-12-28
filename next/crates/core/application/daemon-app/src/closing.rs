//! Closing a seat with the seats that depend on it: a seat with open children is refused and they are named, or, when asked, they
//! are closed first, the deepest first. A child that is being started while a close runs cannot slip through: starting a child holds
//! the orchestrator's family gate for reading, a close holds it for writing, so one of the two comes first and the other sees it
//! (a close that came first leaves an orchestrator that is closing, and the child is refused; a start that came first has its child
//! in the list, which the close then closes).
//!
//! The gate is a lock in the daemon's memory, and that is allowed because it holds no work and passes none: it only orders two
//! commands that one process, the one writer of the store, takes at once. What a close decides is on record, seat by seat, in the
//! seats' own events (a seat that is closing or closed refuses a new child by what its stream says, never by what the gate says).
//! A daemon that dies in the middle of a close with children loses the gate and nothing else: the seats closed so far stay closed,
//! the rest are open, and the next daemon begins with a gate that is free. The command given again lists the children that are still
//! open and closes them, then the seat; each close is made under the call's own id, so what was done is not done twice.

use angzarr_embedded::Answer;
use angzarr_store_sqlite::sqlx;
use futures::future::BoxFuture;
use futures::FutureExt as _;
use seat::domain::{Caller, CloseSeatRefuses, Origin, SeatClient};

use seat_ports::{At, Moment};

use crate::core::{command_id, Core};
use crate::shop::{root, LIMIT};
use crate::work::stamp;

/// Reached when a child has been closed and its orchestrator, or the rest of its family, has not: a test kills the daemon here.
pub const CHILD_CLOSED: Moment = Moment::new("close-child-closed");

/// Reached when the close of a mother has found that the run of a child still lives, and waits for it: a test holds it there.
pub const CHILD_RUN_WAITED: Moment = Moment::new("close-waits-for-child");

/// How long the end of a run that is already on its way is given after the time of its stop, in real time `[inferred]`.
const END_ON_ITS_WAY: std::time::Duration = std::time::Duration::from_secs(3);

/// What a close kept of a seat's worktree: where, and the small ignored files that are the reason (none when it is unsaved work).
#[derive(Default)]
pub struct Kept {
    pub folder: Option<std::path::PathBuf>,
    pub ignored: Vec<String>,
    /// The folder could not be taken back, and why.
    pub not_removed: Option<seat_ports::NotRemoved>,
}

/// Why a seat was not closed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unclosable {
    NoSuchSeat(String),
    IsClosed(String),
    NotYourChild(String),
    /// The seat has children that are not closed, and was not asked to close them.
    OpenChildren {
        seat: String,
        children: Vec<String>,
    },
    Unavailable(String),
}

fn at_of(moment: angzarr_embedded::Timestamp) -> At {
    At::from_unix(std::time::Duration::from_secs(
        u64::try_from(moment.as_second()).unwrap_or(0),
    ))
}

fn unavailable(why: impl ToString) -> Unclosable {
    Unclosable::Unavailable(why.to_string())
}

impl Core {
    /// The children of a seat that are neither closed nor on their way to it, in the order they were opened.
    pub async fn open_children(&self, seat: &str) -> Result<Vec<String>, Unclosable> {
        let rows = seat_list::list(&self.pool).await.map_err(unavailable)?;
        Ok(rows
            .into_iter()
            .filter(|r| r.child && !r.one_off && r.orchestrator == seat && !r.closed && !r.closing)
            .map(|r| r.name)
            .collect())
    }

    /// Closes the seat, and with `with_children` the seats under it first, each seat's own children before it. Nothing is closed
    /// unless the seat itself may be: a refusal of the seat comes before any child is touched. The answer is the seats closed, in the
    /// order they were closed: the deepest first, the seat last. Asked again under the same call it closes nothing twice.
    pub async fn close_family(
        &self,
        seat: &str,
        caller: Caller,
        call: &str,
        with_children: bool,
    ) -> Result<Vec<String>, Unclosable> {
        self.close_family_of(seat, caller, call, with_children, seat)
            .await?;
        // The family of this call, as it was recorded: also what an earlier try of the same call closed before its connection was lost
        // or its daemon was killed, so that the answer of a repeat names them all.
        sqlx::query_scalar(
            "SELECT seat FROM close_family WHERE call = ? AND root = ? ORDER BY ordinal",
        )
        .bind(call)
        .bind(seat)
        .fetch_all(&self.pool)
        .await
        .map_err(unavailable)
    }

    /// Makes the table of the families that calls closed, if there is none.
    pub async fn create_families(pool: &sqlx::SqlitePool) -> Result<(), sqlx::Error> {
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS close_family (call TEXT NOT NULL, root TEXT NOT NULL, seat TEXT NOT NULL, ordinal INTEGER NOT NULL, PRIMARY KEY (call, root, seat))",
        )
        .execute(pool)
        .await
        .map(|_| ())
    }

    /// Notes that `seat` is closed under the call that closes `root`, before it is: the next try of the call finds it listed, whether or
    /// not the close got as far as the seat.
    async fn note_family(&self, call: &str, root: &str, seat: &str) -> Result<(), Unclosable> {
        sqlx::query(
            "INSERT OR IGNORE INTO close_family (call, root, seat, ordinal) VALUES (?, ?, ?, (SELECT COALESCE(MAX(ordinal), 0) + 1 FROM close_family WHERE call = ? AND root = ?))",
        )
        .bind(call)
        .bind(root)
        .bind(seat)
        .bind(call)
        .bind(root)
        .execute(&self.pool)
        .await
        .map(|_| ())
        .map_err(unavailable)
    }

    fn close_family_of<'a>(
        &'a self,
        seat: &'a str,
        caller: Caller,
        call: &'a str,
        with_children: bool,
        family: &'a str,
    ) -> BoxFuture<'a, Result<Vec<String>, Unclosable>> {
        async move {
            let gate = self.work.family(seat);
            let _held = gate.write().await;
            let facts = self.facts(seat).await.map_err(unavailable)?;
            if !facts.opened {
                return Err(Unclosable::NoSuchSeat(seat.to_owned()));
            }
            let children = self.open_children(seat).await?;
            let mut order = Vec::new();
            if !children.is_empty() {
                // A seat with children is the caller's to close before the children are named or touched. Whether a seat that has
                // none is closed already, is unknown, or was closed by this very call, is the seat's own to answer.
                if caller.origin == Origin::Agent
                    && (caller.seat.is_empty() || caller.seat != facts.orchestrator)
                {
                    return Err(Unclosable::NotYourChild(seat.to_owned()));
                }
                if !with_children {
                    return Err(Unclosable::OpenChildren {
                        seat: seat.to_owned(),
                        children,
                    });
                }
                let mother = Caller {
                    origin: Origin::Agent,
                    seat: seat.to_owned(),
                };
                for child in &children {
                    match self
                        .close_family_of(child, mother.clone(), call, true, family)
                        .await
                    {
                        Ok(mut done) => {
                            order.append(&mut done);
                            self.work.outside.moments.reached(CHILD_CLOSED);
                        }
                        // Closed in the meantime by someone else: nothing is left to close of it.
                        Err(Unclosable::IsClosed(_) | Unclosable::NoSuchSeat(_)) => {}
                        Err(other) => return Err(other),
                    }
                }
            }
            // The children are asked to close, not waited for: the mother goes after the run of each has ended, or she stays open.
            if !children.is_empty() {
                self.await_children_over(seat, &children).await?;
            }
            self.note_family(call, family, seat).await?;
            let shop = self
                .shop()
                .ok_or_else(|| unavailable("the daemon has not started"))?;
            let now = self.work.outside.clock.now();
            let by = stamp(now.checked_add(self.work.stop_wait()).unwrap_or(now));
            let answer = SeatClient::new(shop)
                .close_seat(root(seat))
                .caller(caller)
                .stop_by(by)
                .send(command_id(call, &format!("close/{seat}")), LIMIT)
                .await
                .map_err(unavailable)?;
            match answer {
                Answer::Accepted(_) => {}
                Answer::Refused(CloseSeatRefuses::NoSuchSeat(_)) => {
                    return Err(Unclosable::NoSuchSeat(seat.to_owned()))
                }
                Answer::Refused(CloseSeatRefuses::IsClosed(_)) => {
                    return Err(Unclosable::IsClosed(seat.to_owned()))
                }
                Answer::Refused(CloseSeatRefuses::NotYourChild(_)) => {
                    return Err(Unclosable::NotYourChild(seat.to_owned()))
                }
            }
            order.push(seat.to_owned());
            Ok(order)
        }
        .boxed()
    }

    /// Waits until no run of a child of `seat` lives: the children that were just closed, and those that were closing before. The wait
    /// is bounded by the stop's own force: when its time is over on ctxloom's clock, the end that is on its way is given a moment of
    /// real time, and a run that still lives then keeps the mother open, and the answer names the child `[inferred]`.
    async fn await_children_over(
        &self,
        seat: &str,
        closed_now: &[String],
    ) -> Result<(), Unclosable> {
        let mut children: Vec<String> = closed_now.to_vec();
        let rows = seat_list::list(&self.pool).await.map_err(unavailable)?;
        for row in rows {
            if row.child
                && !row.one_off
                && row.orchestrator == seat
                && !children.contains(&row.name)
            {
                children.push(row.name);
            }
        }
        for child in children {
            let mut ends = self.work.ends();
            let mut waited = false;
            loop {
                let facts = self.facts(&child).await.map_err(unavailable)?;
                if facts.live().is_none() {
                    break;
                }
                if !waited {
                    waited = true;
                    self.work.outside.moments.reached(CHILD_RUN_WAITED);
                }
                let by = facts.stop_by.map(at_of);
                let over = match by {
                    Some(at) => {
                        let clock = self.work.outside.clock.clone();
                        tokio::select! {
                            changed = ends.changed() => { if changed.is_err() { true } else { continue } },
                            () = clock.sleep_until(at) => true,
                        }
                    }
                    None => true,
                };
                if !over {
                    continue;
                }
                // The time is over: an end that is on its way is given a moment of real time to be there.
                let until = tokio::time::Instant::now() + END_ON_ITS_WAY;
                loop {
                    let facts = self.facts(&child).await.map_err(unavailable)?;
                    if facts.live().is_none() {
                        break;
                    }
                    if !matches!(
                        tokio::time::timeout_at(until, ends.changed()).await,
                        Ok(Ok(()))
                    ) {
                        return Err(unavailable(format!(
                            "{seat} is not closed: the run of its child {child} still lives; the child is closing, and {seat} can be closed when its run has ended"
                        )));
                    }
                }
                break;
            }
        }
        Ok(())
    }
}

impl Core {
    /// What became of the worktree of a closed seat (`facts` are its own): given back by the reactor, and asked again here it says what
    /// became of it, the first answer standing.
    pub async fn kept_tree(&self, seat: &str, facts: &crate::facts::SeatFacts) -> Kept {
        use seat_ports::NotRemoved;
        match facts.worktree.as_ref() {
            Some(w) if matches!(w.record, seat::domain::WorktreeRecord::Made(_)) => {
                let closed = self
                    .work
                    .end_tree(crate::default_close_tree::site_of(&self.work, seat))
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
        }
    }
}
