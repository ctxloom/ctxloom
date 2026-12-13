---
id: broadband-starlight
title: Engine environment as a template
status: built, review pending
governs:
  - folic-kennel
---

Status: BUILT (section 11 says how and where it differs), awaiting the owner's
review of its wording. Owner ruling, 2026-11-27: `engines.<e>.env` stays but its shape
becomes TEMPLATED entries that permit a rename; ctxloom's own values (the
user's real home) can be templated in; `CTXLOOM_PERMIT_<NAME>` can probably be
omitted. Task `folic-kennel`.

## 0. What exists today

- `engines.<e>.env` and `agents.<a>.env` are LISTS of caller variable NAMES
  (schema `list(pattern(NoEquals))`, config schema 9). The agent's names merge
  over the engine's key by key (ruling 66; `engines::env_of`), each name
  carrying the layer that said it. A named variable passes through unchanged.
  `EngineSettings.env: Vec<String>`; the engine adapters let a caller variable
  through when `settings.env` names it (`engine-claude` `passes()`,
  `engine-opencode` drive).
- The only way to SET a value, or rename, is `CTXLOOM_PERMIT_<NAME>=v` in the
  caller's environment (rulings 78, 78a, 78b): `run_ports::apply_permits`,
  called once in `run_launcher::launch_of` after the engine built its command.
  Owned names are a denylist DERIVED from the command (`owned_names`: every
  name whose value is not the caller's as passed through, plus the run's own
  `also`: HOME, PATH, CTXLOOM_*, the tool homes), so a permit never replaces
  one; the run says `<permit> was not passed on`.
- A terminal session also offers its child-credential variables to what it
  starts as permits (`run_ports::permits_for` over
  `CredentialPolicy::child_env`, launch.rs step 3b), because claude withholds
  its own token from the `ctxloom mcp serve` it starts.
- The config has no templating of its own. Fragments use mustache `{{name}}`
  (`library::mustache`), which HTML-escapes and is the content language; it is
  wrong for an environment value.

## 1. The template grammar

A value is text with embedded references. One reference form:

    ${env:NAME}              the caller's variable NAME; else the project's .env (section 1b)
    ${dotenv:NAME}           NAME from the project's .env alone (section 1b)
    ${env:NAME:-default}     NAME, else `default` when NAME is unset or empty
    ${file:PATH}             the whole file at PATH as one secret (section 1c)
    ${ctxloom:<value>}       a value ctxloom provides (below)
    $$                       a literal `$`

Everything else is literal text. No nesting, no other operators, no
conditionals, no shell expansion, no recursion (a resolved value is never
scanned again).

Named ctxloom values, a closed set, each a plain path or text:

| name | value |
|---|---|
| `user_home` | the user's REAL home (`Place::user_home`, never the engine's relocated HOME) |
| `project_root` | the project's root (`CTXLOOM_ROOT`'s resolution) |
| `session_home` | the session home the engine's HOME is (empty under `session_home: host`: refused as unset) |
| `ctxloom_home` / `taskloom_home` | the real data dirs the app-homes branch (`feat/app-homes`) names in `run_ports::tool_homes`; rows are added when that branch lands (coordinate; see Q4) |

Why `${env:NAME}`:
- it is the form people already write for this (compose files, devcontainers,
  GitHub-style `${{ }}` aside), and the namespace prefix leaves room for
  `ctxloom:` without a second syntax;
- a bare `$NAME` is ambiguous at a word boundary, and `{{...}}` is mustache's,
  with escaping we must not apply and with `{{VAR}}`-left-verbatim-when-unset
  behaviour that would leak a template into a variable;
- in YAML a plain scalar may begin with `$`, but flow context and a leading `{`
  need quotes: the docs and every example QUOTE the value.

### 1b. The project's `.env` as a source (owner rulings 2026-11-27, task `threefold-canyon`)

The project ROOT's `.env` is a template SOURCE, nothing else: the engine
receives only what a template resolves from it, as ordinary environment
variables; an entry of the file no template names never reaches an engine.
Rules, all owner-ruled:
- the file is `<registered project root>/.env`, read PER CALL by the daemon for
  that project's launch (it serves many projects), READ ONLY (never written,
  copied or moved), never `~/.env`, and ONLY once the project is trusted;
- the real environment wins over the file; owned names are never taken from
  it (a reference to one is unset); values never render.

Forms. `${env:NAME}` reads the caller's real environment, then, when that has
no non-empty NAME, the `.env` (so precedence "the real environment wins" needs
no syntax); `${dotenv:NAME}` reads the `.env` alone, to name the project's
value even where her environment also sets NAME and to make a use of the file
greppable. One namespace would suffice for the precedence, but a second is
cheap, makes the trust gate's reach visible in the config (every
`dotenv:` reference is a read of the project's file), and lets a home-layer
template insist on the project's value (Q10). Both are `unset` when the file is
absent, unreadable, or the project untrusted.

Format: the dotenv common subset, parsed by ctxloom (no interpolation, no
command substitution, no multiline): `NAME=value`, optional `export `, `#`
comment lines, a value bare, `'single'` (literal) or `"double"` (the escapes
`\n \" \\` only); a malformed line is skipped and said by line number, never
its text; a file over 64 KiB or not a regular file is not read (a symlink is
followed only inside the project root; Q12).

Worktrees: a launch from a git worktree or a session's scratch checkout reads
the LIVE project's `.env`, never a copy: the key is the daemon's REGISTERED
project root for the project id (`RegisterProject`'s root; a worktree
resolves to its primary checkout's project id by the common dir
`Git::vcs_identity` records), not a walk up `.git` at the call, because the
daemon already holds it, it is the same root trust is judged at, and a scratch
checkout (outside the project, `<home>/.ctxloom/worktrees/...`) has no `.git`
chain to the project that does not pass through it. The launch's `CTXLOOM_ROOT`
(set to the live project) agrees with it; where they differ the registered
root wins.

Untrusted: the file is not opened. When a launch's templates would have read
it (any `dotenv:` reference, or an `env:` reference the real environment does
not satisfy) the run says it as a notice, never a refusal:
`library-application-notice-untrusted-dotenv` (the file held back until you
trust this project, fix `ctxloom trust`; wording a DRAFT), and the affected
entries are unresolved (omitted, name removed).

Seal keys (owner: one key PER PROJECT, held by the daemon, sourced from that
project's `.env`; the P3 seal ruling's daemon-wide `CTXLOOM_SEAL_KEY` goes).
The key is read by the daemon itself under the same gate (trusted project,
the project's `.env`, a name the daemon owns), and is not a template source:
`CTXLOOM_`-prefixed names are the run's own, so `${dotenv:CTXLOOM_SEAL_KEY}`
is unset like any owned name. A SEALED value composes with templates only
WHOLE: an entry that is exactly one reference to a value the daemon holds
sealed is opened by the daemon into the engine's resolved env at launch and
nowhere else; a template that composes a sealed value with other text is a
config error (a concatenation would put the opened secret into a string
nothing masks). The P3 spec (not in this repo's reach) owns the sealed wire
form; this is the seam it must meet (Q11).

Unset references. A reference to an unset (or, for `env:`, empty) variable with
no default makes the WHOLE entry unresolved. An unresolved entry is OMITTED
from the engine's environment, and the name is REMOVED even if the engine's
allowlist would pass the caller's own variable of that name (fail closed: a
renamed key that is missing must never silently fall back to a different
credential in the caller's environment). The run says so as a notice naming the
engine variable and the unset reference, never a value
(`library-application-notice-env-unset`; wording a DRAFT). It is never a
refusal: today a listed name that is unset is just absent. A literal is
resolved by definition. A reference to an unknown `ctxloom:` name is a CONFIG
error at load (exit 48), so a typo is caught before a launch.

The entry's KEY is the variable the engine receives (the name side of a
rename). Keys must be environment variable names (`is_env_name`) and may not
begin `CTXLOOM_` (the run's own: refused at load, exit 48, naming the path).

### 1c. A secret file as a source (owner rulings 2026-12-06, task `unstopped-nanometer`)

A launch made by the daemon runs in a scrubbed environment, so
`${env:CLAUDE_CODE_OAUTH_TOKEN}` finds nothing there: the variable is only in
the shell `ctxloom run` is typed in. `${file:PATH}` names a file the user keeps
the secret in instead:

```yaml
engines:
  claude-code:
    env:
      CLAUDE_CODE_OAUTH_TOKEN: "${file:~/.config/secrets/claude-token}"
```

- The WHOLE file is ONE secret (the Docker/Kubernetes/systemd secret-file
  convention); one trailing line ending (`\n` or `\r\n`) is not part of it.
  An empty file is unset. A file over 64 KiB, not UTF-8 or not a regular file
  is an error naming the path (`config-files-secret-file-*`); a link is
  followed on the host.
- PATH is ABSOLUTE or begins `~/` (the user's own home, not the engine's
  relocated one). A relative path is refused where the config is loaded
  (`file:` takes no default either): it would mean the daemon's working
  directory, which is nobody's.
- The PLAN reads the file, through the files port, so the text rides the
  launch record SEALED with the project's `.env` entries (under the key
  `file:PATH`), and a launch made later by a daemon with no such variable
  resolves it from the record. A file that is not there refuses the plan with
  `library-application-secret-file-missing`, naming the path. No value is
  ever logged, printed in a diagnostic or recorded unsealed.
- Trust is the `.env`'s: allowed in the home config and in a TRUSTED
  project's; an untrusted project's `env` is held back whole, its file is
  never opened, and the run says `notice-file-source-untrusted` for each
  entry that named one.
- In a CONTAINER the file is bound read-only at `/run/secrets/<VARIABLE>` (the
  secret-files mount layer, `isolation-ports`) when the entry is exactly one
  `${file:PATH}`; the variable is then given to neither the engine CLI's
  environment nor the create's arguments, and the engine is started through
  the image's `sh`, which exports `VARIABLE` from the mount and `exec`s the
  engine. (A composed value, `Bearer ${file:...}`, has no mount: it travels by
  name like any other.) The shell reads the file with `$(cat ...)`, which drops
  every trailing line ending, where the host path drops one.

## 2. The config shape (schema 10)

`env` is a mapping `ENGINE_VARIABLE: "<template>"`, on `engines.<e>` and
`agents.<a>`. A credential type's block (`engines.<e>.auth.<type>.env`,
schema 11) holds the same mapping of templates: the selected type's entries
compose with the engine's `env`, per key, and name where a value comes from,
never hold one.

```yaml
schema_version: 10
engines:
  claude-code:
    env:
      HTTPS_PROXY: "${env:HTTPS_PROXY}"            # pass through unchanged
      ANTHROPIC_API_KEY: "${env:MY_KEY}"           # rename: the engine's name, her variable
      TEAM_MODE: "strict"                           # a literal
      PROXY_URL: "http://${env:PROXY_HOST:-localhost}:8080"   # composed, with a default
      MYTOOL_DATA: "${ctxloom:user_home}/.mytool"   # a ctxloom-provided value
agents:
  reviewer:
    engine: claude-code
    env:
      ANTHROPIC_API_KEY: "${env:REVIEWER_KEY}"      # replaces the engine's entry of that key
```

A bare list is NOT accepted at schema 10 (one shape per version); `agent
create|edit --env NAME` writes `NAME: "${env:NAME}"` and `--env NAME=TEMPLATE`
writes the template; an edit's `--env` replaces the agent's mapping (as it
replaces the list today). The null shorthand (`HTTPS_PROXY:` alone) is not
adopted (Q2).

## 3. Merge and precedence

- Key by key, as ruling 66 and the config layering already do: engine block,
  then the agent's `env` over it (the agent's entry of the same key replaces
  the engine's WHOLE, source `agent`; there is no per-reference merging), and
  `run --engine X` merges X's engine block with the agent's, as today. Config
  layers (home, project) merge mappings key by key; a higher layer cannot
  delete a lower layer's key (as today an agent cannot narrow the engine's
  list). Removal is Q3.
- Order inside one launch: the engine adapter builds its command from the
  curated allowlist and credential source (unchanged), then the templates are
  applied over it in the one place permits are applied today (`launch_of`
  step 3, replacing `apply_permits`), then the owned-name check. A template
  may therefore override an allowlisted pass-through (that is the rename).
- OWNED NAMES (ruling 78b stands, moved from permits to templates): the
  denylist is still DERIVED (`owned_names`, from the command and the run's
  own names), so a key that is owned is not applied and the run says `env
  <NAME> was not passed on: ctxloom sets it for the engine` (replaces
  `<permit> was not passed on`; same catalog slot, wording a DRAFT). HOME,
  PATH, CLAUDE_CONFIG_DIR, OPENCODE_CONFIG_DIR, the XDG bases, `CTXLOOM_*`,
  and every `tool_homes` row (RUSTUP_HOME, CARGO_HOME, npm_config_cache, and
  the ctxloom and taskloom data-dir rows of the app-homes branch) are owned
  because the launch sets them; nothing about templating changes that, and a
  new `tool_homes` row is owned the moment it exists (no list to keep in
  sync). The one name checkable without a launch, the `CTXLOOM_` prefix, is
  also refused at load.
- INTERACTION WITH tool-homes: tools find their own data through their
  data-dir variables (the owner's principle); `tool_homes` sets each to the
  user's real value (the user's variable, else the default under `user_home`)
  and owns the name. Templating is for names ctxloom does NOT set: it can
  COMPOSE a path for another tool with `${ctxloom:user_home}`, and may read
  the same caller variable the row reads (`${env:CARGO_HOME}`) but cannot
  write the row's name. HOME is overridden explicitly for the agent runners
  only, and stays owned.
- The child's hand-off (what a launching client sends the daemon of its
  environment, `child_may_have`, `launcher_environment`) must send every
  caller variable a template of that engine REFERENCES; the engine adapters'
  `settings.env.iter().any(..)` pass-through is replaced by
  `EngineSettings::referenced_names()`.
- `ANTHROPIC_AUTH_TOKEN` stays the primary's alone (ruling 15) unless a
  template on that engine names it as a KEY: the explicit entry is ruling
  78a's grant, in the config where it can be reviewed, and it may be a
  distinct credential: `ANTHROPIC_AUTH_TOKEN: "${env:CHILD_TOKEN}"` removes
  78a's accepted cost (the child holding the primary's token). A project
  layer's entry is held back until trusted (section 7).
- Credential evidence (`runs-no-credential`, the credential policy's
  `child_env`): judged on the engine's RESOLVED environment, so
  `ANTHROPIC_API_KEY: "${env:MY_KEY}"` with MY_KEY set satisfies a child's
  credential (Q5).

## 4. Secrets

A resolved value is a credential as often as not.
- A `Template` is parsed config data: its `Debug` and json show the KEY and
  the reference NAMES (`${env:MY_KEY}`, `ctxloom:user_home`), and a literal
  as `literal`, never its text (a literal can be a secret too).
- A resolved environment is a `RedactedEnv`/`Permits`-style type: `Debug`
  names the variables, withholds every value (as the rest of ctxloom).
- No log, notice or error carries a resolved value or a literal; notices carry
  names (the engine variable and the unset reference).
- A dry run and `engine|agent show` give NAMES and WHERE THEY COME FROM only:
  `settings.env.value` stays the list of engine variable names, and
  `settings.env.keys[]` gains the additive field `from` (`EnvKey.from`):
  `env:MY_KEY`, `env:A,B` for a composed entry, `ctxloom:user_home`, or
  `literal`; never a value, never a literal's text. Text says `env  ANTHROPIC_API_KEY
  (from env:MY_KEY)  (engines.claude-code)`.
- Config hygiene (Q6, as amended by R-secrets-warn-only): a literal that
  `secret-mask` judges random-looking is said in any layer, project or home,
  with a fix naming `${env:NAME}`, and loaded as written. Nothing refuses it.

## 5. Retiring `CTXLOOM_PERMIT_<NAME>`

Recommendation: retire it completely in the same change as the shape (one
break, hard migrate, prerelease; no alias, as every earlier retirement). A
`CTXLOOM_PERMIT_*` variable in the caller's environment is no longer read: it
is never forwarded, never passed on, and the run says once per variable, as a
notice, `CTXLOOM_PERMIT_<NAME> is no longer honoured` with the fix naming the
config entry that replaces it (`run-ports-permit-retired`, wording a DRAFT;
kept until the next schema bump, then deleted).

| Use today | Replacement |
|---|---|
| A variable the engine's block withholds (ruling 78: opencode's `OPENCODE_API_KEY`) | `engines.opencode.env: {OPENCODE_API_KEY: "${env:OPENCODE_API_KEY}"}`; a rename `${env:MY_OC_KEY}` where her variable has another name; a one-off: `--config-set 'engines.opencode.env.OPENCODE_API_KEY=${env:MY_OC_KEY}'` (the override keeps the case typed) |
| Same, for a child's turn and a terminal alike | the same entry: templates apply to every launch kind at the one place permits were |
| A permit for a name ctxloom sets (78b) is ignored and said | the same owned-name check applies to a template key; same notice slot |
| `CTXLOOM_PERMIT_ANTHROPIC_AUTH_TOKEN` gives a child the primary's token (78a) | an explicit `ANTHROPIC_AUTH_TOKEN: "${env:...}"` entry on the engine, which may be a DISTINCT token; trust-gated in a project layer |
| `permits_for(child_env)`: the terminal offers its child-credential variables as permits so a launched child is judged and handed them (launch.rs 3b) | FORK, Q1: the launch writes ctxloom's server entry in `ctxloom-mcp.json` with `env: {NAME: "${NAME}"}` for each child-credential name, so claude expands them from its own environment into the server it starts (no value at rest); needs a probe on claude (the `scripts/mcp-env-probe.sh` precedent). Fallback if claude does not expand: ctxloom-OWNED `CTXLOOM_CHILD_<NAME>` carriers set by the launch, read only by `mcp serve` (the run's own names, never user-settable, so not a permit) |
| `Ignored::{RunsOwn, NoName, Owned}`, `PERMIT_PREFIX`, `permits`, `apply_permits`, `owned_names`' permit users | `owned_names` is kept (renamed use); the rest is deleted; `Permits` Debug test goes with it |
| docs: run.feature "A CTXLOOM_PERMIT_<NAME> variable reaches the agent as <NAME>" rule (6 scenarios), CLAUDE.md rulings 78/78a/78b paragraphs | rewritten as the template rule; this spec's `engine_env.feature` is the replacement |

## 6. Config schema version and the migration

Today's schema is 9 (`CURRENT = 9`, `OLDEST = 7`, `layer::migrate`). This is
a change to the on-disk shape, so it is schema 10 and `OLDEST` stays 7.

Owner's migration rule (2026-11-27): monotonic versions; each version a typed
object; a forward step `V9 -> V10` as a `TryFrom` in rust-support's `migrate`
registry (rust-support main `4072952`, one commit above the pinned
`e92609d`; the repin moves the whole rust-support family and
`cargo-deny`/arch-lint as `cargo local-pins repin` does); migrated in memory first,
write-back optional and explicit (with a backup), only where a writer exists
(`config edit`, `config set`, the agent writes already rewrite a section).

Forward step 9 -> 10 (pure, total over what 9 accepts):
- for `engines.<e>.env` and `agents.<a>.env`: a sequence of strings
  `[A, B]` becomes the mapping `{A: "${env:A}", B: "${env:B}"}`, order kept;
  a missing key, or `null`, stays absent; a value that is not a sequence of
  strings is left untouched for the strict decode to refuse (the existing
  convention of 8 to 9);
- `schema_version` becomes 10.
The step loses nothing (a pass-through is the old meaning exactly), so the
read is always safe. No `back` step: a template that is not a pass-through has
no list form (the registry's `back` is optional).

Implementation cost to name: the registry requires one forward step per
version from `OLDEST`, so the existing imperative 7 to 8 and 8 to 9 steps in
`layer::migrate` are ported to typed `V7`/`V8`/`V9` steps in the same change
(each a wrapper over the `angzarr_yaml::Value` the layer already holds). The
`Note::Older/Newer` refusals (exit 48, D15) are the registry's `readable`.
`config create` and the scaffold stamp 10; `config.feature`'s `schema_version:
9` expectations become 10; existing scenarios that write a v9 list (engine,
agent, trust, run) then double as the migration's acceptance tests and are
left as they are.

## 7. Trust

(The project's `.env` is gated separately and wholly: section 1b.)

Ruling 46's set holds back `engines.<e>.command`, `auth.login.file` and
`session_home: host` from a project layer until `ctxloom trust`. Today a
project's `env: [AWS_SECRET_ACCESS_KEY]` is NOT held back and already hands
the engine a caller secret. Templating widens that (rename, composition, a
value from ctxloom's own), so recommend: `engines.<e>.env` and `agents.<a>.env`
JOIN the set (each key reported as `engines.<e>.env.<NAME>` by the untrusted
notice; a launch that reads one is `runs-untrusted-project-settings`; the
home layer is unaffected). This changes behaviour for an untrusted project
that lists env names today (Q7).

## 8. Seams the implementation touches

- `library::config::schema` (`env` becomes `map_of(template)`, a
  `Pat::Template` validator, the `CTXLOOM_` key rule), `layer.rs` (the step),
  `engines.rs` (`env_of`, `Effective.env`, `env_keys`: entries, not names).
- a pure `run_ports::env_template` (parse, `resolve(caller, ctxloom_values)
  -> (resolved, unresolved)`, `Debug` withholding), `EngineSettings.env:
  Vec<EnvEntry>` and `referenced_names()`.
- `run_launcher::launch_of` step 3/3b, `run_ports::permit` (deleted down to
  `owned_names`), engine-claude and engine-opencode `passes`, `child_may_have`,
  `library-api::resources` (`EnvKey.from`, additive), `agent create|edit
  --env`, `config` trust (`strip_project_only`), CLAUDE.md ("The engine block
  reaches the drive", the permit and owned-name paragraphs, Engines schema,
  the config-words table), `docs/config`.

## 9. Open questions (forks the owner has not ruled)

1. Terminal child credentials without permits. Recommend the `${NAME}` entry
   in ctxloom's MCP server `env`, after a probe; fallback owned
   `CTXLOOM_CHILD_<NAME>` carriers. Either is invisible to the user.
2. Null shorthand for pass-through (`HTTPS_PROXY:`)? Recommend NO: one
   spelling, `"${env:NAME}"`; `agent create --env NAME` covers the CLI.
3. Removing a lower layer's key (a project dropping a home entry). Recommend
   not now: merge only adds, as the list did.
4. The `ctxloom:` value set. Recommend the five above, adding
   `ctxloom_home`/`taskloom_home` only when feat/app-homes lands its rows
   (the same change that makes them owned names).
5. Credential evidence on the resolved environment (section 3). Recommend
   yes, else a renamed key can never satisfy a child's credential.
6. A random-looking literal in a project layer: said, not refused (R-secrets-warn-only
   overrode the recommendation to refuse; the home layer warns the same way).
7. Env joins the trust set (section 7). Recommend yes; it closes an existing
   exposure and is the only way a project-layer rename is safe.
8. Static owned-name refusal at load beyond `CTXLOOM_*`. Recommend NO: the
   launch-time derived denylist is the single source; a static copy drifts.
10. Namespaces: `env:` falls through to the `.env` and `dotenv:` reads it
   alone (recommended: the ruled precedence needs no syntax and the file's
   reach is auditable), versus one namespace, or two strictly separate
   (`env:` real only, `dotenv:` file only, precedence by author).
11. Seal composition (section 1b): whole-value only. Recommend yes; the P3
    spec must confirm the daemon-held per-project key and the open step.
12. A symlinked `.env`: recommend followed only inside the project root,
    else not read and said.
9. Unset reference: omit and remove the name (recommended, fail closed) versus
   omit and leave the allowlist's pass-through.

## 10. The red spec

`crates/root/bin/ctxloom/features/cli/engine_env.feature` (scenarios, red),
its step definitions in `gherkin_capture_opencode.test.rs`, and unit tests at
the seams that already exist: `layer.test.rs` (the 9 to 10 step),
a `.env` source's scenarios (a reference, the untrusted hold-back, a worktree
launch) in the same feature, `schema.test.rs` (the mapping accepted, the list and a `CTXLOOM_` key
refused), `engines.test.rs` (`effective` over a mapping), run-ports
`permit.test.rs` (a permit forwards nothing). Types that do not exist yet
(`Template`, `EnvEntry`) are not stubbed: the first implementation commit
adds their tests beside them. Scenarios of run.feature's permit rule and
config.feature's stamps that this contradicts are listed in section 5 and 6
and rewritten by the implementation.

## 11. As built (differences from the design above)

- The grammar and its resolution are `crates/core/domain/env-template` (pure),
  not `run_ports::env_template`: the config schema (a read model) and the
  launch (a port and an application) both need it, and neither may see the
  other. `run-ports` re-exports it for the adapters. The `ctxloom:` values are
  the five of section 1, with `ctxloom_home` and `taskloom_home` (Q4) defined
  once in `env_template::World`: the user's own `CTXLOOM_DATA_DIR` or
  `TASKLOOM_HOME`, else `<user home>/.ctxloom`.
- Q1 was not probed: a terminal session's child credentials ride the run's
  own `CTXLOOM_CHILD_<NAME>` carriers (the spec's fallback), set only for the
  engine's child-credential names and applied as the name to a child's launch.
- The built-in `TASKLOOM_HOME` row of `run_ports::tool_homes` is deleted; its
  mapping is `library::config::engines::DEFAULT_ENV`, one default entry
  beneath every engine's config (`TASKLOOM_HOME: ${ctxloom:taskloom_home}`)
  that a config entry of the same variable replaces, so sessions see the
  user's tasks with no config edit and no companion is named in the launch.
- The `.env` is read by the plan (`ConfigFiles::project_dotenv`) and carried
  in the order as the entries the templates name; a worktree is resolved
  through its `.git`. The per-project seal key sourced from the `.env`
  (task threefold-canyon, ruling 3) is not built.
- A write into a file of an older generation that holds an `env` brings the
  whole file to generation 10 (no backup yet); the 9 to 10 step is by hand in
  `layer::migrate` until tidemark is pinned (task liable-wad).
