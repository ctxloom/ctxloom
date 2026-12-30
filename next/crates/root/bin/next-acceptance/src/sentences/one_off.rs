//! A one-off request (`ctxloom run --one-shot "TEXT"`): it has no worker, so its stand-in agent is the one named `one-off`
//! (`runner::agent_env` of the program gives it that id), and the steps hold what the command says, how it ended, and what was
//! recorded of its run.

use cucumber::codegen::Regex;
use serde_json::json;

use super::{sentence, Sentence};
use crate::reasons::{expect, wrong, Check};
use crate::sentences::agents::{self, Action};
use crate::world::World;

/// The id of the stand-in agent of a one-off request.
const AGENT: &str = "one-off";

pub fn add(t: &mut Vec<Sentence>) {
    limit(t);
    starts(t);
    ends(t);
    record(t);
}

/// The request in `ctxloom run --one-shot "TEXT"`.
fn request_of(line: &str) -> Option<String> {
    let re = Regex::new(r#"--one-shot "(.*)"\s*$"#).expect("regex");
    re.captures(line)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_owned())
}

/// Starts the command, with the agent as the clause says it is (`is held in its turn`, `asks to run "T" with "I"`).
fn start(w: &mut World, line: &str, clause: &str) -> Check {
    w.cur = AGENT.to_owned();
    w.one_off_request = request_of(line);
    let asks = Regex::new(r#"^asks to run "([^"]*)" with "([^"]*)"$"#).expect("regex");
    let held = clause == "is held in its turn";
    let asked = asks.captures(clause);
    if !held && asked.is_none() {
        return Err(crate::reasons::Failure::new(
            crate::reasons::Why::NoStep,
            format!("no step for the agent of a one-off request that {clause}"),
        ));
    }
    w.plan(AGENT)["held"] = json!(true);
    w.flush_plan(AGENT)?;
    w.start_cmd(line)?;
    if let Some(asked) = asked {
        w.wait_event(AGENT, "turn-begun", 1)?;
        w.agent(AGENT)
            .order(&json!({"op":"ask","tool":&asked[1],"input":{"command":&asked[2]}}))
            .map_err(|e| wrong(e.to_string()))?;
        w.wait_event(AGENT, "asking", 1)?;
    } else {
        w.wait_event(AGENT, "turn-begun", 1)?;
    }
    Ok(())
}

fn starts(t: &mut Vec<Sentence>) {
    sentence(t, r"I start '(.*)', whose agent (.*)", |w, a| {
        start(w, a.get(1), a.get(2))
    });
    sentence(t, r#"its agent is let go and answers @Q"#, |w, a| {
        agents::run(
            w,
            AGENT,
            &[Action::Answer {
                to: String::new(),
                with: a.get(1).to_owned(),
            }],
        )
    });
}

fn ends(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r"the started command exits with the code that means an unanswered ask and nothing else",
        |w, _| {
            let mut started = w
                .started
                .pop()
                .ok_or_else(|| wrong("no command was started"))?;
            let ran = started.wait();
            let code = ran.code;
            let said = ran.said();
            w.last = Some(ran);
            expect(code == Some(crate::said::CODE_UNANSWERED_ASK), || {
                format!(
                    "the command ended with {code:?}, not {}: {said}",
                    crate::said::CODE_UNANSWERED_ASK
                )
            })
        },
    );
    sentence(t, r#"its output names the ask and @Q"#, |w, a| {
        let said = w.last()?.said();
        let asks = w.inbox_all()?;
        let ask = asks
            .iter()
            .rev()
            .find(|e| e.kind == crate::said::KIND_ASK)
            .ok_or_else(|| wrong("the inbox holds no ask of the request"))?;
        expect(said.contains(&ask.name), || {
            format!("the output does not name the ask {}: {said}", ask.name)
        })?;
        expect(said.contains(a.get(1)), || {
            format!("the output does not say {:?}: {said}", a.get(1))
        })
    });
    sentence(
        t,
        r"the tool was not run, and its agent has exited",
        |w, _| {
            let ev = w.agent(AGENT).events();
            expect(ev.iter().any(|e| e["ev"] == "asking"), || {
                "the agent never asked".into()
            })?;
            expect(!ev.iter().any(|e| e["ev"] == "tool-ran"), || {
                "the tool was run".into()
            })?;
            let pid = w
                .runs_of(AGENT)
                .last()
                .map_or(0, |r| u32::try_from(r.pid).unwrap_or(0));
            expect(w.d.wait_gone(pid, crate::agent_handle::deadline()), || {
                "its agent still runs".into()
            })
        },
    );
    sentence(
        t,
        r#"Alice finds that ask with "ctxloom inbox list" and allows it once"#,
        |w, _| {
            let mut asks = Vec::new();
            // The ask reaches the daemon on its own way, and nothing a command can ask tells when it has.
            for _ in 0..100 {
                asks = w.inbox()?;
                asks.retain(|e| e.kind == crate::said::KIND_ASK);
                if !asks.is_empty() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            expect(asks.len() == 1, || {
                format!("the inbox holds {} asks, not one", asks.len())
            })?;
            w.cmd(&format!("ctxloom inbox answer {} allow-once", asks[0].name))
        },
    );
    sentence(
        t,
        r"the started command succeeds, its agent told to run the tool",
        |w, _| {
            w.wait_event(AGENT, "tool-ran", 1)?;
            // The agent has what it asked for; its turn is ended by the test.
            agents::run(w, AGENT, &[Action::End])?;
            let mut started = w
                .started
                .pop()
                .ok_or_else(|| wrong("no command was started"))?;
            let ran = started.wait();
            expect(ran.succeeded(), || {
                format!("`{}` ended with {:?}: {}", ran.line, ran.code, ran.said())
            })
        },
    );
}

fn record(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r"its session and its run are on record, with what its agent was given",
        |w, _| {
            let request = w
                .one_off_request
                .clone()
                .ok_or_else(|| wrong("no one-off request was started"))?;
            // The run's own store, in the folder of the run's worker; what the agent was given is in its first event.
            let mut found = false;
            let workers = w.d.data.join("workers");
            for worker in std::fs::read_dir(&workers).into_iter().flatten().flatten() {
                for file in std::fs::read_dir(worker.path().join("runs"))
                    .into_iter()
                    .flatten()
                    .flatten()
                {
                    let bytes = std::fs::read(file.path()).unwrap_or_default();
                    if bytes
                        .windows(request.len())
                        .any(|window| window == request.as_bytes())
                    {
                        found = true;
                    }
                }
            }
            expect(found, || {
                format!(
                    "no run store under {} holds the request {request:?}",
                    workers.display()
                )
            })?;
            // The session is on record too, in the daemon's own file of the new core (its events, and the write-ahead file beside them).
            let mut session = false;
            let mut folders = vec![w.d.data.clone()];
            while let Some(folder) = folders.pop() {
                for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
                    let path = entry.path();
                    if path.is_dir() {
                        folders.push(path);
                    } else if path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with("sessions.db"))
                    {
                        let bytes = std::fs::read(&path).unwrap_or_default();
                        session |= bytes
                            .windows(request.len())
                            .any(|w| w == request.as_bytes());
                    }
                }
            }
            expect(session, || {
                format!("no file of the new core's sessions holds the request {request:?}")
            })
        },
    );
}

/// A one-off request at the provider's usage limit: it ends at once, with a code of its own, and says when the limit lifts.
fn limit(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r"the agent's provider will answer that its usage limit is reached, and (names the time at which it lifts|names no time)",
        |w, a| {
            w.cur = AGENT.to_owned();
            let at = (a.get(1) != "names no time")
                .then(|| w.now_secs() + crate::sentences::agents::LIMIT_LIFTS_IN);
            w.limit_lifts_at = at;
            w.plan(AGENT)["limited"] = json!(true);
            w.plan(AGENT)["limit_resets_at"] = json!(at);
            // The model that ctxloom asks for itself is at the same provider: its usage limit is reached until that time too.
            w.plan(crate::stand_in::QUESTION_ID)["limit_until"] = json!(at);
            w.flush_plan(crate::stand_in::QUESTION_ID)?;
            w.flush_plan(AGENT)
        },
    );
    sentence(
        t,
        r"the command exits with the code that means a usage limit and nothing else",
        |w, _| {
            let ran = w.last()?.clone();
            expect(ran.code == Some(crate::said::CODE_USAGE_LIMIT), || {
                format!(
                    "the command ended with {:?}, not {}: {}",
                    ran.code,
                    crate::said::CODE_USAGE_LIMIT,
                    ran.said()
                )
            })
        },
    );
    sentence(
        t,
        r"the output says that the usage limit is reached and (that it lifts at that time|that it is not known when it lifts)",
        |w, a| {
            let said = w.last()?.said();
            expect(said.contains("usage limit is reached"), || {
                format!("the output does not say that the usage limit is reached: {said}")
            })?;
            if a.get(1) == "that it is not known when it lifts" {
                return expect(said.contains("not known when it lifts"), || {
                    format!("the output does not say that it is not known when it lifts: {said}")
                });
            }
            let at = w
                .limit_lifts_at
                .ok_or_else(|| wrong("the provider named no time"))?;
            let time = crate::said::clock_time(at);
            expect(said.contains(&format!("lifts at {time}")), || {
                format!("the output does not say that it lifts at {time}: {said}")
            })
        },
    );
    sentence(
        t,
        r"the command ended without waiting for the limit to lift",
        |w, _| {
            // The command has ended, and ctxloom's clock was not moved to make it: its agent did not wait either.
            let ev = w.agent(AGENT).events_of("limit-reached");
            expect(!ev.is_empty(), || "the agent never met the limit".into())?;
            expect(ev.iter().all(|e| e["waits"] == false), || {
                "the agent was left to wait out the limit".into()
            })
        },
    );
}
