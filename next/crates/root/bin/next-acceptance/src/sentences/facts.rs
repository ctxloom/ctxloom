//! A seat, and what is said of it in a clause: `a child "X" of "Y" whose agent is held in a turn on "Z"`. The head names the seat;
//! the tail is scanned for the facts it knows, and anything it does not know is the sentence's residue, which has no step.

use cucumber::codegen::Regex;
use serde_json::json;

use crate::reasons::{wrong, Check, Failure, Why};
use crate::world::World;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fact {
    Held {
        task: String,
        joined: Option<String>,
    },
    Answered(String),
    Idle,
    Stopped,
    HasChild(String),
    Asked {
        tool: String,
        input: String,
    },
    WaitsForAnswer,
    Middle,
    Role(String),
    NoRunningAgent,
    Refuses(String),
    Crashes(String),
}

#[derive(Clone, Debug)]
pub struct Clause {
    pub name: String,
    pub own: bool,
    pub of: Option<String>,
    pub facts: Vec<Fact>,
}

const CONNECTORS: [&str; 7] = ["that", "whose", "which", "and", "then", "agent", "its"];

/// The patterns of the tail, each with how it builds its fact from its groups. Earlier is tried first at a place.
fn patterns() -> &'static [(Regex, fn(&[String]) -> Fact)] {
    use std::sync::OnceLock;
    static P: OnceLock<Vec<(Regex, fn(&[String]) -> Fact)>> = OnceLock::new();
    P.get_or_init(|| {
        let q = r#""([^"]*)""#;
        let table: Vec<(String, fn(&[String]) -> Fact)> = vec![
            (format!(r"(?:whose agent )?(?:is )?held in a turn on {q}, which the steer {q} has joined"), |g| Fact::Held { task: g[1].clone(), joined: Some(g[2].clone()) }),
            (format!(r"(?:whose agent )?(?:is )?held in a turn on {q}"), |g| Fact::Held { task: g[1].clone(), joined: None }),
            (format!(r"whose agent refuses every message while it is held in a turn on {q}"), |g| Fact::Refuses(g[1].clone())),
            (format!(r"whose agent crashes in every turn on {q}"), |g| Fact::Crashes(g[1].clone())),
            (format!(r"(?:that |whose agent )?(?:has )?asked to run {q} with {q}"), |g| Fact::Asked { tool: g[1].clone(), input: g[2].clone() }),
            (r"(?:whose agent )?waits for an answer to its ask".to_string(), |_| Fact::WaitsForAnswer),
            (r"(?:that )?(?:is )?in the middle of a turn".to_string(), |_| Fact::Middle),
            (format!(r"(?:that |whose agent )?(?:has )?answered {q}"), |g| Fact::Answered(g[1].clone())),
            (r"(?:that )?(?:is )?open and idle".to_string(), |_| Fact::Idle),
            (r"(?:that |and )?is idle".to_string(), |_| Fact::Idle),
            (r"(?:that has been|and was then|has been) stopped".to_string(), |_| Fact::Stopped),
            (format!(r"that has a child {q} of its own"), |g| Fact::HasChild(g[1].clone())),
            (format!(r"that was started in the role {q}"), |g| Fact::Role(g[1].clone())),
            (r"that has no running agent".to_string(), |_| Fact::NoRunningAgent),
        ];
        table.into_iter().map(|(p, f)| (Regex::new(&p).unwrap_or_else(|e| panic!("{p}: {e}")), f)).collect()
    })
}

fn head() -> &'static Regex {
    use std::sync::OnceLock;
    static H: OnceLock<Regex> = OnceLock::new();
    H.get_or_init(|| {
        Regex::new(r#"^(?:an open, idle |an? |another |the )?(child|orchestrator|Alice's own seat) "([^"]*)"(?: of "([^"]*)")?(.*)$"#).expect("head")
    })
}

/// A seat clause, or why it is not one.
pub fn parse(text: &str) -> Result<Clause, Failure> {
    let found = head()
        .captures(text)
        .ok_or_else(|| Failure::new(Why::NoStep, format!("not a seat: {text}")))?;
    let kind = found.get(1).map_or("", |m| m.as_str());
    let mut facts = Vec::new();
    if text.starts_with("an open, idle ") {
        facts.push(Fact::Idle);
    }
    let mut rest = found.get(4).map_or("", |m| m.as_str()).to_string();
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
        facts.push(build(&groups));
        rest.replace_range(span, " ");
    }
    let residue: Vec<&str> = rest
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|w| !w.is_empty() && !CONNECTORS.contains(w))
        .collect();
    if !residue.is_empty() {
        return Err(Failure::new(
            Why::NoStep,
            format!("no step for `{}` in: {text}", residue.join(" ")),
        ));
    }
    Ok(Clause {
        name: found.get(2).map_or("", |m| m.as_str()).to_string(),
        own: kind == "Alice's own seat",
        of: found.get(3).map(|m| m.as_str().to_string()),
        facts,
    })
}

/// The first task a fact asks the seat to be given.
fn first_task(facts: &[Fact]) -> Option<String> {
    facts.iter().find_map(|f| match f {
        Fact::Held { task, .. } | Fact::Answered(task) => Some(task.clone()),
        Fact::Refuses(task) | Fact::Crashes(task) => Some(task.clone()),
        _ => None,
    })
}

/// Makes the seat and brings it to the state the clause says. A seat that already exists is brought on from where it is.
pub fn realize(world: &mut World, clause: &Clause) -> Check {
    let name = clause.name.clone();
    world.cur = name.clone();
    let exists = world.seats.contains_key(&name);
    let held_at_start = clause.facts.iter().any(|f| {
        matches!(
            f,
            Fact::Held { .. }
                | Fact::Middle
                | Fact::WaitsForAnswer
                | Fact::Asked { .. }
                | Fact::Refuses(_)
        )
    });
    if !exists {
        if held_at_start {
            world.plan(&name)["held"] = json!(true);
        }
        if clause.facts.iter().any(|f| matches!(f, Fact::Refuses(_))) {
            world.plan(&name)["refuse"] = json!(true);
        }
        if let Some(Fact::Crashes(_)) = clause.facts.iter().find(|f| matches!(f, Fact::Crashes(_)))
        {
            world.plan(&name)["crashes_in_turn"] = json!(true);
        }
        let role = clause
            .facts
            .iter()
            .find_map(|f| {
                if let Fact::Role(r) = f {
                    Some(r.clone())
                } else {
                    None
                }
            })
            .unwrap_or_else(|| "developer".into());
        if clause.own {
            world.start_own(&name, &role)?;
            if let Some(task) = first_task(&clause.facts)
                .or_else(|| held_at_start.then(|| "check the tests".to_string()))
            {
                send_and_wait_begun(
                    world,
                    &name,
                    &task,
                    clause.facts.iter().any(|f| matches!(f, Fact::Answered(_))),
                )?;
            }
        } else {
            let task = first_task(&clause.facts).unwrap_or_else(|| {
                if held_at_start {
                    "check the tests".into()
                } else {
                    "stand by".into()
                }
            });
            world.launch_child(&name, clause.of.as_deref(), &role, &task)?;
            world.wait_event(&name, "turn-begun", 1)?;
        }
    }
    for fact in &clause.facts {
        apply(world, &name, fact, exists)?;
    }
    Ok(())
}

fn send_and_wait_begun(world: &mut World, name: &str, task: &str, answered: bool) -> Check {
    let before = world.agent(name).events_of("turn-begun").len();
    world.cmd(&format!("ctxloom seat send --seat {name} wake \"{task}\""))?;
    world.wait_event(name, "turn-begun", before + 1)?;
    if answered {
        world.wait_event(
            name,
            "turn-ended",
            world.agent(name).events_of("turn-ended").len().max(1),
        )?;
    }
    Ok(())
}

fn apply(world: &mut World, name: &str, fact: &Fact, existed: bool) -> Check {
    match fact {
        Fact::Held { task, joined } => {
            if existed {
                world
                    .agent(name)
                    .order(&json!({"op":"hold","on":true}))
                    .map_err(|e| wrong(e.to_string()))?;
                send_and_wait_begun(world, name, task, false)?;
            } else {
                world.wait_event(name, "turn-begun", 1)?;
            }
            if let Some(steer) = joined {
                let before = world.agent(name).events_of("joined").len();
                world.cmd(&format!(
                    "ctxloom seat send --seat {name} steer \"{steer}\""
                ))?;
                world.wait_event(name, "joined", before + 1)?;
            }
        }
        Fact::Answered(task) if existed => send_and_wait_begun(world, name, task, true)?,
        Fact::Answered(_) => {
            world.wait_event(name, "turn-ended", 1)?;
        }
        Fact::Stopped => {
            world.cmd(&format!("ctxloom seat stop {name}"))?;
        }
        Fact::HasChild(child) => {
            world.launch_child(child, Some(name), "developer", "stand by")?;
            world.cur = name.to_string();
        }
        Fact::Asked { tool, input } => {
            world
                .agent(name)
                .order(&json!({"op":"ask","tool":tool,"input":{"command":input}}))
                .map_err(|e| wrong(e.to_string()))?;
            world.wait_event(name, "asking", 1)?;
        }
        Fact::WaitsForAnswer => {
            world
                .agent(name)
                .order(&json!({"op":"ask","tool":"Bash","input":{"command":"rm -rf build/"}}))
                .map_err(|e| wrong(e.to_string()))?;
            world.wait_event(name, "asking", 1)?;
        }
        Fact::Idle
        | Fact::Middle
        | Fact::Role(_)
        | Fact::NoRunningAgent
        | Fact::Refuses(_)
        | Fact::Crashes(_) => {}
    }
    Ok(())
}

#[cfg(test)]
#[path = "facts.test.rs"]
mod tests;
