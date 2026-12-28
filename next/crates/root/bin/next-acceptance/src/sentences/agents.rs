//! What a stand-in agent is told to do, as a scenario says it: "its agent is let go, writes "x" and ends its turn".

use cucumber::codegen::Regex;
use serde_json::{json, Value};

use crate::reasons::{wrong, Check, Failure, Why};
use crate::world::World;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Write(String),
    /// The worker is sent this text (a wake), and its agent takes it up.
    Given(String),
    End,
    Answer {
        to: String,
        with: String,
    },
    Exit(i32),
    Signal(String),
    FinishCommand,
    StartCommand,
    IgnoreHangup,
    Linger,
    TakesMessages,
    /// A usage limit is reached in the turn; the provider names the time at which it lifts, or none.
    Limit {
        named: bool,
    },
    /// A program that waits out its limit goes on by itself when it lifts, and its turn ends.
    GoesOnAndEnds,
    Nothing,
}

/// How long after the limit is reached the provider says that it lifts.
pub const LIMIT_LIFTS_IN: u64 = 3600;

type Pattern = (Regex, fn(&[String]) -> Action);
type Row = (String, fn(&[String]) -> Action);

fn patterns() -> &'static [Pattern] {
    use std::sync::OnceLock;
    static P: OnceLock<Vec<Pattern>> = OnceLock::new();
    P.get_or_init(|| {
        let q = r#""([^"]*)""#;
        let table: Vec<Row> = vec![
            (format!(r"is given {q}"), |g| Action::Given(g[1].clone())),
            (format!(r"answers {q} with {q}"), |g| Action::Answer {
                to: g[1].clone(),
                with: g[2].clone(),
            }),
            (format!(r"then {q} with {q}"), |g| Action::Answer {
                to: g[1].clone(),
                with: g[2].clone(),
            }),
            (format!(r"answers {q}"), |g| Action::Answer {
                to: String::new(),
                with: g[1].clone(),
            }),
            (format!(r"writes {q}"), |g| Action::Write(g[1].clone())),
            (r"stays held in its turn".to_string(), |_| Action::Nothing),
            (r"goes on by itself and ends its turn".to_string(), |_| Action::GoesOnAndEnds),
            (r"ends its turn".to_string(), |_| Action::End),
            (r"exits with code (\d+)".to_string(), |g| {
                Action::Exit(g[1].parse().unwrap_or(0))
            }),
            (r"(?:then )?exits(?: by itself)?".to_string(), |_| {
                Action::Exit(0)
            }),
            (r"is killed by the signal SIG(\w+)".to_string(), |g| {
                Action::Signal(g[1].clone())
            }),
            (r"finishes a command".to_string(), |_| Action::FinishCommand),
            (
                r"has started a command that is still running".to_string(),
                |_| Action::StartCommand,
            ),
            (
                r"(?:and that command )?ignore that their terminal is closed".to_string(),
                |_| Action::IgnoreHangup,
            ),
            (
                r"(?:and that command )?go on though their runner is lost".to_string(),
                |_| Action::Linger,
            ),
            (r"takes messages again".to_string(), |_| {
                Action::TakesMessages
            }),
            (
                r"reaches a usage limit, and its provider names (the time at which it lifts|no time)"
                    .to_string(),
                |g| Action::Limit {
                    named: g[1].starts_with("the time"),
                },
            ),
            (r"is let go".to_string(), |_| Action::Nothing),
            (r"goes on by itself".to_string(), |_| Action::Nothing),
        ];
        table
            .into_iter()
            .map(|(p, f)| (Regex::new(&p).unwrap_or_else(|e| panic!("{p}: {e}")), f))
            .collect()
    })
}

/// The actions of "…its agent <actions>", in the order they are said.
pub fn parse(text: &str) -> Result<Vec<Action>, Failure> {
    let mut rest = text.to_string();
    let mut found: Vec<(usize, Action)> = Vec::new();
    loop {
        let best = patterns()
            .iter()
            .filter_map(|(re, build)| re.captures(&rest).map(|c| (c, build)))
            .min_by_key(|(c, _)| c.get(0).map_or(usize::MAX, |m| m.start()));
        let Some((captures, build)) = best else { break };
        let groups: Vec<String> = (0..captures.len())
            .map(|i| {
                captures
                    .get(i)
                    .map_or(String::new(), |m| m.as_str().to_string())
            })
            .collect();
        let span = captures.get(0).map(|m| m.range()).unwrap_or(0..0);
        found.push((span.start, build(&groups)));
        let blank = " ".repeat(span.len());
        rest.replace_range(span, &blank);
    }
    let residue: Vec<&str> = rest
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|w| !w.is_empty() && !["and", "then", "its", "agent"].contains(w))
        .collect();
    if !residue.is_empty() {
        return Err(Failure::new(
            Why::NoStep,
            format!("no step for `{}` in: {text}", residue.join(" ")),
        ));
    }
    found.sort_by_key(|(at, _)| *at);
    Ok(found.into_iter().map(|(_, a)| a).collect())
}

fn turns(events: &[Value]) -> (usize, usize) {
    let pid = events
        .iter()
        .rev()
        .find(|e| e["ev"] == "start")
        .map(|e| e["pid"].clone());
    let of_run = |ev: &str| {
        events
            .iter()
            .filter(|e| e["ev"] == ev && Some(&e["pid"]) == pid.as_ref())
            .count()
    };
    (of_run("turn-begun"), of_run("turn-ended"))
}

/// Does what the agent of `worker` was told, in order. A write waits for a turn to be open, as the agent can only write in one.
pub fn run(world: &mut World, worker: &str, actions: &[Action]) -> Check {
    let agent = world.agent(worker);
    let order = |value: Value| agent.order(&value).map_err(|e| wrong(e.to_string()));
    for action in actions {
        match action {
            Action::Write(text) => {
                world.wait_agent(worker, "be in a turn", |ev| turns(ev).0 > turns(ev).1)?;
                let wrote = agent.events_of("wrote").len();
                order(json!({"op":"write","text":text}))?;
                world.wait_event(worker, "wrote", wrote + 1)?;
            }
            Action::Given(text) => {
                let begun = agent.events_of("turn-begun").len();
                world.cmd(&format!("ctxloom worker send {worker} wake \"{text}\""))?;
                world.wait_event(worker, "turn-begun", begun + 1)?;
            }
            Action::End => {
                world.wait_agent(worker, "be in a turn", |ev| turns(ev).0 > turns(ev).1)?;
                let (_, ended) = turns(&agent.events());
                order(json!({"op":"end"}))?;
                world.wait_agent(worker, "end its turn", move |ev| turns(ev).1 > ended)?;
            }
            Action::Answer { to, with } => {
                let to = to.clone();
                world.wait_agent(worker, "be in a turn", move |ev| {
                    let (begun, ended) = turns(ev);
                    begun > ended
                        && (to.is_empty()
                            || ev
                                .iter()
                                .rev()
                                .find(|e| e["ev"] == "turn-begun")
                                .is_some_and(|e| e["texts"].to_string().contains(&to)))
                })?;
                run(world, worker, &[Action::Write(with.clone()), Action::End])?;
            }
            Action::Exit(code) => {
                // The runner that holds the worker's lock now, which ends with its agent: "no runner is left" is so only once it is gone, and
                // a command that reads the worker's record before that sees the runner still there (RUN-PLACE-002 was red once in twelve).
                let runners = world.runner_of(worker);
                order(json!({"op":"exit","code":code}))?;
                world.wait_event(worker, "exiting", 1)?;
                for pid in runners {
                    // A runner that stays (its agent is started again) is no failure of this step: the wait is bounded.
                    let _ = world.d.wait_gone(pid, world.exit_wait);
                }
            }
            Action::Signal(name) => {
                let pid = world
                    .runs_of(worker)
                    .last()
                    .map(|r| r.pid)
                    .ok_or_else(|| wrong("the agent never started"))?;
                order(json!({"op":"signal","signal":name}))?;
                if !world.d.wait_gone(
                    u32::try_from(pid).unwrap_or(0),
                    crate::agent_handle::deadline(),
                ) {
                    return Err(wrong(format!("the agent did not end by SIG{name}")));
                }
            }
            Action::FinishCommand => {
                let name = agent
                    .events_of("command-started")
                    .last()
                    .and_then(|e| e["name"].as_str().map(String::from));
                if let Some(name) = name {
                    let _ = agent.release_command(&name);
                }
            }
            Action::StartCommand => {
                let started = agent.events_of("command-started").len();
                order(json!({"op":"command","name":format!("command-{}", started + 1)}))?;
                world.wait_event(worker, "command-started", started + 1)?;
            }
            Action::IgnoreHangup => {
                order(json!({"op":"ignore","signals":["HUP"],"commands":true}))?
            }
            Action::Linger => order(json!({"op":"linger","on":true}))?,
            Action::TakesMessages => order(json!({"op":"refuse","on":false}))?,
            Action::Limit { named } => {
                world.wait_agent(worker, "be in a turn", |ev| turns(ev).0 > turns(ev).1)?;
                let reached = agent.events_of("limit-reached").len();
                let at = named.then(|| world.now_secs() + LIMIT_LIFTS_IN);
                world.limit_lifts_at = at;
                order(json!({"op":"limit","resets_at":at}))?;
                world.wait_event(worker, "limit-reached", reached + 1)?;
            }
            Action::GoesOnAndEnds => {
                world.wait_agent(worker, "go on after its limit and end its turn", |ev| {
                    ev.iter().any(|e| e["ev"] == "limit-lifted") && turns(ev).0 <= turns(ev).1
                })?;
            }
            Action::Nothing => {}
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "agents.test.rs"]
mod tests;
