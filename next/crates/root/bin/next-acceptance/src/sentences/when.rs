//! What the scenario does: what Alice types, what an agent does, what dies, and how much time passes.

use cucumber::codegen::Regex;
use serde_json::json;

use super::{sentence, Sentence};
use crate::driver::layout::{moments, parse_duration};
use crate::reasons::{expect, no_daemon, wrong, Check};
use crate::world::World;

/// A daemon serves for this home, and it is the one that is meant: a `ctxloom-next daemon serve` of the program under test in
/// this home, which `daemon status` names as the one that serves. `[inferred]` that a command which starts one returns when it
/// serves.
pub fn expect_daemon(world: &mut World) -> Check {
    world.d.assert_something_runs("a daemon that serves")?;
    let daemons = world.d.daemons();
    if daemons.is_empty() {
        return Err(no_daemon(
            "no `ctxloom-next daemon serve` of the program under test runs in the test home",
        ));
    }
    let status = world.d.run(&["daemon".into(), "status".into()])?;
    let named = crate::said::serving_pid(&status.stdout);
    crate::reasons::expect(
        named.is_some_and(|pid| daemons.iter().any(|d| d.pid == pid)),
        || {
            format!(
                "`daemon status` names {named:?} as serving, and the daemons of this home are {:?}: {}",
                daemons.iter().map(|d| d.pid).collect::<Vec<_>>(),
                status.said()
            )
        },
    )
}

fn duration(text: &str) -> Result<std::time::Duration, crate::reasons::Failure> {
    parse_duration(text).ok_or_else(|| wrong(format!("not a time: {text}")))
}

fn sends(world: &mut World, to: &str, text: &str) -> Check {
    let re = Regex::new(r#"the (wake|steer|urgent|interrupt) "([^"]*)""#).expect("regex");
    let mut any = false;
    for found in re.captures_iter(text) {
        any = true;
        let way = found.get(1).map_or("wake", |m| m.as_str());
        let words = found.get(2).map_or("", |m| m.as_str());
        world.cmd(&format!("ctxloom worker send {to} {way} \"{words}\""))?;
    }
    if any {
        Ok(())
    } else {
        Err(wrong(format!("no message in: {text}")))
    }
}

/// A worker is resumed in a terminal of Alice's, as the command needs one. A worker of her own goes on there; a child goes on in the
/// background, and the command ends. T1: that a resume ended with a failure is a wrong answer, and not a "next run" that is the old one.
pub fn resume(world: &mut World, name: &str) -> Check {
    world.cur = name.to_string();
    if world.damaged.contains_key(name) || world.old_agents.contains(name) {
        return resume_refused(world, name);
    }
    let own = world.workers.get(name).is_none_or(|s| s.own);
    let runs = world.runs_of(name).len();
    let terminal = world
        .d
        .terminal(&["worker".into(), "resume".into(), name.into()])?;
    if own {
        if let Some(worker) = world.workers.get_mut(name) {
            worker.terminal = Some(terminal);
        }
        return world.wait_event(name, "ready", runs + 1).map(|_| ());
    }
    // The command of a child's resume ends by itself: it is waited for, and what it said is read.
    let pid = terminal.child.id();
    expect(
        world.d.wait_gone(pid, crate::agent_handle::deadline()),
        || format!("`ctxloom worker resume {name}` did not end"),
    )?;
    let ran = terminal.ended(crate::agent_handle::deadline());
    expect(ran.as_ref().is_some_and(|r| r.succeeded()), || {
        format!(
            "`ctxloom worker resume {name}` failed: {}",
            ran.map_or_else(String::new, |r| r.said())
        )
    })?;
    world.extra_terminals.push(terminal);
    // A child that is resumed has no message to take until one is given, and Claude's stream says nothing before it is written to:
    // its start is what is waited for.
    world.wait_event(name, "start", runs + 1).map(|_| ())
}

/// A resume that meets a record that cannot be opened: the agent is never started, and the command (which is the runner itself, on
/// Alice's terminal, for a worker of her own) ends with what it says.
fn resume_refused(world: &mut World, name: &str) -> Check {
    let own = world.workers.get(name).is_none_or(|s| s.own);
    let terminal = world
        .d
        .terminal(&["worker".into(), "resume".into(), name.into()])?;
    let pid = terminal.child.id();
    expect(
        world.d.wait_gone(pid, crate::agent_handle::deadline()),
        || format!("`ctxloom worker resume {name}` did not end"),
    )?;
    if own {
        if let Some(worker) = world.workers.get_mut(name) {
            worker.terminal = Some(terminal);
        }
    } else {
        world.extra_terminals.push(terminal);
    }
    Ok(())
}

fn launch_in_role(world: &mut World, role: &str, own: bool) -> Check {
    if own {
        world.cur = "amber-quiet-heron".to_string();
        world.start_own_asking("amber-quiet-heron", role)
    } else {
        world.try_launch_child("brisk-copper-moth", role, "stand by")
    }
}

pub fn add_all(t: &mut Vec<Sentence>) {
    starts(t);
    commands(t);
    messages(t);
    deaths(t);
    time(t);
    agent_acts(t);
}

pub fn add(t: &mut Vec<Sentence>) {
    add_all(t);
}

fn commands(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"(?:I run|Alice runs) "(.*)"(?: in that terminal| there)?"#,
        |w, a| w.cmd(a.get(1)),
    );
    sentence(t, r#"(?:I run|Alice runs) '(.*)'"#, |w, a| w.cmd(a.get(1)));
    sentence(t, r#"I start "(.*)""#, |w, a| {
        w.start_cmd(a.get(1))?;
        // A stop that was started is not yet the daemon's: what follows (the clock moved by the wait) must find the worker stopping,
        // or the stop's own time would be counted from a moment after the clock was moved and never come.
        match a.get(1).strip_prefix("ctxloom worker stop ") {
            Some(name) => wait_until_stopping(w, name.trim()),
            None => Ok(()),
        }
    });
    sentence(t, r#"Alice resumes @Q( from another terminal)?"#, |w, a| {
        if a.get(2).is_empty() {
            resume(w, a.get(1))
        } else {
            w.resume_from_another_terminal(a.get(1))
        }
    });
    sentence(
        t,
        "an orchestrator launches a child in the role @Q",
        |w, a| launch_in_role(w, a.get(1), false),
    );
    sentence(
        t,
        "Alice starts a worker of her own in the role @Q",
        |w, a| launch_in_role(w, a.get(1), true),
    );
    sentence(
        t,
        r#"Alice resumes a worker of her own in the role @Q"#,
        |w, a| {
            let role = a.get(1).to_string();
            launch_in_role(w, &role, true)?;
            w.cmd("ctxloom worker stop amber-quiet-heron")?;
            resume(w, "amber-quiet-heron")
        },
    );
    sentence(t, "Alice's terminal is closed", |w, _| {
        let name = w.cur.clone();
        let worker = w
            .workers
            .get_mut(&name)
            .ok_or_else(|| wrong(format!("{name} is not a worker of the scenario")))?;
        let terminal = worker
            .terminal
            .as_mut()
            .ok_or_else(|| wrong(format!("{name} has no terminal of Alice's")))?;
        terminal.hang_up();
        Ok(())
    });
    sentence(
        t,
        "a hook of @Q reports that its agent has exited",
        |w, a| {
            w.agent(a.get(1))
                .order(&json!({"op":"hook","event":"SessionEnd","payload":{"reason":"other"}}))
                .map_err(|e| wrong(e.to_string()))
        },
    );
    sentence(
        t,
        "a ctxloom daemon starts serving for this home",
        |w, _| {
            // A daemon that was killed is started again by its supervisor after a wait by the machine's time: the scenario's clock is
            // not moved here, since what is due on it (a restart of an agent) is for the steps that follow to say. One that was
            // held at its start is let go.
            let _ = w.d.moments.release(STARTING_MOMENT);
            w.cmd("ctxloom worker list")?;
            expect_daemon(w)
        },
    );
}

fn messages(t: &mut Vec<Sentence>) {
    sentence(t, r#"@Q is sent (.*)"#, |w, a| {
        w.cur = a.get(1).to_string();
        sends(w, a.get(1), a.get(2))?;
        // A runner that is held has been told of each message once the run has it (it is held when it is told that a message was
        // posted): the scenario goes on to let it go only then, so that it is let go with every message at the run.
        let moment = moments::runner_busy(a.get(1));
        if w.armed.contains(&moment) {
            let sent = Regex::new(r#"the (?:wake|steer|urgent|interrupt) ""#)
                .map_or(1, |re| re.find_iter(a.get(2)).count());
            w.d.wait_held(&moment, sent)?;
        }
        Ok(())
    });
    sentence(t, r#"Alice sends @Q (the wake .*)"#, |w, a| {
        sends(w, a.get(1), a.get(2))
    });
    sentence(t, r#"@Q sends @Q the wake @Q"#, |w, a| {
        w.agent(a.get(1))
            .order(&json!({"op":"mcp","server":"","tool":"message_send","args":{"to":a.get(2),"text":a.get(3),"way":"wake"},"label":"send"}))
            .map_err(|e| wrong(e.to_string()))?;
        w.wait_agent(a.get(1), "have the answer to message_send", |ev| {
            ev.iter()
                .any(|e| e["ev"] == "mcp-answered" && e["label"] == "send")
        })
        .map(|_| ())
    });
    sentence(t, r#"@Q reports @Q"#, |w, a| {
        let to = w
            .workers
            .get(a.get(1))
            .and_then(|s| s.orchestrator.clone())
            .ok_or_else(|| wrong("a child with an orchestrator is meant"))?;
        w.agent(a.get(1))
            .order(&json!({"op":"mcp","server":"","tool":"message_send","args":{"to":to,"text":a.get(2),"way":"wake"},"label":"report"}))
            .map_err(|e| wrong(e.to_string()))?;
        w.wait_agent(a.get(1), "have the answer to message_send", |ev| {
            ev.iter()
                .any(|e| e["ev"] == "mcp-answered" && e["label"] == "report")
        })
        .map(|_| ())
    });
    sentence(
        t,
        r#"the agent of @Q sends their orchestrator a message that claims to come from @Q"#,
        |w, a| {
            let to = w
                .workers
                .get(a.get(1))
                .and_then(|s| s.orchestrator.clone())
                .ok_or_else(|| wrong("a child with an orchestrator is meant"))?;
            w.forger = Some(a.get(1).to_string());
            w.agent(a.get(1))
            .order(&json!({"op":"mcp","server":"","tool":"message_send","args":{"to":to,"text":"hello","way":"wake","from":a.get(2)},"label":"forged"}))
            .map_err(|e| wrong(e.to_string()))?;
            w.wait_agent(a.get(1), "have the answer to message_send", |ev| {
                ev.iter()
                    .any(|e| e["ev"] == "mcp-answered" && e["label"] == "forged")
            })
            .map(|_| ())
        },
    );
}

fn deaths(t: &mut Vec<Sentence>) {
    sentence(t, r#"the runner of @Q is killed outright"#, |w, a| {
        let pids = w.require_runner(a.get(1))?;
        w.cur = a.get(1).to_string();
        World::signal(&pids, libc::SIGKILL);
        Ok(())
    });
    sentence(t, r#"the runner of @Q and its agent are frozen"#, |w, a| {
        let mut pids = w.require_runner(a.get(1))?;
        pids.extend(
            w.runs_of(a.get(1))
                .last()
                .map(|r| u32::try_from(r.pid).unwrap_or(0)),
        );
        World::signal(&pids, libc::SIGSTOP);
        Ok(())
    });
    sentence(t, r#"the runner of @Q and its agent are let go"#, |w, a| {
        let mut pids = w.runner_of(a.get(1));
        pids.extend(
            w.runs_of(a.get(1))
                .last()
                .map(|r| u32::try_from(r.pid).unwrap_or(0)),
        );
        World::signal(&pids, libc::SIGCONT);
        Ok(())
    });
    sentence(
        t,
        r"the daemon is killed outright(, and none can start)?",
        |w, a| {
            // None can start: the daemon that the supervisor starts in its place is held where it starts, until a step lets it serve.
            if !a.get(1).is_empty() {
                w.d.moments
                    .hold(STARTING_MOMENT)
                    .map_err(|e| wrong(e.to_string()))?;
                w.armed.push(STARTING_MOMENT.to_owned());
            }
            let daemons = w.d.daemons();
            if daemons.is_empty() {
                return Err(no_daemon(
                    "no `ctxloom-next daemon` runs, so there is none to kill",
                ));
            }
            World::signal(
                &daemons.iter().map(|p| p.pid).collect::<Vec<_>>(),
                libc::SIGKILL,
            );
            Ok(())
        },
    );
    sentence(t, "the bus is killed outright, and cannot start", |w, _| {
        let bus: Vec<u32> =
            w.d.live()
                .into_iter()
                .filter(|p| p.argv.first().is_some_and(|a| a.ends_with("nats-server")))
                .map(|p| p.pid)
                .collect();
        if bus.is_empty() {
            return Err(no_daemon("no `nats-server` runs in the test home"));
        }
        World::signal(&bus, libc::SIGKILL);
        Ok(())
    });
    sentence(t, "the daemon is replaced by (.*)", |w, _| {
        w.undecided("how a newer version of the daemon (or one that speaks another protocol) is put in place of the running one")
    });
    sentence(t, "the machine restarts", |w, _| {
        w.d.kill_everything();
        Ok(())
    });
}

fn time(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r"(\d+ \w+) (?:pass(?:es)?|has passed) on ctxloom's clock",
        |w, a| w.pass(duration(a.get(1))?),
    );
    sentence(t, r"another (\d+ \w+) passes on ctxloom's clock", |w, a| {
        w.pass(duration(a.get(1))?)
    });
    sentence(
        t,
        r"it is just before (\d+ \w+) after (?:that|the ask)",
        |w, a| w.pass_asleep(duration(a.get(1))?.saturating_sub(std::time::Duration::from_secs(1))),
    );
    sentence(t, r"(\d+ \w+) (?:has|have) passed since the ask", |w, a| {
        w.pass_asleep(duration(a.get(1))?)
    });
    sentence(
        t,
        r"the wait before a new start, if there is one, passes",
        |w, _| w.pass(std::time::Duration::from_secs(600)),
    );
    sentence(
        t,
        r"the daemon has noticed the loss, and the wait before a new start passes",
        |w, _| w.pass(std::time::Duration::from_secs(600)),
    );
}

fn agent_acts(_t: &mut Vec<Sentence>) {}

/// The runner of `worker` has been killed at the moment the scenario named: a process reached it and was killed there.
fn killed_at(world: &World, worker: &str) -> Check {
    let standing = match world.armed_runners.is_empty() {
        true => world.runner_of(worker),
        false => world.armed_runners.clone(),
    };
    for pid in standing {
        if !world.d.wait_gone(pid, crate::agent_handle::deadline()) {
            return Err(wrong(format!(
                "the runner of {worker} (process {pid}) was not killed"
            )));
        }
    }
    let was_killed = world.armed.iter().any(|m| {
        world
            .d
            .test
            .join("moments")
            .join(format!("{m}.killed"))
            .exists()
    });
    world
        .d
        .assert_something_runs("a runner that reaches the moment and is killed there")
        .or_else(|f| if was_killed { Ok(()) } else { Err(f) })?;
    crate::reasons::expect(was_killed, || {
        "no process reached the moment at which the runner was to be killed".into()
    })
}

fn starts(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"a child @Q is launched(?: with the guidance @Q)?"#,
        |w, a| {
            if !a.get(2).is_empty() {
                w.role("developer").guidance.push(a.get(2).to_string());
            }
            w.cur = a.get(1).to_string();
            w.launch_child_with(a.get(1), None, "developer", "stand by", false)
        },
    );
    sentence(t, r#"@Q is started"#, |w, a| {
        w.cur = a.get(1).to_string();
        w.launch_child_with(a.get(1), None, "developer", "stand by", false)
    });
    sentence(
        t,
        "a child in the role @Q is started again after its runner was killed outright in a turn",
        |w, _| {
            w.undecided(
                "a role that runs in a container, started again (container rows are @probe)",
            )
        },
    );
    sentence(
        t,
        "the calls that a runner offers to its agent are listed",
        |_, _| {
            Err(crate::reasons::Failure::new(crate::reasons::Why::NotBuilt, "door-proto has no service of the agent's door yet (A4): there are no calls to list"))
        },
    );
    sentence(
        t,
        r#"the runner of @Q has been killed at that moment"#,
        |w, a| killed_at(w, a.get(1)),
    );
    sentence(
        t,
        "its agent compacts its conversation, which removes (.*)",
        |w, _| {
            let name = w.cur.clone();
            w.agent(&name)
                .order(&json!({"op":"compact"}))
                .map_err(|e| wrong(e.to_string()))?;
            w.wait_event(&name, "compacted", 1).map(|_| ())
        },
    );
    sentence(t, "a hook of its agent calls for an answer", |w, _| {
        let name = w.cur.clone();
        w.agent(&name).order(&json!({"op":"hook","event":"UserPromptSubmit","payload":{"prompt":"a hook calls"}})).map_err(|e| wrong(e.to_string()))
    });
}

/// Waits, bounded, until `worker show` says that the worker is stopping (or is stopped, when the stop was quick). The last command of the
/// world is the one that was started and is not read.
pub(super) fn wait_until_stopping(world: &mut World, name: &str) -> Check {
    let began = std::time::Instant::now();
    loop {
        let ran = world.d.run(&[
            "worker".into(),
            "show".into(),
            name.into(),
            "--format".into(),
            "json".into(),
        ])?;
        let said = ran.said();
        if said.contains("\"stopping\"") || said.contains("\"stopped\"") {
            return Ok(());
        }
        if began.elapsed() > crate::agent_handle::deadline() {
            return Err(wrong(format!(
                "the daemon did not have the stop of {name} within {}s: {said}",
                crate::agent_handle::deadline().as_secs()
            )));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// Where a daemon that is started is held when none can start.
const STARTING_MOMENT: &str = "daemon-starting";
