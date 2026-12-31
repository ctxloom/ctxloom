//! What is so before the scenario acts: its settings, its roles, its workers and what their agents are doing.

use serde_json::json;

use super::{agents, facts, sentence, sentence_checked, Args, Sentence};
use crate::driver::layout::{self, moments, parse_duration};
use crate::reasons::{wrong, Check};
use crate::world::World;

fn worker(world: &mut World, text: &str) -> Check {
    let clause = facts::parse(text)?;
    facts::realize(world, &clause)
}

/// "its agent ..." on the worker the last sentence spoke of.
fn its_agent(world: &mut World, a: &Args) -> Check {
    let text = a.get(1).to_string();
    let name = world.cur.clone();
    if name.is_empty() {
        return Err(wrong("no worker has been spoken of"));
    }
    if text.starts_with("is held in a turn on")
        || text.starts_with("has answered")
        || text.starts_with("has asked to run")
        || text.starts_with("has reached a usage limit")
        || text.starts_with("reached a usage limit")
    {
        return worker(
            world,
            &format!("a child \"{name}\" that {text}")
                .replace("that is held", "whose agent is held"),
        );
    }
    let actions = agents::parse(&text)?;
    agents::run(world, &name, &actions)
}

fn set_time(world: &mut World, words: &str, value: &str) -> Check {
    let key = layout::time_key(words).ok_or_else(|| wrong(format!("no setting for: {words}")))?;
    let seconds = parse_duration(value)
        .ok_or_else(|| wrong(format!("not a time: {value}")))?
        .as_secs();
    world.set_setting(key, seconds);
    Ok(())
}

/// Whether "its agent <text>" is a sentence the grammar knows, as a fact of the worker or as what the agent does.
fn its_agent_known(text: &str) -> Check {
    if text.starts_with("is held in a turn on")
        || text.starts_with("has answered")
        || text.starts_with("has asked to run")
        || text.starts_with("has reached a usage limit")
        || text.starts_with("reached a usage limit")
    {
        return facts::parse(&format!("a child \"x\" whose agent {text}")).map(|_| ());
    }
    agents::parse(text).map(|_| ())
}

pub fn add(t: &mut Vec<Sentence>) {
    add_moments(t);
    add_daemon(t);
    add_settings(t);
    add_roles(t);
    add_world(t);
}

fn add_world(t: &mut Vec<Sentence>) {
    sentence(t, "an initialized ctxloom project", |_, _| Ok(()));
    sentence(
        t,
        r#"a child "([^"]*)" and another child "([^"]*)""#,
        |w, a| {
            worker(w, &format!("a child \"{}\"", a.get(1)))?;
            worker(w, &format!("another child \"{}\"", a.get(2)))
        },
    );
    sentence_checked(
        t,
        r#"((?:an open, idle |an? |another |the )?(?:child|orchestrator|Alice's own worker) "[^"]*".*)"#,
        |w, a| worker(w, a.get(1)),
        |a| facts::parse(a.get(1)).map(|_| ()),
    );
    sentence_checked(
        t,
        r"its agent and that command (.*)",
        |w, a| its_agent(w, &Args::of(a.get(1), 1)),
        |a| its_agent_known(a.get(1)),
    );
    sentence_checked(t, r"its agent (.*)", its_agent, |a| {
        its_agent_known(a.get(1))
    });
    sentence(t, r#"the message @Q waits for @Q"#, |w, a| {
        // It waits for a worker that is stopped: sent, and not taken.
        w.cmd(&format!(
            "ctxloom worker send {} wake \"{}\"",
            a.get(2),
            a.get(1)
        ))
    });
}

fn add_settings(t: &mut Vec<Sentence>) {
    sentence(t, r"an ask waits (\d+ \w+) for an answer", |w, a| {
        set_time(w, "the time that an ask waits for an answer", a.get(1))
    });
    sentence(
        t,
        r"an agent and its runner have (\d+ \w+) to react to a stop",
        |w, a| {
            set_time(
                w,
                "the time that an agent and its runner have to react to a stop",
                a.get(1),
            )
        },
    );
    sentence(
        t,
        r"a turn has (\d+ \w+) to finish at an incompatible upgrade",
        |_, _| {
            Err(crate::reasons::undecided(
                "the setting upgrade.turn-wait is out until upgrades are built: a daemon of an incompatible version ends such a run, and the worker rests",
            ))
        },
    );
    sentence(
        t,
        r"a child that keeps crashing is given up after (\d+ \w+), and no wait before a new start is longer than (\d+ \w+)",
        |w, a| {
            set_time(
                w,
                "the time after which a child that keeps crashing is given up",
                a.get(1),
            )?;
            set_time(w, "the longest wait before a new start", a.get(2))
        },
    );
    sentence(t, "a home and a project that set no times", |_, _| Ok(()));
    sentence(t, r"the setting that allows this is (on|off)", |w, a| {
        w.set_setting(layout::PROMPTS_OFF_ON_HOST, a.get(1) == "on");
        Ok(())
    });
}

fn add_roles(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"the roles @Q and @Q(?:, which differ in program, model, permissions and guidance, and "[^"]*" is the default)?"#,
        |w, a| {
            for (name, allowed) in [(a.get(1), "Read"), (a.get(2), "Bash")] {
                let role = w.role(name);
                if a.get(0).contains("which differ") {
                    // Program and model differ by the role's name already; what is left is what each is allowed, and what it is told.
                    role.permissions = Some(json!({"allow": [allowed]}));
                    role.guidance.push(format!("guidance of the role {name}"));
                }
            }
            Ok(())
        },
    );
    sentence(t, r#"the role @Q"#, |w, a| {
        w.role(a.get(1));
        Ok(())
    });
    sentence(
        t,
        r#"a role @Q that says that its agent runs (on the host|in a container)"#,
        |w, a| {
            w.role(a.get(1)).container = a.get(2) == "in a container";
            Ok(())
        },
    );
    sentence(
        t,
        r#"a role @Q that does not say where its agent runs"#,
        |w, a| {
            w.role(a.get(1)).no_place = true;
            Ok(())
        },
    );
    sentence(
        t,
        r#"a role @Q whose permission prompts are off and that runs on the host"#,
        |w, a| {
            w.role(a.get(1)).prompts_off = true;
            Ok(())
        },
    );
    sentence(
        t,
        "the program that a child runs cannot be found",
        |w, _| {
            // The driver can make a program missing for a command that starts the role's agent on a terminal (`run ROLE`), not for a child
            // that the daemon starts with its own path: it is not dropped, it is said.
            w.undecided("how the program of a child's role is made absent when the daemon, not a command of the person, starts it")
        },
    );
    sentence(t, "no container runtime is installed", |w, _| {
        w.undecided("how a container runtime is made absent on the machine of the test (what the program looks it up by)")
    });
}

fn add_moments(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"a child @Q whose runner will be killed outright at the moment its agent receives (.*)"#,
        |w, a| {
            let what = match a.get(2) {
                s if s.starts_with("the guidance it is launched with") => "guidance",
                s if s.starts_with("the message") => "message",
                s if s.starts_with("the guidance that a compaction removed") => {
                    "compaction-guidance"
                }
                _ => "hook-answer",
            };
            w.cur = a.get(1).to_string();
            let moment = moments::agent_receives(a.get(1), what);
            w.d.moments
                .kill(&moment)
                .map_err(|e| wrong(e.to_string()))?;
            w.armed.push(moment);
            w.name_worker(a.get(1));
            Ok(())
        },
    );
    sentence(
        t,
        r#"its runner will be killed outright (before it has recorded|after it has recorded, and before it has made,|just after its agent received) (?:the hand-over of )?@Q"#,
        |w, a| {
            let worker = w.cur.clone();
            let moment = match a.get(1) {
                "before it has recorded" => moments::handover_recorded(&worker),
                s if s.starts_with("after it has recorded") => moments::handover_made(&worker),
                _ => moments::agent_receives(&worker, "message"),
            };
            w.d.moments
                .kill(&moment)
                .map_err(|e| wrong(e.to_string()))?;
            w.armed.push(moment);
            Ok(())
        },
    );
    sentence(
        t,
        "its runner is held, so that nothing is handed over",
        |w, _| {
            let moment = moments::runner_busy(&w.cur.clone());
            w.d.moments
                .hold(&moment)
                .map_err(|e| wrong(e.to_string()))?;
            w.armed.push(moment);
            Ok(())
        },
    );
    sentence(
        t,
        "the daemon will be killed outright after it has taken the next message, before it says so",
        |w, _| {
            w.d.moments
                .kill(moments::daemon_took_message())
                .map_err(|e| wrong(e.to_string()))?;
            w.armed.push(moments::daemon_took_message().into());
            Ok(())
        },
    );
    sentence(t, "the daemon will be killed outright after the runner has taken the next message, before it says so", |w, _| {
        w.d.moments.kill(moments::runner_took_message()).map_err(|e| wrong(e.to_string()))?;
        w.armed.push(moments::runner_took_message().into());
        Ok(())
    });
    sentence(t, "the connection of its next hook will be lost after the call is recorded, before it is answered", |w, _| {
        w.undecided("the moment at which a hook's connection is lost: no name for it in the program's moments yet")
    });
    sentence(
        t,
        r#"(?:its agent has exited with code 0, which its runner has recorded and is held from telling|Alice has stopped @Q, which its runner has recorded and is held from doing)"#,
        |w, a| {
            let worker = w.cur.clone();
            let moment = moments::end_recorded(&worker);
            w.d.moments
                .hold(&moment)
                .map_err(|e| wrong(e.to_string()))?;
            w.armed.push(moment.clone());
            if a.get(1).is_empty() {
                agents::run(w, &worker, &[agents::Action::Exit(0)])?;
            } else {
                let mut stopping = w.start_cmd(&format!("ctxloom worker stop {worker}"));
                if stopping.is_ok() {
                    stopping = w.d.assert_something_runs("the stop to reach its moment");
                }
                stopping?;
            }
            w.d.wait_held(&moment, 1)
        },
    );
}

fn add_daemon(t: &mut Vec<Sentence>) {
    sentence(t, r"a ctxloom daemon that serves(?:, and (.*))?", |w, a| {
        w.cmd("ctxloom worker list")?;
        w.d.assert_something_runs("a daemon that serves")?;
        crate::sentences::when::expect_daemon(w)?;
        w.daemon_pids = w.d.daemons().into_iter().map(|p| p.pid).collect();
        match a.get(1) {
            "no worker with a running agent" | "" => Ok(()),
            rest => worker(w, rest),
        }
    });
    sentence(
        t,
        "a ctxloom daemon starts serving for this home",
        |w, _| {
            w.cmd("ctxloom worker list")?;
            crate::sentences::when::expect_daemon(w)
        },
    );
    sentence(
        t,
        "a new ctxloom daemon serves for this home, though no ctxloom command was run",
        |w, _| crate::sentences::when::expect_daemon(w),
    );
}
