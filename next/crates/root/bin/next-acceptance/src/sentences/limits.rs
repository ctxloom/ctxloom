//! The provider's usage limit, as the lists show it and as a child goes on after it. The time the provider names is a time on
//! ctxloom's clock that the scenario fixed when the limit was reached (`World::limit_lifts_at`).

use serde_json::json;

use super::more::{lift_comes, lift_comes_by};
use super::{sentence, Sentence};
use crate::reasons::{expect, wrong};
use crate::said::clock_time;
use crate::world::World;

/// What the two scenarios "A real program ..." say of their provider: a real limit cannot be forced, and a test must not try to
/// reach one, so they stay `@pending` with this reason.
const REAL_LIMIT: &str = "a real program at a real usage limit: the provider's refusal cannot be forced from a test, and none is to be reached; what Claude prints at a limit is known from its documentation and from the stand-in's stream of it, not measured";

pub fn add(t: &mut Vec<Sentence>) {
    real(t);
    lists(t);
    time(t);
    retries(t);
}

/// `usage limit until 18:42`, or `usage limit` when no time is known.
const LIMIT: &str = "usage limit";

/// The state of `worker` as the list shows it, once it is (or is no longer) at its limit. The lists are read from projections, which
/// may be behind the record by a moment: a change on its way is waited for, as a run's end is (the backstop is the deadline).
fn at_limit_when(
    w: &mut World,
    worker: &str,
    shown: bool,
) -> Result<(bool, String), crate::reasons::Failure> {
    let until = std::time::Instant::now() + w.list_wait;
    loop {
        let state = w.worker_row(worker)?.state;
        let at = state.starts_with(LIMIT);
        if at == shown || std::time::Instant::now() >= until {
            return Ok((at, state));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

fn at_limit(w: &mut World, worker: &str) -> Result<Option<String>, crate::reasons::Failure> {
    let (at, state) = at_limit_when(w, worker, true)?;
    Ok(at.then_some(state))
}

fn lists(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"the worker list and the deck show @Q at its usage limit, and the time that the provider named"#,
        |w, a| {
            let at = w
                .limit_lifts_at
                .ok_or_else(|| wrong("the provider named no time"))?;
            let state = at_limit(w, a.get(1))?.ok_or_else(|| {
                wrong(format!(
                    "the worker list does not show {} at its usage limit",
                    a.get(1)
                ))
            })?;
            expect(state.contains(&clock_time(at)), || {
                format!(
                    "the list says {state:?}, not the time {} that the provider named",
                    clock_time(at)
                )
            })
        },
    );
    sentence(
        t,
        r#"the worker list and the deck no longer show @Q at its usage limit"#,
        |w, a| {
            let (_, state) = at_limit_when(w, a.get(1), false)?;
            expect(!state.starts_with(LIMIT), || {
                format!("the worker list still shows {} at {state:?}", a.get(1))
            })
        },
    );
    sentence(
        t,
        r#"the worker list and the deck say that the bus is (?:away|no longer away)"#,
        |_, _| {
            Err(crate::reasons::undecided(
                "how the worker list says that the bus is away: the proposal has the states of a worker, and none for the bus",
            ))
        },
    );
    sentence(
        t,
        r#"the worker list and the deck no longer say that the bus is away"#,
        |_, _| {
            Err(crate::reasons::undecided(
                "how the worker list says that the bus is away: the proposal has the states of a worker, and none for the bus",
            ))
        },
    );
    sentence(
        t,
        r#"the bus (?:was tried again after waits, none shorter than the one before it|can start again, and the next wait passes)"#,
        |_, _| {
            Err(crate::reasons::undecided(
                "how a test sees the bus tried again, and makes it unable to start and then able: the supervisor finds nats-server beside the program, which a test could remove and put back only from a copy of the program of its own",
            ))
        },
    );
}

fn time(t: &mut Vec<Sentence>) {
    sentence(t, r"the time that the provider named has come", |w, _| {
        lift_comes(w, 0)
    });
    sentence(
        t,
        r"it is just before the time that the provider named",
        |w, _| lift_comes(w, 1),
    );
    sentence(
        t,
        r"that time and (\d+) days after it have passed on ctxloom's clock",
        |w, a| {
            // A worker that was stopped at its limit has no alarm for the lift.
            lift_comes_by(w, 0, false)?;
            w.pass(std::time::Duration::from_secs(a.n(1) as u64 * 86_400))
        },
    );
}

/// The newest start of the worker's agent, as the count of agents started.
fn started(w: &World, worker: &str) -> usize {
    w.agent(worker).events_of("start").len()
}

/// Passes ctxloom's clock to the moment at which the program says that it tries again (the list's "usage limit until"), until another
/// agent of `worker` has been started, and says how long that was on the clock: the wait is the program's own, and not the size of a
/// step of the scenario that could see a start late. Nothing moves the clock before the program has said when: a sleeper that is
/// earlier is passed on the way, one that is later is not (the list says "usage limit" from a run's end, and the time from the restart
/// that follows it, which is when the program's own alarm is set).
fn until_started_again(w: &mut World, worker: &str) -> Result<u64, crate::reasons::Failure> {
    use worker_ports::Clock;
    let before = started(w, worker);
    let began = w.d.clock.now();
    w.d.assert_something_runs(&format!("a new agent of {worker}"))?;
    let elapsed = |w: &World| {
        w.d.clock
            .now()
            .since_epoch()
            .saturating_sub(began.since_epoch())
    };
    let looked = std::time::Instant::now();
    while started(w, worker) == before {
        if elapsed(w).as_secs() >= LONGEST_TO_WAIT {
            return Err(wrong(format!(
                "no new agent of {worker} was started in {LONGEST_TO_WAIT} seconds on ctxloom's clock"
            )));
        }
        let now = w.d.clock.now();
        let row = w.worker_row(worker)?;
        let said = row
            .until
            .map(std::time::Duration::from_secs)
            .filter(|until| row.kind == "usage-limit" && *until > now.since_epoch());
        let due = said
            .zip(w.d.clock.next_due())
            .filter(|(said, due)| due.since_epoch() < *said + std::time::Duration::from_secs(1))
            .map(|(said, due)| (due, said));
        let Some((due, said)) = due else {
            if looked.elapsed() > crate::agent_handle::deadline() {
                return Err(wrong(format!(
                    "{worker} does not say when it tries again: its state is {}",
                    row.state
                )));
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
            continue;
        };
        w.d.clock.set(due).map_err(|e| wrong(e.to_string()))?;
        if due.since_epoch() >= said {
            w.wait_event(worker, "start", before + 1)?;
        }
    }
    Ok(elapsed(w).as_secs())
}

/// A backstop for one wait: a day.
const LONGEST_TO_WAIT: u64 = 86_400;

fn retries(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"the clock passes each wait in turn until @Q has met the limit (\d+) more times"#,
        |w, a| {
            let worker = a.get(1).to_string();
            w.limit_waits.clear();
            w.limit_listed.clear();
            for _ in 0..a.n(2) {
                let wait = until_started_again(w, &worker)?;
                w.limit_waits.push(wait);
                let met = w.agent(&worker).events_of("limit-reached").len();
                w.wait_event(&worker, "limit-reached", met.max(1))?;
                let listed = at_limit(w, &worker)?.is_some();
                w.limit_listed.push(listed);
            }
            Ok(())
        },
    );
    sentence(
        t,
        r"each of those waits was longer than the one before it",
        |w, _| {
            let waits = w.limit_waits.clone();
            expect(
                waits.len() >= 2 && waits.windows(2).all(|p| p[1] > p[0]),
                || format!("the waits were {waits:?} seconds"),
            )
        },
    );
    sentence(
        t,
        r#"after each of them the worker list showed @Q at its usage limit"#,
        |w, _| {
            let listed = w.limit_listed.clone();
            expect(!listed.is_empty() && listed.iter().all(|l| *l), || {
                format!("the list showed the worker at its limit after each wait: {listed:?}")
            })
        },
    );
    sentence(
        t,
        r"the limit has lifted, and the next wait passes",
        |w, _| {
            let worker = w.cur.clone();
            w.plan(&worker)["limited"] = json!(false);
            w.flush_plan(&worker)?;
            until_started_again(w, &worker).map(|_| ())
        },
    );
    sentence(
        t,
        r#"the agent of @Q received @Q and ended its turn"#,
        |w, a| {
            let worker = a.get(1).to_string();
            // The newest agent has the message when it was given it, or when it took up the turn that held it by itself (the
            // conversation held it, so nothing was given), and its turn ended after it started.
            let text = a.get(2).to_string();
            w.wait_agent(&worker, "end its turn", |ev| {
                let last = ev.iter().rposition(|e| e["ev"] == "start").unwrap_or(0);
                ev[last..]
                    .iter()
                    .any(|e| e["ev"] == "turn-ended" && e["how"] == "done")
            })?;
            let run = w
                .runs_of(&worker)
                .last()
                .cloned()
                .ok_or_else(|| wrong("no agent was started"))?;
            expect(
                run.received.contains(&text)
                    || run.continued.iter().any(|turn| turn.contains(&text)),
                || {
                    format!(
                        "the newest agent received {:?} and went on with {:?}",
                        run.received, run.continued
                    )
                },
            )
        },
    );
}

fn real(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r"a child whose agent is a real program that waits out a usage limit by itself, and whose provider answers that its usage limit is reached, and names a time soon after at which it lifts",
        |_, _| Err(crate::reasons::undecided(REAL_LIMIT)),
    );
    sentence(t, r#"the child is sent the wake @Q"#, |_, _| {
        Err(crate::reasons::undecided(REAL_LIMIT))
    });
    sentence(
        t,
        r"the worker list shows it at its usage limit, and the time at which the provider said that it lifts",
        |_, _| Err(crate::reasons::undecided(REAL_LIMIT)),
    );
    sentence(t, r"the provider's limit has lifted", |_, _| {
        Err(crate::reasons::undecided(REAL_LIMIT))
    });
    sentence(
        t,
        r#"the child answers @Q, in the run in which it reached the limit"#,
        |_, _| Err(crate::reasons::undecided(REAL_LIMIT)),
    );
}
