# Relocated homes and roots

The standard for how ctxloom and the tools it carries (taskloom, ltk,
reprise) decide where their data and config live and which project they act
on, when `HOME` or a tool's own variables have been moved, and what an
external client (the VS Code extension) must do. Verified against the code on
2026-12-01; code is cited as `crate::symbol`.

## The rules

1. Two questions, never mixed: WHERE is the tool's data/config (a home), and
   WHICH project does this call act on (a root). Each has its own variable
   and flag.
2. Precedence is always: explicit flag, then the tool's OWN variable, then
   the default. Nothing else.
3. Each tool reads only its OWN variables. taskloom does not read
   `CTXLOOM_*`; ctxloom does not read `TASKLOOM_*`. A tool that must reach
   another's data is told by a launcher that sets that tool's variable.
   The one exception is `CTXLOOM_PROJECT_ID` (owner ruling 2026-12-01):
   project identity is shared across the family, so taskloom reads it too.
4. A home variable names the data directory itself (`CARGO_HOME` style), not
   its parent. `CTXLOOM_DATA_DIR` is the `.ctxloom` directory; so is
   `TASKLOOM_HOME`.
5. A relocated `HOME` is a relocation, not a home to resolve against. A
   process whose `HOME` was moved finds its data only through its home
   variable, or the account database; it never infers the account's home from
   `HOME`.
6. An inherited root gives way to the working directory's repository; a root
   named on purpose (`--root`) does not.
7. A session's variables identify the session. A client that is not that
   session scrubs them.

## ctxloom

| Question | Flag | Variable | Default |
|---|---|---|---|
| Project root | `--root[=<dir>]` (a bare `--root` is refused) | `CTXLOOM_ROOT` | the walk up to the nearest `.ctxloom`, stopping at a git root; else the home config alone |
| ctxloom home (store, daemon files, user library) | `--data-dir <dir>` | `CTXLOOM_DATA_DIR` (the `.ctxloom` directory itself) | `<HOME>/.ctxloom` for a CLI process; the account's `.ctxloom` for the daemon |
| Project id | `--project` | `CTXLOOM_PROJECT_ID` | the registry entry / `.project-id` marker of the root |

- `--root` is applied by putting `CTXLOOM_ROOT` into the process's environment
  snapshot before anything is wired (`ctxloom_compose::root_flag::applied`),
  so this process and the daemon (which reads the caller's environment) see
  one answer. It also sets `CTXLOOM_ROOT_PINNED=1`
  (`ctxloom_compose::root_flag::PINNED`): a pinned root is never given way.
  `--data-dir` is `root_flag::data_dir_applied`, the same way, onto
  `CTXLOOM_DATA_DIR`.
- Not pinned: a `CTXLOOM_ROOT` whose directory is in another repository than
  the working directory's is given way to the working directory's
  (`config_files::root_overridden`, `find_app_dir`; the notice says so).
- `--home` is a different thing: the home CONFIG layer (the `~/.ctxloom`
  `config.yaml` applied beneath the project's). Do not use it to relocate.
- The CLI's home is `CTXLOOM_DATA_DIR`, else `HOME` (`USERPROFILE` on Windows)
  plus `.ctxloom` (`ctxloom_compose::Wiring::new`). The daemon's home is
  `CTXLOOM_DATA_DIR` if its spawner gave one, else the ACCOUNT's default from the
  system's account database, never its `HOME`
  (`ctxloom_compose::daemon::daemon_home`, `account_home`). There is one
  daemon per OS user; its lock and discovery file are always under the
  account's `.ctxloom/daemon/` (`daemon::files::instance_lock_path`), so
  clients find it whatever home it serves (see `docs/clients.md`).
- The daemon is spawned with a minimal environment (`PATH`, `TMPDIR`, `LANG`,
  `LC_ALL`, the Windows startup variables) plus the spawner's `CTXLOOM_DATA_DIR`
  when set; never the spawner's `HOME`, profile or XDG variables.

- A temporary project on the real store is refused
  (`ctxloom_compose::temp_root::refuse`, run by `Wiring::new`): when the
  project root (`CTXLOOM_ROOT`, else the nearest `.ctxloom`, else the working
  directory) is under `/tmp`, `/var/tmp`, `/dev/shm` or the environment's
  temporary directory (a Claude Code scratchpad is under `/tmp`), and the data
  directory is at or under the account's `.ctxloom` (the account database's
  home, never `HOME`), the command fails with
  `ctxloom-compose-temp-root-on-real-store` and registers nothing. Point
  `CTXLOOM_DATA_DIR` (or `--data-dir`) at a sandbox directory, or set
  `CTXLOOM_ALLOW_TEMP_ROOT_ON_REAL_STORE=1` (a variable only; hooks take no
  flags) to use the real store on purpose. Every client command that opens a
  wiring is held to it; `--help` and `--version` open none, and the daemon
  is not held to it (its own start, and its reads for a client, use
  `Wiring::unguarded`). Where the account's home cannot be looked up,
  nothing is refused.

Why `CTXLOOM_HOME` was the directory itself: commit 83bcf2677 ("ctxloom's home
is CTXLOOM_HOME, the .ctxloom directory itself; TASKLOOM_HOME is passed back
to agents") replaced the retired variable that named the directory
CONTAINING `.ctxloom` with it, as `CARGO_HOME` names `~/.cargo`, with no alias.
The variable has since been renamed `CTXLOOM_DATA_DIR`, with no alias.

## taskloom

| Question | Flag | Variable | Default |
|---|---|---|---|
| Data directory | none | `TASKLOOM_HOME` (the `.ctxloom`-style directory holding `projects/`) | `<home>/.ctxloom` |
| Config home | none | the PARENT of `TASKLOOM_HOME` when set | `HOME` (`USERPROFILE` on Windows), else the account's home, and only where `HOME` is unset |
| Project id | `--project` | see the known gap | the root's marker / registry |
| Project root | none yet | see the known gap | the nearest ancestor holding `.git`, else the working directory |

Source: `tasks_lib::Builder::from_env` (the data directory and config home
rule is in its comment), `tasks_lib::HOME_VARIABLE`.

OWNER RULING 2026-12-01: taskloom must NOT read `CTXLOOM_ROOT`; that
coupling is old. taskloom resolves its own root: its own flag or variable,
else the walk from the working directory. `--root` as taskloom's own flag
(mirroring ctxloom's: flag beats variable beats walk) survives. taskloom
KEEPS reading `CTXLOOM_PROJECT_ID` (rule 3's one exception). Whether taskloom
gets its own root variable is open. See Known gaps.

## ltk and reprise

- ltk: no home or root variable found. Its `--help` lists none, and its
  config is project-local (`.ltk/config.yaml`). The installed binary is Go
  and its source was not located, so this is from `--help` and `strings`
  only: unverified beyond that.
- reprise: no home or root variable. It acts on the path it is given and
  keeps a per-scan cache under `<path>/.reprise/cache/`; the only variables
  it reads are diagnostic (`REPRISE_TIMING`, `REPRISE_MEMORY_FORCE_GATE`).

Both follow the standard by having nothing to relocate. A new tool that does
keep user data must add its own `<TOOL>_HOME` naming the data directory.

## The session environment

OWNER RULING 2026-12-08 (supersedes ruling 112 for `HOME`): claude's
`HOME` is not relocated on the host. A ctxloom session (terminal or
child) runs claude with the caller's own `HOME`; only `CLAUDE_CONFIG_DIR`,
set to the session home `<ctxloom home>/sessions/<harp>/home/`, isolates
claude's own state (settings, skills, commands, transcripts, `.claude.json`).
A session home hides the user's configuration only where that is the one way
to harness the engine, and for claude it is not needed for `HOME`.

Accepted cost: what the engine's tools keep under `~` (gh's `.local/state`,
and the like) lands in the user's real home again, not in the session's. Revisit
if stray writes into real dotfiles become a problem.

- Under `session_home: host` `HOME` is the user's own, as before, and
  `CLAUDE_CONFIG_DIR` is her `~/.claude`.
- On Windows the profile variables (`USERPROFILE`, `APPDATA`, `LOCALAPPDATA`)
  pass on as the caller has them.
- A container launch sets the container's own `HOME`: the session home, the
  one directory mounted into it, at the path the host has it
  (`ctxloom_compose::container_launcher`). The user's host home does not
  exist there.
- opencode still relocates `HOME`, every `XDG_*` and `OPENCODE_CONFIG_DIR`
  into its session home (`engine_opencode::drive`). Whether
  `OPENCODE_CONFIG_DIR` and the `XDG_*` directories alone isolate it is
  unverified: `opencode debug paths` puts its data, cache, config and state
  under the `XDG_*` variables, but its `home` and the `~/.claude` files it
  reads for compatibility follow `HOME`. So for opencode the tool-home
  variables, the Windows profile relocation, the git identity seed and the
  `TASKLOOM_HOME` default below still hold: they exist because `HOME` is
  relocated. Claude is given them too, redundantly.

The environment is a curated allowlist of the caller's variables
(`engine_claude::drive::ENV_ALLOWLIST`, `INTERACTIVE_ENV_ALLOWLIST`; opencode
has its own in `engine_opencode::drive`) plus what the launch sets:

| Variable | Set by | Purpose |
|---|---|---|
| `HOME` | the engine adapter | the caller's own (claude); the session home (opencode, a container) |
| `CTXLOOM_DATA_DIR` | the launch (`run_ports::DATA_DIR_VARIABLE`) | the real ctxloom home, because the engine's `HOME` is not necessarily it; hook processes and the agent's own `ctxloom` calls find the store through it |
| `CTXLOOM_ROOT` | `run_launcher::set_up_launch` (`run_ports::ROOT_VARIABLE`) | the live project's root, whatever the workspace (a scratch checkout holds only the tracked `.ctxloom`); owned, so no config entry replaces it |
| `CTXLOOM_SESSION` | `run_ports::name_the_run` (`run_ports::SESSION_VARIABLE`) | the run's session resource name, `projects/{p}/sessions/{s}`; the one session variable (`CTXLOOM_SESSION_HARP` is retired) |
| `CTXLOOM_RUN` | `name_the_run` (`run_ports::RUN_VARIABLE`) | the run's id (UUID), not a secret |
| `CTXLOOM_DELEGATION_LIMIT` | `name_the_run` (`run_ports::DELEGATION_LIMIT_VARIABLE`) | how many open children the session's launch grant lets it hold; its MCP server lists no `child_launch` when it is `0`. Absent: no grant says otherwise. Never inherited from the caller. The runner's launch context replaces it (R6) |
| `TASKLOOM_HOME` | the engine env's lowest layer, `library::config::engines::DEFAULT_ENV` = `${ctxloom:taskloom_home}` (`env_template::World`) | the user's real taskloom store, because `HOME` is relocated (opencode); a config entry of the same name replaces it |
| `RUSTUP_HOME`, `CARGO_HOME`, `npm_config_cache` | `run_ports::tool_homes` | the user's real toolchain data, because `HOME` is relocated (opencode); owned |
| engine credential (the variables of the credential type `auth.use` selects: `CLAUDE_CODE_OAUTH_TOKEN` for `subscription`, `ANTHROPIC_API_KEY` for `api-key`; interactive: `ANTHROPIC_AUTH_TOKEN`) | passed from the caller, allowlisted | authenticates the engine |

(Observed in a live session of this repo: `CTXLOOM_DATA_DIR`, `CTXLOOM_ROOT`,
`CTXLOOM_RUN`, `CTXLOOM_SESSION`, `TASKLOOM_HOME` and a credential variable
are set.)

Hook variables (`run_ports::HOOK_VARIABLES`: `CTXLOOM_ENDPOINT`,
`CTXLOOM_BEARER`, `CTXLOOM_RUN`, `CTXLOOM_TLS_CERT`, `CTXLOOM_SESSION`) are
never passed on when inherited: `name_the_run` removes all five and sets only
the run's own session and run. The endpoint, bearer and certificate are not
set by any host run; a hook finds the user's daemon through the discovery
file. `CTXLOOM_ROOT_PINNED` is on no allowlist, so no session carries it.

A name a launch owns (`HOME`, `PATH`, the tool homes, `CTXLOOM_ROOT`, any
`CTXLOOM_*` key) is never replaced by a config env entry; the entry is
reported (`library-application-notice-env-not-passed`).

## What an external client must do

A client (the VS Code extension) that may itself have been started from a
session terminal inherits all of the above. It is not that session.

- ctxloom: pass `--root <workspace folder>` rather than relying on the
  working directory or an inherited `CTXLOOM_ROOT`. This is the only form
  that is never given way (it pins).
- taskloom: until taskloom stops reading `CTXLOOM_ROOT`, scrub
  `CTXLOOM_ROOT` and `CTXLOOM_PROJECT_ID` from its environment, or pass
  `--project <id>`. Resolve the id with `taskloom manage project show` run
  in the workspace folder with those two scrubbed. Once taskloom has its own
  `--root`, pass that instead of scrubbing.
- Scrub `CTXLOOM_SESSION`, `CTXLOOM_RUN`, the other hook variables
  (`CTXLOOM_ENDPOINT`, `CTXLOOM_BEARER`, `CTXLOOM_TLS_CERT`) and any engine
  credential variable: they identify a session or authenticate an engine,
  and the client is neither.
- Keep `CTXLOOM_DATA_DIR` and `TASKLOOM_HOME`: they name the real data directories.
  A client that scrubs them while keeping a session's relocated `HOME`
  points the tools at an empty home.
- Restore the account's `HOME` (the account database's, not the inherited
  one) for any tool that falls back to `HOME`. ctxloom's CLI does, and so
  does taskloom for its config home; the daemon does not (it uses the
  account database).

## Known gaps (code does not yet meet the standard)

1. taskloom reads `CTXLOOM_ROOT`
   (`tasks_lib::Builder::from_process` / `from_env`; the registry's
   `project_registry::Environment`), and has no `--root`. (Its reading of
   `CTXLOOM_PROJECT_ID` is allowed: rule 3's exception.) In a session
   `CTXLOOM_ROOT` is the session's project, so taskloom run in another repo
   silently acts on the session's project, and a write lands in the wrong
   log. Task `uninjured-strife` (taskloom store), with the owner ruling
   above superseding its options (a)-(d).
2. ctxloom: `CTXLOOM_ROOT` naming another repository: the notice says the
   working directory's repository is used, but the project id resolves
   against the named root. Cause visible in code: `find_app_dir` gives the
   inherited root way (`root_overridden`), while
   `ctxloom_compose::Wiring::environment` passes `CTXLOOM_ROOT` raw to the
   registry. Task `oozy-hermit` (ctxloom store).
3. The engine env still has no per-tool mapping in config beyond the
   built-in default: `TASKLOOM_HOME` comes from `DEFAULT_ENV`, a tool named in
   launch-adjacent code. Task `dragonish-clubhouse` asks for it to be written
   by `init` from a companion's setup guidance, and the built-in row deleted,
   with a test that no companion name remains in launch code. (The row has
   moved from `tool_homes` to `DEFAULT_ENV`; the named gap stands.)
4. The acceptance harness uses one home for `CTXLOOM_DATA_DIR` and `HOME`, so the
   two-homes path (the justfile's `CTXLOOM_DATA_DIR=~/.ctxloom`) is untested by
   default. Task `little-vertigo` (its text may be stale: it names the
   retired daemon-root variable, `CTXLOOM_HOME`; triage marked it unclear).
5. The CLI and the daemon resolve an unset `CTXLOOM_DATA_DIR` differently: the
   CLI from `HOME` (`Wiring::new`), the daemon from the account database
   (`daemon_home`). With a relocated `HOME` and no `CTXLOOM_DATA_DIR`, the two
   can serve different homes. Observed in code only. Standard rule 5
   (adopted by the owner 2026-12-01) says the account database. Task
   `uncounted-snide` (ctxloom store).
6. taskloom takes its config home from `HOME` when `TASKLOOM_HOME` is unset
   (`tasks_lib::Builder::from_process`), so a relocated `HOME` moves it,
   against rule 5. Task `undesired-starlet` (taskloom store).

## XDG Base Directory

The XDG spec is not followed for ctxloom's or taskloom's own data: both use
`~/.ctxloom` (`<HOME>/.ctxloom`, one directory the two share, with
`projects/` for taskloom), not `$XDG_DATA_HOME`/`$XDG_CONFIG_HOME`.
No decision recording a reason for choosing it over XDG was found. What is
recorded is narrower: `docs/decisions/daemon-night-20261110.md` D-N23 rejects
`$XDG_RUNTIME_DIR` for the daemon's discovery file (tests reach the
developer's daemon), and the project notes say there is no runtime directory
because `XDG_RUNTIME_DIR` is a variable, absent on macOS and Windows. ctxloom
does honour XDG for other tools' settings it reads (opencode's
`$XDG_CONFIG_HOME/opencode`) and relocates the XDG bases per session
alongside `HOME`. The reason for `~/.ctxloom` is unrecorded; a new tool
follows the family (`<TOOL>_HOME`, default under `~/.ctxloom`) unless the
owner rules otherwise.
