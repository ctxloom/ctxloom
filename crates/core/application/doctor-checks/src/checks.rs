//! The checks that read only the text they are given.

use auth_application::Auth;
use ctxloom_ports::ForeignListing;
use serde::Serialize;

use crate::hooks::Stale;

/// Every check's name, in the order the report lists them: the words
/// `doctor --check` takes.
pub const NAMES: [&str; 19] = [
    "project-config",
    "git-identity",
    "agents-resolve",
    "credentials",
    "version",
    "hooks-registered",
    "gitignore",
    "stale-hooks",
    "not-carried",
    "stale-distilled",
    "companions",
    "held-facts",
    "dead-letters",
    "foreign-worktrees",
    "container",
    "engine-wiring",
    "broker",
    "engine-version",
    "engine-ingestion",
];

/// A row's verdict.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Ok,
    Warn,
    Fail,
    /// A stated limit: not a verdict, so never `ok`.
    Info,
}

/// One row of the report.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct Check {
    pub check: String,
    pub name: String,
    pub status: Status,
    pub detail: String,
    /// What to do about a warning or failure.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub remedy: String,
}

fn row(
    check: &'static str,
    name: &'static str,
    status: Status,
    detail: &str,
    remedy: &str,
) -> Check {
    Check {
        check: check.to_string(),
        name: name.to_string(),
        status,
        detail: detail.to_string(),
        remedy: remedy.to_string(),
    }
}

/// `project-config`: the project's `.ctxloom` and the config in it. A config
/// that will not parse is a finding, never a reason to stop the diagnosis.
///
/// `refused` is what every run would refuse the config with (its message and
/// fix), read as a run reads it: a `fail` row, since no run can start.
pub fn setup_marker(
    has_project: bool,
    config: Option<&str>,
    refused: Option<(&str, &str)>,
) -> Check {
    const M: &str = "project-config";
    const N: &str = "setup and config";
    if let Some((message, fix)) = refused {
        return row(M, N, Status::Fail, message, fix);
    }
    if !has_project {
        return row(
            M,
            N,
            Status::Warn,
            "no .ctxloom directory here or above: this is not a ctxloom project",
            "ctxloom init",
        );
    }
    match config.map(angzarr_yaml::parse) {
        None => row(
            M,
            N,
            Status::Warn,
            ".ctxloom is there but holds no config.yaml",
            "ctxloom init",
        ),
        Some(Err(error)) => row(
            M,
            N,
            Status::Warn,
            &format!(".ctxloom/config.yaml does not parse: {error}"),
            "ctxloom config edit",
        ),
        Some(Ok(_)) => row(M, N, Status::Ok, ".ctxloom and its config.yaml read", ""),
    }
}

/// `git-identity`: what the machine needs whatever the project is: git, and the
/// identity it commits with (as git resolves it where ctxloom runs, in her
/// own environment: `ctxloom_ports::GitIdentity`). The library itself no
/// longer commits; `bundle push` does, so that is what a missing identity
/// breaks (the session home's identity is seeded from the same).
pub fn deps(git_found: bool, identity_known: bool) -> Check {
    const M: &str = "git-identity";
    const N: &str = "system dependencies";
    if !git_found {
        return row(
            M,
            N,
            Status::Warn,
            "git is not on the PATH: bundles and remotes need it",
            "install git",
        );
    }
    if !identity_known {
        return row(
            M,
            N,
            Status::Warn,
            "git is there but has no identity (user.name and user.email): a bundle push, which commits, would fail",
            "git config --global user.name \"Your Name\" && git config --global user.email you@example.com",
        );
    }
    row(
        M,
        N,
        Status::Ok,
        "git is on the PATH and has an identity",
        "",
    )
}

/// `agents-resolve`: every configured agent names the engine it runs, or the
/// profiles it is for (an agent bound to neither resolves nothing), and
/// resolves: one whose run would be refused as planned (`unresolved`, the
/// library's word: a bundle its profiles include that is not there, a
/// profile nobody has) is a `fail` naming the agent and why.
pub fn agents(config: Option<&str>, unresolved: &[library_application::AgentUnresolved]) -> Check {
    const M: &str = "agents-resolve";
    const N: &str = "agents";
    if !unresolved.is_empty() {
        let detail: Vec<String> = unresolved
            .iter()
            .map(|agent| {
                format!(
                    "agent {} does not resolve, so its run is refused: {}",
                    agent.agent,
                    agent.problems.join("; ")
                )
            })
            .collect();
        let fix = unresolved
            .iter()
            .map(|agent| agent.fix.as_str())
            .find(|fix| !fix.is_empty())
            .unwrap_or("ctxloom agent edit <name> --profile <profile>");
        return row(M, N, Status::Fail, &detail.join("; "), fix);
    }
    let Some(Ok(value)) = config.map(angzarr_yaml::parse) else {
        return row(
            M,
            N,
            Status::Info,
            "no readable config to read agents from",
            "",
        );
    };
    let agents = match value.get("agents") {
        Some(angzarr_yaml::Value::Map(agents)) => agents.clone(),
        _ => Vec::new(),
    };
    if agents.is_empty() {
        return row(M, N, Status::Ok, "no agents are configured", "");
    }
    let unbound: Vec<&str> = agents
        .iter()
        .filter(|(_, agent)| {
            let named = |key: &str| match agent.get(key) {
                Some(angzarr_yaml::Value::Scalar(text)) => !text.is_empty(),
                Some(angzarr_yaml::Value::Seq(items)) => !items.is_empty(),
                // A differentiated engine (`engine: {use: KEY, KEY: {..}}`)
                // binds the agent when it selects a variant.
                Some(map @ angzarr_yaml::Value::Map(_)) => matches!(
                    map.get("use"),
                    Some(angzarr_yaml::Value::Scalar(text)) if !text.is_empty()
                ),
                _ => false,
            };
            !named("engine") && !named("profiles")
        })
        .map(|(name, _)| name.as_str())
        .collect();
    if unbound.is_empty() {
        return row(
            M,
            N,
            Status::Ok,
            &format!(
                "{} agent(s) configured, each bound to an engine or profiles",
                agents.len()
            ),
            "",
        );
    }
    row(
        M,
        N,
        Status::Warn,
        &format!(
            "agent(s) {} name neither an engine nor profiles, so none resolves",
            unbound.join(", ")
        ),
        "ctxloom agent edit <name> --engine <engine>",
    )
}

/// `credentials`: whether the credential every configured engine needs is
/// exported, in the mode the human's session authenticates in. One that is
/// not is a `fail` when nothing can run on it (a source of variables alone),
/// and a `warn` naming what a child needs when the primary can still sign in
/// (the engine's own login, or the source's file; owner ruling 2026-11-19).
/// Only presence is read, never a value, and "present" is not "accepted":
/// whether the engine accepts it is known only by launching the engine's own
/// CLI. A source that is a file alone is a `warn`: the primary session may
/// run on it, no child can.
pub fn credentials(layers: &[String], auth: &Auth) -> Check {
    const M: &str = "credentials";
    const N: &str = "credentials";
    let engines = auth.engines_in_use(layers);
    let verdicts = auth.needed(&engines, layers);
    // Nothing can run on it: the primary has no login to sign in with
    // either. One the primary signs in without refuses only a child, and is
    // warned of below (owner ruling 2026-11-19).
    let missing: Vec<_> = verdicts
        .iter()
        .filter(|v| !v.ready && !v.primary_signs_in)
        .collect();
    if let Some(first) = missing.first() {
        let detail = missing
            .iter()
            .map(|v| {
                let names = v.vars.join(", ");
                let unset = if v.vars.len() == 1 {
                    format!("{names} is not exported")
                } else {
                    format!("none of {names} is exported")
                };
                format!("{} (auth {}): {unset}", v.engine, v.mode)
            })
            .collect::<Vec<_>>()
            .join("; ");
        return row(M, N, Status::Fail, &detail, &first.remedy);
    }
    // A file alone serves the primary session; every child run of that
    // engine is refused (ruling 53), and the row says so in the refusal's
    // words (ruling 81).
    let primary_only: Vec<_> = verdicts
        .iter()
        .filter(|v| v.primary_only || v.primary_signs_in)
        .collect();
    if let Some(first) = primary_only.first() {
        let detail = primary_only
            .iter()
            .map(|v| format!("{} (auth {}): {}", v.engine, v.mode, v.message))
            .collect::<Vec<_>>()
            .join("; ");
        return row(M, N, Status::Warn, &detail, &first.remedy);
    }
    if verdicts.is_empty() {
        return row(
            M,
            N,
            Status::Info,
            "no configured engine needs a credential from you",
            "",
        );
    }
    // An engine whose keys are optional and none exported needs none, and
    // is said so in `doctor --check credentials`'s words, never as present.
    let present: Vec<String> = verdicts
        .iter()
        .filter(|v| !v.keyless)
        .map(|v| format!("{} (auth {})", v.engine, v.mode))
        .collect();
    let keyless = verdicts
        .iter()
        .filter(|v| v.keyless)
        .map(|v| format!("{} (auth {}): {}", v.engine, v.mode, v.message));
    let detail: Vec<String> = (!present.is_empty())
        .then(|| {
            format!(
                "every configured engine's credential is present: {} (doctor does not test whether the engine accepts it; launching the engine's own CLI shows that)",
                present.join(", ")
            )
        })
        .into_iter()
        .chain(keyless)
        .collect();
    row(M, N, Status::Ok, &detail.join("; "), "")
}

/// `version`.
pub fn version(version: &str) -> Check {
    row(
        "version",
        "version",
        Status::Ok,
        &format!("ctxloom {version}"),
        "",
    )
}

/// `hooks-registered`: whether ctxloom's hooks (by `ctxloom` or by `name`, the
/// running binary's file name) are registered with the engine.
pub fn hooks(settings: &[(String, String)], name: &str) -> Check {
    const M: &str = "hooks-registered";
    const N: &str = "hooks";
    let registered = settings
        .iter()
        .any(|(_, text)| crate::hooks::registered(text, name));
    if registered {
        return row(
            M,
            N,
            Status::Ok,
            "ctxloom's hooks are registered with the engine",
            "",
        );
    }
    row(
        M,
        N,
        Status::Info,
        "no ctxloom hook is registered in the engine's settings; a launch carries them in its own session home",
        "ctxloom project materialize",
    )
}

/// `gitignore`: a blanket `.ctxloom` ignore rule predates content moving
/// into `.ctxloom/`; left in place it un-tracks the project's own content,
/// a warning (the library is git-free, owner 2026-11-18).
/// And the other half: ctxloom's private state that git can see
/// (`unignored`, the patterns no ignore file covers).
pub fn gitignore(text: Option<&str>, unignored: &[&str]) -> Check {
    const M: &str = "gitignore";
    const N: &str = ".gitignore posture";
    let blanket = text
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .find(|line| {
            matches!(
                *line,
                ".ctxloom"
                    | ".ctxloom/"
                    | "/.ctxloom"
                    | "/.ctxloom/"
                    | ".ctxloom/*"
                    | "/.ctxloom/*"
                    | ".ctxloom/**"
                    | "/.ctxloom/**"
            )
        });
    match blanket {
        Some(rule) => row(
            M,
            N,
            Status::Warn,
            &format!(
                ".gitignore has the blanket rule `{rule}`: it un-tracks the project's own content under .ctxloom, so `git add` reports nothing and a content repository publishes an empty tree"
            ),
            "ctxloom init",
        ),
        None if !unignored.is_empty() => row(
            M,
            N,
            Status::Warn,
            &format!(
                "git can see ctxloom's private state under .ctxloom ({}): neither .ctxloom/.gitignore nor .gitignore ignores it, so `git status` lists the cache, the runtime state, the project id and the lock files, which belong to this machine and not to the project",
                unignored.join(", ")
            ),
            "ctxloom init",
        ),
        None => row(
            M,
            N,
            Status::Ok,
            "no blanket .ctxloom ignore rule, and ctxloom's private state is ignored",
            "",
        ),
    }
}

/// "the entry from F" for one file, "the entries from F, G" for several:
/// each distinct file once, in the order first met.
fn where_to_delete(stale: &[(String, Stale)]) -> String {
    let mut files: Vec<&str> = Vec::new();
    for (file, _) in stale {
        if !files.contains(&file.as_str()) {
            files.push(file);
        }
    }
    match files.as_slice() {
        [one] if stale.len() == 1 => format!("the entry from {one}"),
        _ => format!("the entries from {}", files.join(", ")),
    }
}

/// `stale-hooks`: hook entries running a `ctxloom hook` subcommand this
/// ctxloom does not have.
pub fn stale_hooks(stale: &[(String, Stale)]) -> Check {
    const M: &str = "stale-hooks";
    const N: &str = "stale hook entries";
    let Some((file, first)) = stale.first() else {
        return row(
            M,
            N,
            Status::Ok,
            "no hook entry runs a ctxloom subcommand that is gone",
            "",
        );
    };
    let mut detail = format!(
        "{} runs `ctxloom hook {}` ({file}), which this ctxloom does not have; the engine runs it at every {} and it fails",
        first.event, first.sub, first.event
    );
    if stale.len() > 1 {
        detail.push_str(&format!("; {} entries in all", stale.len()));
    }
    row(
        M,
        N,
        Status::Warn,
        &detail,
        &format!("delete {} by hand", where_to_delete(stale)),
    )
}

/// `not-carried`: every agent's engine carries what its profiles
/// configure; one that cannot (a hook on an event it has no form for) is a
/// warning naming the agent, its engine and each loss. The hook is not run;
/// nothing else of the agent is.
pub fn not_carried(losses: &[library_application::AgentLosses]) -> Check {
    const M: &str = "not-carried";
    const N: &str = "what each agent's engine cannot carry";
    if losses.is_empty() {
        return row(
            M,
            N,
            Status::Ok,
            "every agent's engine carries what its profiles configure",
            "",
        );
    }
    let detail: Vec<String> = losses
        .iter()
        .map(|agent| {
            let lost: Vec<String> = agent.not_carried.iter().map(|l| l.line()).collect();
            format!(
                "agent {} on {} cannot carry {}",
                agent.agent,
                agent.engine,
                lost.join(", ")
            )
        })
        .collect();
    row(
        M,
        N,
        Status::Warn,
        &detail.join("; "),
        "run the agent on an engine that carries it (`ctxloom agent edit <name> --engine <engine>`), or move what the hook does elsewhere",
    )
}

/// `stale-distilled` (T30, S51): every distilled form matches the source
/// it was distilled from; one that does not (its source edited since, or no
/// digest recorded) is never used, its original is, and it is a warning
/// naming each, with the command that distills it again.
pub fn stale_distilled(stale: &[String]) -> Check {
    const M: &str = "stale-distilled";
    const N: &str = "every distilled form matches its source";
    if stale.is_empty() {
        return row(
            M,
            N,
            Status::Ok,
            "every distilled form matches the source it was distilled from",
            "",
        );
    }
    row(
        M,
        N,
        Status::Warn,
        &format!(
            "stale distilled forms (their originals are used instead): {}",
            stale.join(", ")
        ),
        "run `ctxloom bundle fragment distill <ref>` (or `ctxloom bundle command distill <ref>`) for each, or `ctxloom bundle distill <bundle>`",
    )
}

/// `companions`: each enabled registered companion asked for its loadout,
/// through the one probe a session's assembly uses (OD-8): the ones that
/// answered, and why each other one gives nothing. Only a registered name is
/// ever run (companion.feature).
pub fn companions(
    asked: &library_application::Outcome<Vec<library_application::CompanionInit>>,
) -> Check {
    const M: &str = "companions";
    const N: &str = "registered companions";
    let answered: Vec<&str> = asked
        .result
        .as_ref()
        .map(|inits| inits.iter().map(|c| c.name.as_str()).collect())
        .unwrap_or_default();
    let failing: Vec<String> = asked
        .notices
        .iter()
        .filter_map(|notice| match notice {
            library_application::Notice::CompanionNotOnPath { name, program } => {
                Some(format!("{name}: its program {program} is not on PATH"))
            }
            library_application::Notice::LoadoutProbeFailed { name, detail } => {
                Some(format!("{name}: its loadout probe failed ({detail})"))
            }
            library_application::Notice::LoadoutUnparseable { name, .. } => {
                Some(format!("{name}: its loadout does not parse"))
            }
            _ => None,
        })
        .collect();
    if failing.is_empty() {
        let detail = if answered.is_empty() {
            "no enabled companion gives a loadout".to_string()
        } else {
            format!("answering: {}", answered.join(", "))
        };
        return row(M, N, Status::Ok, &detail, "");
    }
    row(
        M,
        N,
        Status::Warn,
        &failing.join("; "),
        "install the companion's program, or turn it off: `ctxloom companion disable <name>`",
    )
}

/// `foreign-worktrees` (j001300): the project's worktrees ctxloom did not
/// create, each named with the states git measured and the exact commands
/// that remove it, which only she runs: ctxloom removes no worktree it did
/// not create. A dirty one's removal is the forced form and an unmerged
/// branch's delete is `-D`, each saying what it discards; a state not
/// measured is said unknown, and its command is the safe form, which git
/// itself refuses where it would lose work. Go: doctorCheckForeignWorktrees.
pub fn foreign_worktrees(root: Option<&str>, listing: &ForeignListing) -> Check {
    const M: &str = "foreign-worktrees";
    const N: &str = "worktrees ctxloom did not create";
    let Some(root) = root else {
        return row(M, N, Status::Info, "no project directory to check", "");
    };
    let worktrees = match listing {
        ForeignListing::NotARepository => {
            return row(
                M,
                N,
                Status::Info,
                "the project is not a git repository: nothing to check",
                "",
            )
        }
        ForeignListing::Unlisted(why) => {
            return row(
                M,
                N,
                Status::Warn,
                &format!("could not list the project's worktrees: {why}"),
                "",
            )
        }
        ForeignListing::Listed(worktrees) => worktrees,
    };
    if worktrees.is_empty() {
        return row(
            M,
            N,
            Status::Ok,
            "no worktree of the project but its own checkout and ctxloom's scratch checkouts",
            "",
        );
    }
    let mut named = Vec::new();
    let mut commands = Vec::new();
    for tree in worktrees {
        let merge = match tree.merged {
            Some(true) => "merged",
            Some(false) => "unmerged",
            None => "merge state unknown",
        };
        let dirt = match tree.dirty {
            Some(true) => "dirty",
            Some(false) => "clean",
            None => "dirty state unknown",
        };
        let states = if tree.branch.is_empty() {
            format!("detached, {dirt}")
        } else {
            format!("branch {}, {merge}, {dirt}", tree.branch)
        };
        named.push(format!("{} ({states})", tree.path));
        commands.push(match tree.dirty {
            Some(true) => format!(
                "git -C {root} worktree remove --force {} (discards its uncommitted changes)",
                tree.path
            ),
            _ => format!("git -C {root} worktree remove {}", tree.path),
        });
        if !tree.branch.is_empty() {
            commands.push(match tree.merged {
                Some(false) => format!(
                    "git -C {root} branch -D {} (discards its unmerged commits)",
                    tree.branch
                ),
                _ => format!("git -C {root} branch -d {}", tree.branch),
            });
        }
    }
    row(
        M,
        N,
        Status::Warn,
        &format!(
            "{} worktree(s) ctxloom did not create, which it never removes: {}",
            worktrees.len(),
            named.join("; ")
        ),
        &format!(
            "to remove them yourself, once nothing in them is wanted: {}",
            commands.join("; ")
        ),
    )
}

/// One engine's wiring as `engine-wiring` is made of it: what is on its own
/// files where the caller stands.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct EngineWiring {
    pub engine: String,
    pub settings_exists: bool,
    pub hooks_present: bool,
    /// A launched session carries the engine's hooks itself, so none at rest
    /// is not a hook missing.
    pub hooks_at_launch: bool,
    /// The engine's settings carry ctxloom's statusline.
    pub statusline: bool,
    pub mcp_present: bool,
}

/// What the container check found where the caller stands: the facts
/// `container` is made of.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct ContainerFacts {
    /// A container tool answers.
    pub reachable: bool,
    /// The tool a build and a launch use; `none` when none is installed.
    pub runtime: String,
    /// The agent image's name; empty when none could be chosen.
    pub image: String,
    pub image_present: bool,
    /// This process runs inside a container.
    pub in_container: bool,
    /// `ok`, `mismatch: ...` or `unprobed: ...`.
    pub shared_fs: String,
    /// What to do, when it is not reachable.
    pub guidance: Vec<String>,
}

/// `container`: whether containerized agents can launch here, from the
/// container check; `Err` is why the check could not be asked. Not a verdict
/// on the project (containers are optional), so a machine without them is
/// `info`, never a warning.
pub fn container(facts: Result<&ContainerFacts, &str>) -> Check {
    const M: &str = "container";
    const N: &str = "container runtime";
    match facts {
        Err(reason) => row(
            M,
            N,
            Status::Info,
            &format!(
                "containerized agents cannot launch here: the check could not be made: {reason}"
            ),
            "",
        ),
        Ok(facts) if !facts.reachable => row(
            M,
            N,
            Status::Info,
            &format!(
                "containerized agents cannot launch here: {}",
                facts.guidance.join("; ")
            ),
            "",
        ),
        Ok(facts) => {
            let image = if facts.image.is_empty() {
                "no agent image chosen".to_string()
            } else if facts.image_present {
                format!("image {} present", facts.image)
            } else {
                format!("image {} not built", facts.image)
            };
            let inside = if facts.in_container {
                "; this process runs in a container"
            } else {
                ""
            };
            row(
                M,
                N,
                Status::Ok,
                &format!(
                    "containerized agents can launch here: {} reachable, {image}, shared filesystem {}{inside}",
                    facts.runtime, facts.shared_fs
                ),
                "",
            )
        }
    }
}

/// `container`, in a report that did not make the probe: asking a container
/// runtime and its images takes seconds, so the whole report states it was
/// not asked, and `doctor --check container` asks.
pub fn container_unprobed() -> Check {
    row(
        "container",
        "container runtime",
        Status::Info,
        "not probed: ask for it with `ctxloom doctor --check container`",
        "",
    )
}

/// `engine-wiring`: what ctxloom has wired into each engine's own files, and
/// the kinds it delivered at rest (`delivered`: route and engine) whose file
/// no longer shows them (`stale`: the same pairs), a warning.
pub fn engine_wiring(engines: &[EngineWiring], stale: &[(String, String)]) -> Check {
    const M: &str = "engine-wiring";
    const N: &str = "engine wiring";
    let present = |on: bool| if on { "present" } else { "absent" };
    let said: Vec<String> = engines
        .iter()
        .map(|e| {
            let hooks = match (e.hooks_present, e.hooks_at_launch) {
                (true, _) => "present",
                (false, true) => "at launch",
                (false, false) => "absent",
            };
            format!(
                "{}: settings {}, hooks {hooks}, statusline {}, mcp {}",
                e.engine,
                present(e.settings_exists),
                present(e.statusline),
                present(e.mcp_present)
            )
        })
        .collect();
    let detail = if said.is_empty() {
        "no engine is registered".to_string()
    } else {
        said.join("; ")
    };
    if stale.is_empty() {
        return row(M, N, Status::Info, &detail, "");
    }
    let shown: Vec<String> = stale
        .iter()
        .map(|(route, engine)| format!("{route} ({engine})"))
        .collect();
    row(
        M,
        N,
        Status::Warn,
        &format!(
            "{detail}; delivered, and no longer what a materialize would write: {}",
            shown.join(", ")
        ),
        "ctxloom project materialize --yes",
    )
}

/// `engine-ingestion`: the one thing no check can confirm.
pub fn ingestion() -> Check {
    row(
        "engine-ingestion",
        "delivered versus ingested",
        Status::Info,
        "ctxloom writes the context onto the engine's surface, but whether the engine reads it happens in a process ctxloom does not own",
        "",
    )
}

/// What a nats-server beside ctxloom is, against the pin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sibling {
    /// No file there.
    Missing { path: String },
    /// A file that would not read or run.
    Unreadable { path: String, why: String },
    /// It says another version.
    Version {
        path: String,
        found: String,
        expected: String,
    },
    /// It says the pinned version, and its bytes are not the pinned file's.
    Altered {
        path: String,
        found: String,
        expected: String,
    },
    /// The pinned version and bytes.
    Sound { path: String, version: String },
}

/// What `doctor` found of the supervisor's broker: whether the home config
/// runs one (`daemon.broker: on`) and the sibling it would run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrokerFindings {
    pub on: bool,
    pub sibling: Sibling,
}

/// `broker`: the nats-server the supervisor runs beside ctxloom exists, is
/// the pinned version and is the pinned file (its SHA-256). A sibling that
/// is wrong fails where the home runs a broker (it would give up with the
/// code the detail names), and only warns, or informs, where it does not.
pub fn broker(findings: &BrokerFindings) -> Check {
    const M: &str = "broker";
    const N: &str = "the supervisor's broker";
    const FIX: &str = "run `just install`, which places the pinned nats-server beside ctxloom";
    let switch = match findings.on {
        true => "daemon.broker is on",
        false => "daemon.broker is off",
    };
    // The code the supervisor gives up with for this sibling, and what is
    // wrong with it.
    let (code, wrong) = match &findings.sibling {
        Sibling::Sound { path, version } => {
            return row(
                M,
                N,
                Status::Ok,
                &format!("nats-server {version} at {path} is the pinned version and file ({switch})"),
                "",
            )
        }
        Sibling::Missing { path } => (
            "ctxloom-wiring-broker-missing",
            format!("no nats-server at {path}"),
        ),
        Sibling::Unreadable { path, why } => (
            "ctxloom-wiring-broker-missing",
            format!("the nats-server at {path} does not run: {why}"),
        ),
        Sibling::Version {
            path,
            found,
            expected,
        } => (
            "ctxloom-wiring-broker-version",
            format!("the nats-server at {path} is {found}, and this build is pinned to {expected}"),
        ),
        Sibling::Altered {
            path,
            found,
            expected,
        } => (
            "ctxloom-wiring-broker-altered",
            format!("the nats-server at {path} has SHA-256 {found}, and the pinned file's is {expected}"),
        ),
    };
    let missing = matches!(findings.sibling, Sibling::Missing { .. });
    match (findings.on, missing) {
        (true, _) => row(
            M,
            N,
            Status::Fail,
            &format!("{wrong} ({code}; {switch}: the supervisor gives up on the broker)"),
            FIX,
        ),
        (false, true) => row(
            M,
            N,
            Status::Info,
            &format!("{wrong} ({switch}: nothing needs it)"),
            "",
        ),
        (false, false) => row(
            M,
            N,
            Status::Warn,
            &format!("{wrong} ({code}; {switch}, and a broker would not run)"),
            FIX,
        ),
    }
}

/// What `doctor` found of an engine's binary: the version ctxloom is written
/// against, and what the binary said (or why it could not be read).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineVersionFindings {
    pub engine: String,
    pub pinned: String,
    pub found: Result<String, String>,
}

/// `engine-version`: the engine's binary is the version ctxloom's plugins
/// are written against. A mismatch or an unreadable version only warns, with
/// the code the launch says it with: the session launches either way.
pub fn engine_version(findings: &EngineVersionFindings) -> Check {
    const M: &str = "engine-version";
    const N: &str = "the engine's version";
    let EngineVersionFindings {
        engine,
        pinned,
        found,
    } = findings;
    match found {
        Ok(found) if found == pinned => row(
            M,
            N,
            Status::Ok,
            &format!("{engine} {found} is the version ctxloom is written against"),
            "",
        ),
        Ok(found) => row(
            M,
            N,
            Status::Warn,
            &format!("engine-{engine}-version-mismatch: the {engine} binary is {found}, and ctxloom's {engine} plugins are written against {pinned}"),
            &format!("install {engine} {pinned}"),
        ),
        Err(why) => row(
            M,
            N,
            Status::Warn,
            &format!("engine-{engine}-version-unreadable: the {engine} binary's version could not be read ({why}); ctxloom is written against {pinned}"),
            &format!("check that `{engine} --version` runs and prints a version"),
        ),
    }
}
