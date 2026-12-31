//! A worker, and what is said of it in a clause: `a child "X" of "Y" whose agent is held in a turn on "Z"`. The head names the worker;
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
    /// The worker's newest run record is spoilt, so that it cannot be opened.
    RecordDamaged,
    /// The worker's agent and runner were killed outright, with the daemon that would have settled the run: nothing of the life is ended
    /// properly.
    AgentAndRunnerKilled,
    Refuses(String),
    Crashes(String),
    Nothing,
    Place {
        container: bool,
    },
    RunsCommand,
    IgnoresStop,
    RunnerFrozen,
    Silent,
    StartHeld,
    /// The agent has written this in the turn that it is held in.
    Wrote(String),
    /// A runner that a newer daemon cannot speak to: the test home names another protocol for the daemon that follows.
    Protocol,
    Crashed,
    ExitedWith {
        code: i32,
        task: String,
    },
    RunnerKilledNoDaemon,
    /// The runner of the worker was killed outright in a turn on `task`; its daemon serves, and its agent goes on.
    RunnerKilled(String),
    Way(String),
    SteerNotUrgent,
    EveryWay,
    Ended,
    AsksOnScreen {
        tool: String,
        input: String,
    },
    StopNotReceived,
    MessageNotReceived(String),
    /// The project is under version control or not.
    Vcs(bool),
    /// The folder of the worker has a change that is not committed.
    Dirty,
    /// A child in a worktree of its own, with everything committed or with a change that is not.
    Worktree {
        committed: bool,
        /// A file that version control ignores is in it as well: a small one, a key, or build output.
        ignored: Option<Ignored>,
    },
    /// The program offers an answer for more than one call ("for this session", "always").
    ProgramOffers(String),
    /// Whether the program waits out a usage limit by itself.
    WaitsOut(bool),
    /// The task of the worker was sent by this worker's agent, not by Alice.
    SentBy(String),
    /// The provider's limit is reached in a turn on `task`; it names the time at which it lifts, or none.
    LimitInTurn {
        task: String,
        named: bool,
    },
}

/// What version control ignores that a worktree holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ignored {
    /// A small key outside the build folders.
    SmallKey,
    /// Output in the folder `target`.
    BuildOutput,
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
type Pattern = (Regex, fn(&[String]) -> Fact);
type Row = (String, fn(&[String]) -> Fact);

fn patterns() -> &'static [Pattern] {
    use std::sync::OnceLock;
    static P: OnceLock<Vec<Pattern>> = OnceLock::new();
    P.get_or_init(|| {
        let q = r#""([^"]*)""#;
        let table: Vec<Row> = vec![
            (format!(r", in which it has written {q}"), |g| Fact::Wrote(g[1].clone())),
            (format!(r"(?:whose agent )?(?:is )?held in a turn on {q}, which the steer {q} has joined"), |g| Fact::Held { task: g[1].clone(), joined: Some(g[2].clone()) }),
            (format!(r"(?:whose agent )?(?:is )?held in a turn on {q}"), |g| Fact::Held { task: g[1].clone(), joined: None }),
            (format!(r"whose agent exited with code (\d+) in a turn on {q}"), |g| Fact::ExitedWith { code: g[1].parse().unwrap_or(1), task: g[2].clone() }),
            (r"whose agent was launched and never says that it is ready".to_string(), |_| Fact::Silent),
            (r"whose start is held before its agent is launched".to_string(), |_| Fact::StartHeld),
            (r"whose agent crashed and which is due to be started again after a wait".to_string(), |_| Fact::Crashed),
            (r"whose runner is killed outright in a turn, while no daemon serves".to_string(), |_| Fact::RunnerKilledNoDaemon),
            (format!(r"whose runner was killed outright in a turn on {q}"), |g| Fact::RunnerKilled(g[1].clone())),
            (r"whose agent has steer but not urgent".to_string(), |_| Fact::SteerNotUrgent),
            (r"whose agent has every way of delivery".to_string(), |_| Fact::EveryWay),
            (r"whose agent has the way (\w+)(?:, and)?".to_string(), |g| Fact::Way(g[1].clone())),
            (r"while a command runs".to_string(), |_| Fact::RunsCommand),
            (r"(?:, )?(?:and )?(?:whose agent )?runs a command".to_string(), |_| Fact::RunsCommand),
            (r"(?:, )?and ignores that it is asked to end".to_string(), |_| Fact::IgnoresStop),
            (r"which its runner lets finish because the new daemon does not speak its protocol".to_string(), |_| Fact::Protocol),
            (format!(r"whose agent asks on its screen to run {q} with {q}"), |g| Fact::AsksOnScreen { tool: g[1].clone(), input: g[2].clone() }),
            (r"(?:, and )?whose runner is frozen".to_string(), |_| Fact::RunnerFrozen),
            (r"(?:, and )?whose runner no longer reacts".to_string(), |_| Fact::RunnerFrozen),
            (r"(?:, and )?whose runner reacts".to_string(), |_| Fact::Nothing),
            (r"whose agent runs (on the host|in a container)".to_string(), |g| Fact::Place { container: g[1] == "in a container" }),
            (r"and has ended".to_string(), |_| Fact::Ended),
            (r", and a stop of it that its runner, now frozen, has not received; it has \d+ seconds to react".to_string(), |_| Fact::StopNotReceived),
            (format!(r", and a message {q} that its runner, now frozen, has not received"), |g| Fact::MessageNotReceived(g[1].clone())),
            (r", not waiting by itself, whose provider named the time at which its usage limit lifts".to_string(), |_| Fact::LimitInTurn { task: "check the tests".into(), named: true }),
            (r"(?:whose agent )?is held in a turn".to_string(), |_| Fact::Held { task: "check the tests".into(), joined: None }),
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
            (format!(r"that has a child {q}"), |g| Fact::HasChild(g[1].clone())),
            (format!(r"(?:, and )?whose program offers the answer {q}"), |g| Fact::ProgramOffers(g[1].clone())),
            (r"in a project (under|without) version control".to_string(), |g| Fact::Vcs(g[1] == "under")),
            (r"whose folder has a change that is not committed".to_string(), |_| Fact::Dirty),
            (r"in a worktree of its own, with everything committed and (a small file|build output) that version control ignores".to_string(), |g| Fact::Worktree { committed: true, ignored: Some(if g[1] == "a small file" { Ignored::SmallKey } else { Ignored::BuildOutput }) }),
            (r"in a worktree of its own, with (everything committed|a change that is not committed)".to_string(), |g| Fact::Worktree { committed: g[1] == "everything committed", ignored: None }),
            (r"whose agent waits out a usage limit by itself".to_string(), |_| Fact::WaitsOut(true)),
            (r"whose agent does not wait out a usage limit".to_string(), |_| Fact::WaitsOut(false)),
            (format!(r", sent by {q}"), |g| Fact::SentBy(g[1].clone())),
            (format!(r"(?:whose agent |that )?(?:has )?reached a usage limit(?: in a turn on {q})?, and its provider named (the time at which it lifts|no time)"), |g| Fact::LimitInTurn {
                task: if g[1].is_empty() { "check the tests".into() } else { g[1].clone() },
                named: g[2].starts_with("the time"),
            }),
            (format!(r"that was started in the role {q}"), |g| Fact::Role(g[1].clone())),
            (r"that has no running agent".to_string(), |_| Fact::NoRunningAgent),
            (r"whose agent and runner were killed".to_string(), |_| Fact::AgentAndRunnerKilled),
            (r"whose run record is damaged".to_string(), |_| Fact::RecordDamaged),
        ];
        table.into_iter().map(|(p, f)| (Regex::new(&p).unwrap_or_else(|e| panic!("{p}: {e}")), f)).collect()
    })
}

fn head() -> &'static Regex {
    use std::sync::OnceLock;
    static H: OnceLock<Regex> = OnceLock::new();
    H.get_or_init(|| {
        Regex::new(r#"^(?:an open, idle |an? |another |the )?(child|orchestrator|Alice's own worker) "([^"]*)"(?: of "([^"]*)")?(.*)$"#).expect("head")
    })
}

/// A worker clause, or why it is not one.
pub fn parse(text: &str) -> Result<Clause, Failure> {
    let found = head()
        .captures(text)
        .ok_or_else(|| Failure::new(Why::NoStep, format!("not a worker: {text}")))?;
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
        own: kind == "Alice's own worker",
        of: found.get(3).map(|m| m.as_str().to_string()),
        facts,
    })
}

/// The first task a fact asks the worker to be given.
fn first_task(facts: &[Fact]) -> Option<String> {
    facts.iter().find_map(|f| match f {
        Fact::Held { task, .. }
        | Fact::Answered(task)
        | Fact::Refuses(task)
        | Fact::Crashes(task)
        | Fact::ExitedWith { task, .. }
        | Fact::RunnerKilled(task)
        | Fact::LimitInTurn { task, .. } => Some(task.clone()),
        _ => None,
    })
}

fn order(world: &World, name: &str, order: serde_json::Value) -> Check {
    world
        .agent(name)
        .order(&order)
        .map_err(|e| wrong(e.to_string()))
}

/// What is said of a worker that makes the program refuse to be set up, or that no scenario of this slice can have.
fn cannot_be_had(facts: &[Fact]) -> Check {
    for fact in facts {
        match fact {
            Fact::Place { container: true } => {
                return Err(crate::reasons::undecided("a worker whose agent runs in a container: needs a container runtime on this machine (the @probe rows)"))
            }
            Fact::SteerNotUrgent => {
                return Err(crate::reasons::undecided(
                    "an agent that has steer but not urgent: no agent program of ctxloom has that (Claude's adapter has all four ways, a terminal three), and the stand-in goes through Claude's adapter",
                ))
            }
            _ => {}
        }
    }
    Ok(())
}

/// What the stand-in agent is told at its start, from what is said of the worker.
fn plan_of(world: &mut World, name: &str, facts: &[Fact]) -> Check {
    let has = |pred: fn(&Fact) -> bool| facts.iter().any(pred);
    let held = facts.iter().any(|f| {
        matches!(
            f,
            Fact::Held { .. }
                | Fact::Middle
                | Fact::WaitsForAnswer
                | Fact::Asked { .. }
                | Fact::Refuses(_)
                | Fact::ExitedWith { .. }
                | Fact::RunnerKilledNoDaemon
                | Fact::RunnerKilled(_)
                | Fact::AsksOnScreen { .. }
        )
    });
    if held {
        world.plan(name)["held"] = json!(true);
    }
    if has(|f| matches!(f, Fact::Refuses(_))) {
        world.plan(name)["refuse"] = json!(true);
    }
    if has(|f| matches!(f, Fact::Crashes(_) | Fact::Crashed)) {
        world.plan(name)["crashes_in_turn"] = json!(true);
    }
    if has(|f| matches!(f, Fact::Vcs(false))) {
        world.d.without_version_control();
    }
    if has(|f| matches!(f, Fact::Dirty)) {
        world.d.with_uncommitted_change();
    }
    if has(|f| matches!(f, Fact::WaitsOut(true))) {
        world.plan(name)["waits_out_limit"] = json!(true);
    }
    if let Some(Fact::LimitInTurn { named, .. }) =
        facts.iter().find(|f| matches!(f, Fact::LimitInTurn { .. }))
    {
        let at = named.then(|| world.now_secs() + crate::sentences::agents::LIMIT_LIFTS_IN);
        world.limit_lifts_at = at;
        world.plan(name)["limited"] = json!(true);
        world.plan(name)["limit_resets_at"] = json!(at);
    }
    if has(|f| matches!(f, Fact::Silent)) {
        world.plan(name)["silent"] = json!(true);
    }
    if has(|f| matches!(f, Fact::IgnoresStop)) {
        world.plan(name)["ignore"] = json!(["TERM"]);
        world.plan(name)["deaf"] = json!(true);
    }
    if has(|f| matches!(f, Fact::StartHeld)) {
        let moment = crate::driver::layout::moments::before_launch(name);
        world
            .d
            .moments
            .hold(&moment)
            .map_err(|e| wrong(e.to_string()))?;
        world.armed.push(moment);
        world.start_held = true;
    }
    Ok(())
}

/// Makes the worker and brings it to the state the clause says. A worker that already exists is brought on from where it is.
pub fn realize(world: &mut World, clause: &Clause) -> Check {
    let name = clause.name.clone();
    world.cur = name.clone();
    cannot_be_had(&clause.facts)?;
    let exists = world.workers.contains_key(&name);
    let held = clause.facts.iter().any(|f| {
        matches!(
            f,
            Fact::Held { .. }
                | Fact::Middle
                | Fact::WaitsForAnswer
                | Fact::Asked { .. }
                | Fact::Refuses(_)
                | Fact::ExitedWith { .. }
                | Fact::RunnerKilledNoDaemon
                | Fact::RunnerKilled(_)
                | Fact::AsksOnScreen { .. }
        )
    });
    let quiet = clause
        .facts
        .iter()
        .any(|f| matches!(f, Fact::Silent | Fact::StartHeld));
    if !exists {
        plan_of(world, &name, &clause.facts)?;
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
        let answered = clause.facts.iter().any(|f| matches!(f, Fact::Answered(_)));
        // What kind of program a child's agent is, said alone, is no start: the child is made when what it is held in is said, so
        // that it is given nothing but that.
        if !clause.own
            && !clause.facts.is_empty()
            && clause.facts.iter().all(|f| matches!(f, Fact::WaitsOut(_)))
        {
            return Ok(());
        }
        if clause.own {
            world.start_own(&name, &role)?;
            if let Some(task) =
                first_task(&clause.facts).or_else(|| held.then(|| "check the tests".to_string()))
            {
                send_and_wait_begun(
                    world,
                    &name,
                    &task,
                    answered,
                    sender(&clause.facts).as_deref(),
                )?;
            }
        } else {
            let task = first_task(&clause.facts).unwrap_or_else(|| {
                if held {
                    "check the tests".into()
                } else {
                    "stand by".into()
                }
            });
            world.launch_child_with(&name, clause.of.as_deref(), &role, &task, !quiet)?;
            if !quiet {
                world.wait_event(&name, "turn-begun", 1)?;
            }
            if clause
                .facts
                .iter()
                .any(|f| matches!(f, Fact::LimitInTurn { .. }))
            {
                world.wait_event(&name, "limit-reached", 1)?;
            }
        }
    }
    for fact in &clause.facts {
        apply(world, &name, fact, exists)?;
    }
    Ok(())
}

/// The worker that sent the task, when the clause says it was not Alice.
fn sender(facts: &[Fact]) -> Option<String> {
    facts.iter().find_map(|f| match f {
        Fact::SentBy(by) => Some(by.clone()),
        _ => None,
    })
}

/// Waits, bounded, until the daemon's record has every turn that the agent of `name` has ended: the agent's own word that a turn ended
/// is before the run has recorded it, and a message that is posted in between is decided on by the run at that end (a wake goes to
/// an agent that was idle) and not by what comes after. The last command of the world is not read.
fn wait_turns_recorded(world: &mut World, name: &str) -> Check {
    let ended = world.agent(name).events_of("turn-ended").len();
    if ended == 0 {
        return Ok(());
    }
    let began = std::time::Instant::now();
    loop {
        let ran = world.d.run(&[
            "worker".into(),
            "transcript".into(),
            name.into(),
            "--format".into(),
            "json".into(),
        ])?;
        let turns = serde_json::from_str::<serde_json::Value>(&ran.said())
            .ok()
            .and_then(|v| v["turns"].as_array().map(Vec::len))
            .unwrap_or(0);
        if turns >= ended {
            return Ok(());
        }
        if began.elapsed() > crate::agent_handle::deadline() {
            return Err(wrong(format!(
                "the daemon has {turns} of the {ended} turns of {name} within {}s",
                crate::agent_handle::deadline().as_secs()
            )));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

fn send_and_wait_begun(
    world: &mut World,
    name: &str,
    task: &str,
    answered: bool,
    by: Option<&str>,
) -> Check {
    let before = world.agent(name).events_of("turn-begun").len();
    match by {
        None => world.cmd(&format!("ctxloom worker send {name} wake \"{task}\""))?,
        Some(by) => {
            world
                .agent(by)
                .order(&json!({"op":"mcp","server":"","tool":"message_send","args":{"to":name,"text":task,"way":"wake"},"label":format!("sent-{name}")}))
                .map_err(|e| wrong(e.to_string()))?;
        }
    }
    world.wait_event(name, "turn-begun", before + 1)?;
    if answered {
        world.wait_event(
            name,
            "turn-ended",
            world.agent(name).events_of("turn-ended").len().max(1),
        )?;
        wait_turns_recorded(world, name)?;
    }
    Ok(())
}

#[allow(
    clippy::too_many_lines,
    reason = "one arm for each fact a worker can be said to have"
)]
fn apply(world: &mut World, name: &str, fact: &Fact, existed: bool) -> Check {
    match fact {
        Fact::Held { task, joined } => {
            if existed {
                order(world, name, json!({"op":"hold","on":true}))?;
                send_and_wait_begun(world, name, task, false, None)?;
            }
            if let Some(steer) = joined {
                let before = world.agent(name).events_of("joined").len();
                world.cmd(&format!("ctxloom worker send {name} steer \"{steer}\""))?;
                world.wait_event(name, "joined", before + 1)?;
            }
        }
        Fact::Wrote(text) => crate::sentences::agents::run(
            world,
            name,
            &[crate::sentences::agents::Action::Write(text.clone())],
        )?,
        Fact::Answered(task) if existed => send_and_wait_begun(world, name, task, true, None)?,
        Fact::Answered(_) => {
            world.wait_event(name, "turn-ended", 1)?;
            wait_turns_recorded(world, name)?;
        }
        Fact::LimitInTurn { task, named } if existed => {
            let at = named.then(|| world.now_secs() + crate::sentences::agents::LIMIT_LIFTS_IN);
            world.limit_lifts_at = at;
            // Later runs of the worker read the same plan; the one that runs is told now.
            world.plan(name)["limited"] = json!(true);
            world.plan(name)["limit_resets_at"] = json!(at);
            world.flush_plan(name)?;
            order(
                world,
                name,
                json!({"op":"limited","on":true,"resets_at":at}),
            )?;
            let reached = world.agent(name).events_of("limit-reached").len();
            send_and_wait_begun(world, name, task, false, None)?;
            world.wait_event(name, "limit-reached", reached + 1)?;
        }
        Fact::Worktree { committed, ignored } => {
            let folder = world
                .folder_of(name)
                .ok_or_else(|| wrong(format!("the agent of {name} did not say where it works")))?;
            let branch = world
                .d
                .git(&folder, &["rev-parse", "--abbrev-ref", "HEAD"])?;
            if *committed {
                std::fs::write(folder.join("work.txt"), "work\n")
                    .map_err(|e| wrong(e.to_string()))?;
                world.d.git(&folder, &["add", "work.txt"])?;
                world
                    .d
                    .git(&folder, &["commit", "-q", "-m", "work of the child"])?;
            } else {
                std::fs::write(
                    folder.join("README.md"),
                    "a project\nchanged, not committed\n",
                )
                .map_err(|e| wrong(e.to_string()))?;
            }
            if let Some(ignored) = ignored {
                // The rule is the project's own and uncommitted, in the repository's common folder, so that every worktree has it.
                let project = world.d.project.clone();
                std::fs::write(
                    project.join(".git").join("info").join("exclude"),
                    "*.key\ntarget/\n",
                )
                .map_err(|e| wrong(e.to_string()))?;
                match ignored {
                    Ignored::SmallKey => std::fs::write(folder.join("deploy.key"), "secret\n"),
                    Ignored::BuildOutput => std::fs::create_dir_all(folder.join("target"))
                        .and_then(|()| std::fs::write(folder.join("target").join("out.o"), "o\n")),
                }
                .map_err(|e| wrong(e.to_string()))?;
            }
            world.folders.insert(name.to_string(), (folder, branch));
        }
        Fact::Stopped => world.cmd(&format!("ctxloom worker stop {name}"))?,
        Fact::AgentAndRunnerKilled => super::upgrades::kill_agent_and_runner(world, name)?,
        Fact::RecordDamaged => super::upgrades::spoil(world, name)?,
        // The daemon is put in place of the running one, by one that speaks another protocol: the runner of the worker has learned of it.
        Fact::Protocol => {
            world.cur = name.to_owned();
            super::upgrades::replaced_by_another_protocol(world)?;
        }
        Fact::HasChild(child) => {
            world.launch_child(child, Some(name), "developer", "stand by")?;
            world.cur = name.to_string();
        }
        Fact::Asked { tool, input } => {
            order(
                world,
                name,
                json!({"op":"ask","tool":tool,"input":{"command":input}}),
            )?;
            world.wait_ask_taken(name)?;
        }
        Fact::WaitsForAnswer => {
            order(
                world,
                name,
                json!({"op":"ask","tool":"Bash","input":{"command":"rm -rf build/"}}),
            )?;
            world.wait_ask_taken(name)?;
        }
        Fact::RunsCommand => {
            order(
                world,
                name,
                json!({"op":"command","name":"command-1","tool":true}),
            )?;
            world.wait_event(name, "command-started", 1)?;
        }
        Fact::IgnoresStop if existed => order(
            world,
            name,
            json!({"op":"ignore","signals":["TERM"],"commands":true}),
        )?,
        Fact::RunnerFrozen => World::signal(&world.require_runner(name)?, libc::SIGSTOP),
        Fact::Crashed => {
            world.wait_event(name, "exiting", 1)?;
        }
        Fact::ExitedWith { code, .. } => {
            order(world, name, json!({"op":"exit","code":code}))?;
            world.wait_event(name, "exiting", 1)?;
        }
        Fact::RunnerKilledNoDaemon => {
            let daemons: Vec<u32> = world.d.daemons().into_iter().map(|p| p.pid).collect();
            if daemons.is_empty() {
                return Err(crate::reasons::no_daemon(
                    "no `ctxloom-next daemon` runs, so there is none to kill",
                ));
            }
            World::signal(&daemons, libc::SIGKILL);
            World::signal(&world.require_runner(name)?, libc::SIGKILL);
        }
        Fact::RunnerKilled(_) => {
            // The agent goes on though its runner is lost: that is what makes it an old agent that something has to end.
            order(world, name, json!({"op":"linger","on":true}))?;
            order(
                world,
                name,
                json!({"op":"ignore","signals":["HUP"],"commands":true}),
            )?;
            world.settle();
            let pids = world.require_runner(name)?;
            World::signal(&pids, libc::SIGKILL);
            for pid in pids {
                crate::reasons::expect(
                    world.d.wait_gone(pid, crate::agent_handle::deadline()),
                    || format!("the runner of {name} (process {pid}) was not killed"),
                )?;
            }
        }
        Fact::AsksOnScreen { tool, input } => {
            order(
                world,
                name,
                json!({"op":"ask_on_screen","tool":tool,"input":{"command":input}}),
            )?;
            world.wait_event(name, "screen-ask", 1)?;
        }
        Fact::Ended => {
            order(world, name, json!({"op":"exit","code":0}))?;
            world.wait_event(name, "exiting", 1)?;
        }
        Fact::StopNotReceived => {
            World::signal(&world.require_runner(name)?, libc::SIGSTOP);
            world.start_cmd(&format!("ctxloom worker stop {name}"))?;
            // The stop is the daemon's once the worker is stopping: a daemon that is killed before has recorded nothing that is due, and
            // the stop (a command that stays, as its runner does not answer) is lost with it.
            super::when::wait_until_stopping(world, name)?;
        }
        Fact::MessageNotReceived(text) => {
            World::signal(&world.require_runner(name)?, libc::SIGSTOP);
            world.start_cmd(&format!("ctxloom worker send {name} wake \"{text}\""))?;
            // The worker has the message once the command that sends it has its answer: a daemon that is killed before it is not
            // holding anything that is due. A command that stays (nothing answers it) is not waited for for ever.
            world.wait_last_started_ended(std::time::Duration::from_secs(10));
        }
        Fact::Idle => {
            // An idle child has answered the task that it was launched with: until the run has that on record, a message that is sent
            // is handed over by the end of that turn and not by what comes after.
            if world.workers.get(name).is_some_and(|s| !s.own) {
                world.wait_event(name, "turn-begun", 1)?;
                let begun = world.agent(name).events_of("turn-begun").len();
                world.wait_event(name, "turn-ended", begun)?;
                wait_turns_recorded(world, name)?;
            }
        }
        Fact::Nothing
        | Fact::IgnoresStop
        | Fact::Middle
        | Fact::Role(_)
        | Fact::NoRunningAgent
        | Fact::Refuses(_)
        | Fact::Crashes(_)
        | Fact::Place { .. }
        | Fact::StartHeld
        | Fact::Silent
        | Fact::Way(_)
        | Fact::EveryWay
        | Fact::SteerNotUrgent
        | Fact::WaitsOut(_)
        | Fact::Vcs(_)
        | Fact::Dirty
        | Fact::ProgramOffers(_)
        | Fact::SentBy(_)
        | Fact::LimitInTurn { .. } => {}
    }
    Ok(())
}

#[cfg(test)]
#[path = "facts.test.rs"]
mod tests;
