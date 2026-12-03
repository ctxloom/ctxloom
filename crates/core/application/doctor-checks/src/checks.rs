//! The checks that read only the text they are given.

use auth_application::Auth;
use ctxloom_ports::ForeignListing;
use serde::Serialize;

use crate::hooks::Stale;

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
    pub marker: String,
    pub name: String,
    pub status: Status,
    pub detail: String,
    /// What to do about a warning or failure.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub remedy: String,
}

fn row(
    marker: &'static str,
    name: &'static str,
    status: Status,
    detail: &str,
    remedy: &str,
) -> Check {
    Check {
        marker: marker.to_string(),
        name: name.to_string(),
        status,
        detail: detail.to_string(),
        remedy: remedy.to_string(),
    }
}

/// `SETUP-MARKER-e5`: the project's `.ctxloom` and the config in it. A config
/// that will not parse is a finding, never a reason to stop the diagnosis.
///
/// `refused` is what every run would refuse the config with (its message and
/// fix), read as a run reads it: a `fail` row, since no run can start.
pub fn setup_marker(
    has_project: bool,
    config: Option<&str>,
    refused: Option<(&str, &str)>,
) -> Check {
    const M: &str = "DOCTOR-CHECK-SETUP-MARKER-e5";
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
            "ctxloom config create",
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

/// `DEPS-a1`: what the machine needs whatever the project is: git, and the
/// identity it commits with (as git resolves it where ctxloom runs, in her
/// own environment: `ctxloom_ports::GitIdentity`). The library itself no
/// longer commits; `bundle push` does, so that is what a missing identity
/// breaks (the session home's identity is seeded from the same).
pub fn deps(git_found: bool, identity_known: bool) -> Check {
    const M: &str = "DOCTOR-CHECK-DEPS-a1";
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

/// `AGENTS-b2`: every configured agent names the engine it runs, or the
/// profiles it is for (an agent bound to neither resolves nothing), and
/// resolves: one whose run would be refused as planned (`unresolved`, the
/// library's word: a bundle its profiles include that is not there, a
/// profile nobody has) is a `fail` naming the agent and why.
pub fn agents(config: Option<&str>, unresolved: &[library_application::AgentUnresolved]) -> Check {
    const M: &str = "DOCTOR-CHECK-AGENTS-b2";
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
            .unwrap_or("ctxloom agent edit <name> --profiles <profile>");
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

/// `CREDENTIALS-m5`: whether the credential every configured engine needs is
/// exported, in the mode the human's session authenticates in. One that is
/// not is a `fail` when nothing can run on it (a source of variables alone),
/// and a `warn` naming what a child needs when the primary can still sign in
/// (the engine's own login, or the source's file; owner ruling 2026-11-19).
/// Only presence is read, never a value, and "present" is not "accepted":
/// whether the engine accepts it is known only by launching the engine's own
/// CLI. A source that is a file alone is a `warn`: the primary session may
/// run on it, no child can.
pub fn credentials(layers: &[String], auth: &Auth) -> Check {
    const M: &str = "DOCTOR-CHECK-CREDENTIALS-m5";
    const N: &str = "credentials";
    let engines =
        library::config::engines::engines_in_use(&library::config::engines::merged(layers));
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
    // is said so in `auth status`'s words, never as present.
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

/// `VERSION-c3`.
pub fn version(version: &str) -> Check {
    row(
        "DOCTOR-CHECK-VERSION-c3",
        "version",
        Status::Ok,
        &format!("ctxloom {version}"),
        "",
    )
}

/// `HOOKS-TRUST-d4`: whether ctxloom's hooks (by `ctxloom` or by `name`, the
/// running binary's file name) are registered with the engine.
pub fn hooks(settings: &[(String, String)], name: &str) -> Check {
    const M: &str = "DOCTOR-CHECK-HOOKS-TRUST-d4";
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
        "ctxloom materialize",
    )
}

/// `GITIGNORE-f6`: a blanket `.ctxloom` ignore rule predates content moving
/// into `.ctxloom/`; left in place it un-tracks the project's own content,
/// a warning (the library is git-free, owner 2026-11-18).
/// And the other half: ctxloom's private state that git can see
/// (`unignored`, the patterns no ignore file covers).
pub fn gitignore(text: Option<&str>, unignored: &[&str]) -> Check {
    const M: &str = "DOCTOR-CHECK-GITIGNORE-f6";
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
            "ctxloom manage gitignore install",
        ),
        None if !unignored.is_empty() => row(
            M,
            N,
            Status::Warn,
            &format!(
                "git can see ctxloom's private state under .ctxloom ({}): neither .ctxloom/.gitignore nor .gitignore ignores it, so `git status` lists the cache, the runtime state, the project id and the lock files, which belong to this machine and not to the project",
                unignored.join(", ")
            ),
            "ctxloom manage gitignore install",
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

/// `MCP-INVOCATION-g7`: a settings file whose ctxloom entry LAUNCHES a
/// server. ctxloom ships no stdio MCP server, so the engine waits on a
/// handshake that never arrives. No record of this machine writing the entry
/// is read yet (S9 ports the records): the remedy is the by-hand one.
/// ctxloom is `ctxloom` or `name`, the running binary's file name.
pub fn mcp_invocation(files: &[(String, String)], name: &str) -> Check {
    const M: &str = "DOCTOR-CHECK-MCP-INVOCATION-g7";
    const N: &str = "MCP invocation";
    let bad: Vec<&str> = files
        .iter()
        .filter(|(_, text)| crate::hooks::launches_ctxloom_mcp(text, name))
        .map(|(path, _)| path.as_str())
        .collect();
    let Some(first) = bad.first() else {
        return row(
            M,
            N,
            Status::Ok,
            "no settings file launches a ctxloom MCP server",
            "",
        );
    };
    row(
        M,
        N,
        Status::Warn,
        &format!(
            "the ctxloom entry from {first} launches `ctxloom mcp serve`, which does not exist: the session comes up without ctxloom's tools and nothing says why"
        ),
        &format!(
            "this machine holds no record of writing that entry, so delete it from {first} by hand; a session renders its own endpoint"
        ),
    )
}

/// `STALE-HOOKS-n5`: hook entries running a `ctxloom hook` subcommand this
/// ctxloom does not have: the Go-era ones, once Go ctxloom is retired.
pub fn stale_hooks(stale: &[(String, Stale)]) -> Check {
    const M: &str = "DOCTOR-CHECK-STALE-HOOKS-n5";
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
    row(M, N, Status::Warn, &detail, "ctxloom doctor --fix")
}

/// `GO-ERA-HOOK-n6` (owner ruling 162): while Go ctxloom is present
/// (`legacy.go`), each Go-era hook entry is its own `info` row, left alone:
/// it may be a live hook of the Go ctxloom that shares the user's settings.
pub fn go_era_hooks(entries: &[(String, Stale)]) -> Vec<Check> {
    entries
        .iter()
        .map(|(file, entry)| {
            row(
                "DOCTOR-CHECK-GO-ERA-HOOK-n6",
                "Go-era hook",
                Status::Info,
                &format!(
                    "Go-era hook, left alone: {} runs `ctxloom hook {}` ({file}); Go ctxloom is present (legacy.go), and the hook is its own",
                    entry.event, entry.sub
                ),
                "once Go ctxloom is gone, set `legacy.go: retired` in the home config; then `ctxloom doctor --fix` removes it",
            )
        })
        .collect()
}

/// `NOT-CARRIED-r8`: every agent's engine carries what its profiles
/// configure; one that cannot (a hook on an event it has no form for) is a
/// warning naming the agent, its engine and each loss. The hook is not run;
/// nothing else of the agent is.
pub fn not_carried(losses: &[library_application::AgentLosses]) -> Check {
    const M: &str = "DOCTOR-CHECK-NOT-CARRIED-r8";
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

/// `STALE-DISTILLED-t1` (T30, S51): every distilled form matches the source
/// it was distilled from; one that does not (its source edited since, or no
/// digest recorded) is never used, its original is, and it is a warning
/// naming each, with the command that distills it again.
pub fn stale_distilled(stale: &[String]) -> Check {
    const M: &str = "DOCTOR-CHECK-STALE-DISTILLED-t1";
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
        "run `ctxloom fragment distill <ref>` (or `ctxloom command distill <ref>`) for each, or `ctxloom bundle distill <bundle>`",
    )
}

/// `SIDECARS-u4` (step 10c U5, owner T27, D15): each bundle whose metadata
/// is in the old layout, where it is no longer read, so the bundle is
/// refused whole; `found` is each one's message and the move that migrates
/// it, as the library says them. A warning: every other bundle still runs.
pub fn sidecars(found: &[(String, String)]) -> Check {
    const M: &str = "DOCTOR-CHECK-SIDECARS-u4";
    const N: &str = "every bundle's metadata is where ctxloom reads it";
    if found.is_empty() {
        return row(
            M,
            N,
            Status::Ok,
            "no bundle keeps its metadata in the old layout",
            "",
        );
    }
    let said =
        |pick: fn(&(String, String)) -> &str| found.iter().map(pick).collect::<Vec<_>>().join("; ");
    row(
        M,
        N,
        Status::Warn,
        &said(|(message, _)| message),
        &said(|(_, fix)| fix),
    )
}

/// `COMPANIONS-m4`: each enabled registered companion asked for its loadout,
/// through the one probe a session's assembly uses (OD-8): the ones that
/// answered, and why each other one gives nothing. Only a registered name is
/// ever run (companion.feature).
pub fn companions(
    asked: &library_application::Outcome<Vec<library_application::CompanionInit>>,
) -> Check {
    const M: &str = "DOCTOR-CHECK-COMPANIONS-m4";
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

/// `FOREIGN-WORKTREES-s9` (j001300): the project's worktrees ctxloom did not
/// create, each named with the states git measured and the exact commands
/// that remove it, which only she runs: ctxloom removes no worktree it did
/// not create. A dirty one's removal is the forced form and an unmerged
/// branch's delete is `-D`, each saying what it discards; a state not
/// measured is said unknown, and its command is the safe form, which git
/// itself refuses where it would lose work. Go: doctorCheckForeignWorktrees.
pub fn foreign_worktrees(root: Option<&str>, listing: &ForeignListing) -> Check {
    const M: &str = "DOCTOR-CHECK-FOREIGN-WORKTREES-s9";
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

/// `INGESTION-q7`: the one thing no check can confirm.
pub fn ingestion() -> Check {
    row(
        "DOCTOR-CHECK-INGESTION-q7",
        "delivered versus ingested",
        Status::Info,
        "ctxloom writes the context onto the engine's surface, but whether the engine reads it happens in a process ctxloom does not own",
        "",
    )
}
