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
use futures::future::BoxFuture;
use futures::FutureExt as _;
use seat::domain::{Caller, CloseSeatRefuses, Origin, SeatClient};

use seat_ports::Moment;

use crate::core::{command_id, Core};
use crate::shop::{root, LIMIT};
use crate::work::stamp;

/// Reached when a child has been closed and its orchestrator, or the rest of its family, has not: a test kills the daemon here.
pub const CHILD_CLOSED: Moment = Moment::new("close-child-closed");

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
    pub fn close_family<'a>(
        &'a self,
        seat: &'a str,
        caller: Caller,
        call: &'a str,
        with_children: bool,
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
                    match self.close_family(child, mother.clone(), call, true).await {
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
}
