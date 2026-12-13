# world: base
# Ported from cli/init.feature (rev f36e8dfb2)
# NOT ported: the scenario tagged @pending: the first-init rule's first (it
#   asks its questions over a pty, and says what it chose for the rest, which
#   is not built). The rule's companion scenarios run with a terminal stood in.
# Divergence from Go (owner rulings 117 and of 2026-12-02): a first init seeds
#   a bare default profile, and registers ctxloom-default as a trusted remote
#   (cloning it as `remote create` does), and makes the default profiles and
#   agents, unless --bare. Acceptance inits that must not clone github use
#   --bare, or `git cannot reach github`.
@doc
Feature: init — the setup interview, and what it does to a project that already has one

  Covers: `ctxloom init` and `ctxloom init prompt`.

  `init` is the command someone runs once. On a directory with no `.ctxloom` it
  scaffolds the project: its config, a default profile that includes
  ctxloom-default's general bundles, and ctxloom-default (github.com/ctxloom/ctxloom-default) as a trusted
  remote, and default profiles and agents (one question at a terminal asks where
  agents run; off a terminal `--runtime` says, and without it there are profiles
  and no agents), all of which `--bare` leaves out. At a terminal it confirms that
  remote as `[Y/n]` and asks for more bundle repositories, one at a time (an
  `owner/repo` or a URL, a blank line to finish), each added as `--remote`
  adds one. Off a terminal nothing is asked and only the flags apply, and the
  output says no additional repositories were asked for. A remote whose clone
  fails (offline) stays registered, and a coded warning says its content was
  not fetched; init goes on. Then — on a terminal — it hands
  the whole thing to your engine for one setup interview:
  companions, then profiles and content, then agents bound to them. It writes
  no engine file into the project: the interview, like every `ctxloom run`, is
  a session carrying ctxloom's hooks and MCP server in its own session home. It is a solo core verb
  with exactly one thing under it, `init prompt`, which re-emits that
  interview body for a shell or a script.

  After the interview ends cleanly, init offers to restart her into the configured
  session, as `[Y/n]`: a bare Enter accepts; n or no (any case) declines; a
  closed input (end of input, no one to answer) declines, as does anything else.

  WHAT THIS FILE COVERS, AND WHAT IT DELIBERATELY DOES NOT. A first-time init
  on a NEW `.ctxloom` reaches the network only for the remotes it registers
  (ctxloom-default, and any `--remote`): its default profile only names the remote's
  bundles and its setup interview is built in. The fresh-project scenarios here run off a
  terminal, so no question is asked and no session launched: they prove what
  the scaffold leaves and what is registered. The questions themselves
  (the default remote's confirmation and the repository loop) are proved
  against the CLI's terminal port in setup-cli's unit tests, and over a
  stood-in terminal in j000200_setup.feature and the companion scenarios
  below, because a real pty is not in this harness. The other scenarios
  run against a project that ALREADY has a `.ctxloom` directory, which takes
  init's already-exists branch: no questions, no scaffold. That branch is not
  a lesser case — it is what every re-run of `init` does, and it is where the
  flags that were once silently ignored live. The setup session itself is launched with a terminal stood in, against
  a stub engine, in j000200_setup.feature — on a new project, where init's one
  built questions (where a session's outputs go, owner rulings 89, 106, and
  when conditional guidance loads, owner ruling of 2026-11-12) are
  answered before the interview.

  THE LIBRARY IS GIT-FREE (owner, 2026-11-18; DRAFT text under the
  standing ruling, replacing step 10's G1 paragraph). init asks nothing of
  git and runs none: it makes no repository, wherever it is run, and
  commits nothing. A directory in a work tree, or in none, is left as it
  is.

  INIT IS THE DAEMON'S (step 10c). Its questions are the daemon's preview:
  the CLI presents them at her terminal (an output folder to type, a word
  to choose, companions to confirm) and applies with her answers. The
  apply creates `.ctxloom` as ONE directory, built under its own staging
  and renamed in, so a killed init leaves no half project and its retry
  creates it whole; the checkout is named and its baseline recorded after
  it. Off a terminal nothing is asked, each question keeps its suggestion,
  and what only an answer would write is not written. The interview is a
  terminal run the daemon plans, as every `ctxloom run`.

  A `.ctxloom` that is there WITHOUT a config.yaml (ctxloom's own state is all
  it holds, as a command that failed before init leaves it) is no project:
  init finishes it, writing each file it lacks (config, remotes, the project
  bundle and its seed profile, the ignore rules) and leaving each it has.

  The interactive interview needs a terminal too. Off one, init resolves the
  engine and returns without launching anything, which is precisely what makes
  these scenarios hermetic. Before that it checks for the token every agent
  authenticates with: the re-run scenarios export a fixture one, and the rule
  below covers what happens without it.

  Rule: Re-running init on an existing project changes nothing it did not ask to

    A second `init` is bookkeeping, not a rebuild. It says the directory is
    already there and leaves the project's configuration exactly as it found
    it.

    # THE CONFIG IS ASSERTED BY ITS BYTES, not by the exit code and not by the
    # message. `schema_version: 9` (Go 8) is the fixture's own content (it tracks
    # config.CurrentConfigVersion — bump both together) and `engine:` is a key
    # only the scaffold writes — so the pair says "your config survived" AND
    # "no scaffold ran over it", which a file-exists check cannot distinguish.
    #
    # The lockfile is no network assertion any more (a first init pulls
    # nothing, owner rulings 110, 111, 117); it still says nothing was written
    # beside the config.
    @cast
    Scenario: A second init reports the directory and leaves the configuration alone
      # substitution: the stamp asserted is this port's, 9 (a companion is registered by name, with its state), where Go's is 8.
      Given an initialized ctxloom project
      And the file ".ctxloom/config.yaml" contains "schema_version: 9"
      And the environment variable "CLAUDE_CODE_OAUTH_TOKEN" is set to "acceptance-fixture-not-real"
      And a ctxloom daemon is serving for this home
      When Alice runs setup again on a project that already has it:
        """
        ctxloom init --format text
        """
      Then the command succeeds
      And the output contains "ctxloom directory already exists"
      And the output contains "kept as it is; init goes on"
      And the output does not contain "Seeded remote"
      And the file ".ctxloom/config.yaml" contains "schema_version: 9"
      And the file ".ctxloom/config.yaml" does not contain "engine:"
      And the file ".ctxloom/lock.yaml" does not exist

    # A REGRESSION WORTH ITS OWN SCENARIO. `--remote` and `--forge` used to be
    # read and then thrown away on this branch: the only consumer of them lived
    # inside the fresh-init arm, so `ctxloom init --remote <repo>` against an
    # existing `.ctxloom` printed "already exists", exited 0, and added zero
    # remotes. Nothing about that invocation looked like it had failed.
    #
    # Registering a remote records it in `.ctxloom/remotes.yaml` and tries a
    # clone, whose failure only warns (see cli/remote.feature), so this stays
    # offline; the registry file is the effect, and the listing is read back
    # because a write that landed in the wrong place would satisfy a
    # stdout-only assertion.
    Scenario: A personal remote named on the command line is registered, not discarded
      Given an initialized ctxloom project
      And the environment variable "CLAUDE_CODE_OAUTH_TOKEN" is set to "acceptance-fixture-not-real"
      When Alice adds her own content repository while re-running setup:
        """
        ctxloom init --bare --remote file:///tmp/acceptance-remote.git --forge git --format json
        """
      Then the command succeeds
      # DRAFT (owner ruling 2026-11-19, ruling 146): init answers ONE json
      # message, the remotes it registered in it; the prose is `--format text`.
      And the JSON output array "remotes" contains an object whose "remote_id" is "personal" and whose "registered" is "true"
      And the file ".ctxloom/remotes.yaml" contains "personal"
      And the file ".ctxloom/remotes.yaml" contains "acceptance-remote"
      When I run "ctxloom remote list"
      Then the command succeeds
      And the output contains "personal"

    # new: DRAFT (owner ruling 2026-11-19, ruling 146): the prose of the same
    # answer, in the text format.
    Scenario: In text, init says each remote it added
      Given an initialized ctxloom project
      And the environment variable "CLAUDE_CODE_OAUTH_TOKEN" is set to "acceptance-fixture-not-real"
      When Alice adds her own content repository while re-running setup:
        """
        ctxloom init --bare --remote file:///tmp/acceptance-remote.git --format text
        """
      Then the command succeeds
      And the output contains "Added remote"
      And the output contains "file:///tmp/acceptance-remote.git"
      And the output does not contain "registered"

  Rule: A first init registers ctxloom-default, and its default profile includes that remote's general bundles

    The scaffold seeds a default profile that names no bundle (owner ruling
    117); a first init registers ctxloom-default and makes that profile
    include its general bundles (conduct, code-quality, ai-coding-general),
    written whether or not the clone fetched them (owner ruling of
    2026-12-02, superseding 117 for init). A clone that failed says to run
    `ctxloom deps pull`. `--bare` leaves both out, and then a first init
    registers no remote, clones nothing, pulls nothing and writes nothing under
    `.ctxloom/cache`, and a run's plan resolves the seeded profile with
    nothing missing. The one bundle ctxloom ships, `ctxloom` under the
    read-only BUILT-IN origin `ctxloom/builtin`, holds its operational prompts
    (the setup interview and the distill prompt) and a delegation fragment:
    it is listed beside the project's own bundles, but no seeded profile
    includes it and no session is handed it; only init and distill use the
    prompts, and the interview attaches the fragment to the orchestrator
    profile it creates.

    Scenario: A first init registers ctxloom-default, and says no additional repositories were asked for
      # new: owner ruling of 2026-12-02.
      Given an empty project directory
      And git cannot reach github
      And the environment variable "CLAUDE_CODE_OAUTH_TOKEN" is set to "acceptance-fixture-not-real"
      When Alice sets ctxloom up on a project, off a terminal:
        """
        ctxloom init --runtime host --format text
        """
      Then the command succeeds
      And the file ".ctxloom/remotes.yaml" contains "ctxloom-default"
      And the file ".ctxloom/remotes.yaml" contains "github.com/ctxloom/ctxloom-default"
      And the output contains "No additional repositories were asked for"

    Scenario: The one json message of a first init off a terminal carries the default remote and the not-asked note
      # new: owner ruling of 2026-12-02.
      Given an empty project directory
      And git cannot reach github
      And the environment variable "CLAUDE_CODE_OAUTH_TOKEN" is set to "acceptance-fixture-not-real"
      When Alice sets ctxloom up on a project, off a terminal:
        """
        ctxloom init --runtime host --format json
        """
      Then the command succeeds
      And the JSON output array "remotes" contains an object whose "remote_id" is "ctxloom-default" and whose "registered" is "true"
      And the output contains "additional_remotes_note"

    Scenario: A first init makes the default profiles and agents, each agent with its runtime written
      # new: owner ruling of 2026-12-02.
      Given an empty project directory
      And git cannot reach github
      And the project holds a file "Cargo.toml"
      And the environment variable "CLAUDE_CODE_OAUTH_TOKEN" is set to "acceptance-fixture-not-real"
      When Alice sets ctxloom up on a project, off a terminal:
        """
        ctxloom init --runtime container-rootless --format text
        """
      Then the command succeeds
      And the output contains 'Created profile "orchestrator"'
      And the output contains 'Created profile "reviewer-rust"'
      And the output contains 'Created agent "developer"'
      And the output contains 'Created agent "reviewer-rust"'
      And the output contains "Agents run in: container-rootless"
      And the output contains "Default agent: orchestrator"
      When I run "ctxloom agent show developer --format text"
      Then the command succeeds
      And the output contains "container-rootless"

    Scenario: A first init off a terminal without a runtime makes profiles and no agents, and says so
      # new: owner ruling of 2026-12-02: a runtime is never an inherited default.
      Given an empty project directory
      And git cannot reach github
      And the environment variable "CLAUDE_CODE_OAUTH_TOKEN" is set to "acceptance-fixture-not-real"
      When Alice sets ctxloom up on a project, off a terminal:
        """
        ctxloom init --format text
        """
      Then the command succeeds
      And the output contains 'Created profile "working"'
      And the output contains "No agents were created: no runtime was chosen"
      And the output does not contain "Created agent"

    Scenario: Re-running init does not register ctxloom-default a second time
      # new: owner ruling of 2026-12-02.
      Given an empty project directory
      And git cannot reach github
      And the environment variable "CLAUDE_CODE_OAUTH_TOKEN" is set to "acceptance-fixture-not-real"
      When I run "ctxloom init --runtime host --format text"
      And I run "ctxloom init --runtime host --format text"
      Then the command succeeds
      And the output contains "ctxloom directory already exists"
      And the output does not contain "Added remote"
      When I run "ctxloom remote list"
      Then the command succeeds
      And the output contains "ctxloom-default"

    @cast
    Scenario: A first init with --bare registers no remote
      # new: owner ruling of 2026-12-02.
      Given an empty project directory
      And the environment variable "CLAUDE_CODE_OAUTH_TOKEN" is set to "acceptance-fixture-not-real"
      And a ctxloom daemon is serving for this home
      When Alice sets ctxloom up on a project, off a terminal:
        """
        ctxloom init --bare --format text
        """
      Then the command succeeds
      And the file ".ctxloom/remotes.yaml" does not contain "ctxloom-default"
      And the output contains "No additional repositories were asked for"

    Scenario: A first init includes the general bundles of ctxloom-default in the default profile, even when its clone failed
      # new: owner ruling of 2026-12-02.
      Given an empty project directory
      And git cannot reach github
      And the environment variable "CLAUDE_CODE_OAUTH_TOKEN" is set to "acceptance-fixture-not-real"
      When Alice sets ctxloom up on a project, off a terminal:
        """
        ctxloom init --runtime host --format text
        """
      Then the command succeeds
      And the output contains 'Profile "default" includes the general bundles of ctxloom-default'
      And the output contains "ctxloom deps pull"
      And the file ".ctxloom/content/bundles/v2/project/profiles/default.yaml" contains "ctxloom-default/conduct"
      And the file ".ctxloom/content/bundles/v2/project/profiles/default.yaml" contains "ctxloom-default/code-quality"
      And the file ".ctxloom/content/bundles/v2/project/profiles/default.yaml" contains "ctxloom-default/ai-coding-general"

    Scenario: A run on a project whose default bundles were never fetched says what to do
      # new: the default profile names ctxloom-default's bundles, whose clone failed.
      Given an empty project directory
      And git cannot reach github
      And the environment variable "CLAUDE_CODE_OAUTH_TOKEN" is set to "acceptance-fixture-not-real"
      When Alice sets ctxloom up on a project, off a terminal:
        """
        ctxloom init --runtime host --format text
        """
      Then the command succeeds
      When I run "ctxloom run --dry-run --format text hello"
      Then the command fails
      And the output contains "deps pull"

    Scenario: A first init with --bare leaves the default profile bare, and ctxloom's own prompts built in
      # new: owner rulings 110, 111, 117, with the default remote left out.
      Given an empty project directory
      And the environment variable "CLAUDE_CODE_OAUTH_TOKEN" is set to "acceptance-fixture-not-real"
      When Alice sets ctxloom up on a project, off a terminal:
        """
        ctxloom init --bare
        """
      Then the command succeeds
      And the output does not contain "Pulled"
      And the file ".ctxloom/remotes.yaml" does not contain "ctxloom-default"
      And the file ".ctxloom/content/bundles/v2/project/profiles/default.yaml" exists
      And the file ".ctxloom/content/bundles/v2/project/profiles/default.yaml" does not contain "parents:"
      And the file ".ctxloom/content/bundles/v2/project/profiles/default.yaml" does not contain "ai-developer"
      And the file ".ctxloom/cache" does not exist
      And the file ".ctxloom/lock.yaml" does not exist
      When I run "ctxloom bundle list --format text"
      Then the command succeeds
      And the output contains "ctxloom (v1.0.0) [built-in]"
      And the output does not contain "ai-developer"
      And the output does not contain "testing (v1.0.0)"
      When I run "ctxloom run --dry-run --format json hello"
      Then the command succeeds
      And the output does not contain "not installed"
      And the output does not contain "ctxloom+local:ctxloom"
      And the file ".ctxloom/cache" does not exist
      When I run "ctxloom profile list --format text"
      Then the command succeeds
      And the output does not contain "[built-in]"

    # Read-only, and the refusal says how to change it: a project bundle of
    # its name overrides it whole in the catalog, and an export is how to make
    # one from it.
    Scenario: The built-in bundle refuses a write, and a project bundle of its name overrides it
      # new: owner rulings 110, 111, 117.
      Given an initialized ctxloom project
      When Alice adds a fragment to the bundle ctxloom ships:
        """
        ctxloom bundle fragment create ctxloom house-rules
        """
      Then the command fails
      And the output contains "bundle \"ctxloom\" is built into ctxloom (ctxloom/builtin) and is read-only"
      And the output contains "copy it into the project and change that copy: ctxloom bundle export ctxloom --to "
      And the file ".ctxloom/content/bundles/v2/ctxloom" does not exist
      When I run "ctxloom bundle export ctxloom --to .ctxloom/content/bundles/v2"
      Then the command succeeds
      And the file ".ctxloom/content/bundles/v2/ctxloom/prompts/setup-interview.md" exists
      And the file ".ctxloom/content/bundles/v2/ctxloom/prompts/distill.md" exists
      When I run "ctxloom bundle fragment create ctxloom house-rules"
      Then the command succeeds
      And the file ".ctxloom/content/bundles/v2/ctxloom/fragments/house-rules.md" exists
      When I run "ctxloom bundle list --format text"
      Then the command succeeds
      And the output does not contain "[built-in"

  Rule: Init asks nothing of git and runs none

    Scenario: A first init outside git makes no repository
      # new: DRAFT (owner, 2026-11-18, the library is git-free): replaces step 10 G1's "A first init outside git runs git init, says so, and commits nothing".
      Given an empty project directory
      And the environment variable "CLAUDE_CODE_OAUTH_TOKEN" is set to "acceptance-fixture-not-real"
      When I run "ctxloom init --bare"
      Then the command succeeds
      And the output does not contain "git repository"
      And the file ".git" does not exist
      And the file ".ctxloom/config.yaml" exists

    Scenario: A first init inside a git repository runs no git init
      # new: step 10, G1; a work tree is enough.
      Given an empty project directory in a subdirectory of a git repository
      And the environment variable "CLAUDE_CODE_OAUTH_TOKEN" is set to "acceptance-fixture-not-real"
      When I run "ctxloom init --bare"
      Then the command succeeds
      And the output does not contain "made this directory a git repository"
      And the file ".git" does not exist
      And the file ".ctxloom/config.yaml" exists

    Scenario: Re-running init on a project outside git leaves it as it is
      # new: DRAFT (owner, 2026-11-18, the library is git-free): replaces step 10 G1's "Re-running init on a project outside git makes it a repository, and leaves its configuration alone".
      Given an initialized ctxloom project outside git
      And the environment variable "CLAUDE_CODE_OAUTH_TOKEN" is set to "acceptance-fixture-not-real"
      When I run "ctxloom init --bare --format text"
      Then the command succeeds
      And the output contains "ctxloom directory already exists"
      And the file ".git" does not exist
      And the file ".ctxloom/config.yaml" contains "schema_version: 9"
      And the file ".ctxloom/config.yaml" does not contain "engine:"

    Scenario: With no git on the PATH, init still creates the project
      # new: DRAFT (owner, 2026-11-18, the library is git-free): replaces step 10 G11's "With no git on the PATH, init fails before it scaffolds anything".
      Given an empty project directory
      And git is not on the PATH
      When I run "ctxloom init --bare"
      Then the command succeeds
      And the file ".ctxloom/config.yaml" exists

  Rule: Init is the daemon's: its preview carries the questions, and its apply creates the project whole

    Scenario: Init creates .ctxloom as one directory, and that is its checkout's first record
      # new: step 10 U6, the apply is one CreateDirectory, then the checkout and its baseline.
      Given an empty project directory that is a git repository
      And the environment variable "CLAUDE_CODE_OAUTH_TOKEN" is set to "acceptance-fixture-not-real"
      When I run "ctxloom init --bare"
      And I run "ctxloom test library-events --format json"
      Then the command succeeds
      And the output reports "events[0].type" as "ChangeIntended"
      And the output reports "events[0].verb" as "init"
      And the output reports "events[0].steps" having "1" entries
      And the output reports "events[0].steps[0].kind" as "create"
      And the output reports "events[1].type" as "StepApplied"
      And the output reports "events[2].baseline" as "true"
      And nothing is left under ".ctxloom/state/staging"

    Scenario: An init killed in the middle of its scaffold leaves no half project, and its retry creates it whole
      # new: step 10 U6 and U8; a killed init converges on its one retry.
      Given an empty project directory that is a git repository
      And the environment variable "CLAUDE_CODE_OAUTH_TOKEN" is set to "acceptance-fixture-not-real"
      And the daemon will be killed outright after the write is staged, before it is renamed in
      When I run "ctxloom init --bare"
      Then the command succeeds
      And the command started a new daemon and sent the write once more, under the same id
      And the file ".ctxloom/config.yaml" exists
      And the file ".ctxloom/remotes.yaml" contains "schema_version: 2"
      And the file ".ctxloom/content/bundles/v2/project/profiles/default.yaml" exists
      And nothing is left under ".ctxloom/state/staging"

    Scenario: At her terminal, init asks nothing about git, and makes no repository
      # new: DRAFT (owner, 2026-11-18, the library is git-free): replaces step 10 U6's "At her terminal, init's preview says it will make the directory a repository, and asks nothing about it".
      Given an empty project directory
      And claude-code is the only engine installed, and nothing reaches the network
      When Alice runs init at a terminal, taking every recommendation:
        """
        ctxloom init --bare
        """
      Then init asked her nothing about git
      And the file ".git" does not exist
      And the file ".ctxloom/config.yaml" contains "dir: ctxloom/"

    Scenario: Off a terminal, init asks nothing and writes none of what only an answer would
      # new: step 10 U6, a question off a terminal keeps its suggestion and is not an error.
      Given an empty project directory that is a git repository
      And the environment variable "CLAUDE_CODE_OAUTH_TOKEN" is set to "acceptance-fixture-not-real"
      When I run "ctxloom init --bare --format json"
      Then the command succeeds
      And the file ".ctxloom/config.yaml" does not contain "output:"
      And the file ".ctxloom/config.yaml" does not contain "premised"

    Scenario: An init that cannot start a daemon creates nothing, and runs no git init
      # new: step 10 U6 and D9: init always reaches or starts the daemon; no in-process scaffold.
      Given an empty project directory
      And no ctxloom daemon can be started for this home
      When I run "ctxloom init --bare"
      Then the command exits with code 32
      And the output contains "no ctxloom daemon could be started"
      And the file ".ctxloom" does not exist
      And the file ".git" does not exist

  Rule: Init never takes the agent token; without one it says how to create and export it, and carries on

    Every agent ctxloom launches authenticates with a long-lived token the
    human creates with the engine's own flow (claude: `claude setup-token`)
    and exports. ctxloom instructs; it never captures or stores the token.
    With none exported, init says so as a NOTICE and goes on: a `fix:` line in
    text, a notice in json, naming the steps in the engine's own wording, the
    one `ctxloom doctor` and `ctxloom run` show. It never blocks, never asks for
    the token and never fails: init exits 0, off a terminal and on one, and
    the config is written whatever the token. Nobody is prompted off a
    terminal. (Owner ruling 2026-11-08, credentials: init guides her toward
    the token; the run is what refuses without one.)

    Scenario: Off a terminal with no token exported, init names how to create and export it and exits 0
      # substitution: Go exits 1 here; the owner's credentials ruling (2026-11-08) makes it a notice and exit 0.
      Given an initialized ctxloom project
      And the environment variable "CLAUDE_CODE_OAUTH_TOKEN" is set to ""
      When Alice re-runs setup with no agent token exported:
        """
        ctxloom init --bare
        """
      Then the command succeeds
      And the output contains "claude setup-token"
      And the output contains "export CLAUDE_CODE_OAUTH_TOKEN"
      And the output contains "or store it in your secret manager"
      And the file ".ctxloom/config.yaml" exists

    # A credentials file serves the human's own primary session alone, so an
    # engine her agents use whose source is a file and no variable can
    # authenticate none of her child agents: init warns, in the words a
    # child's run of it is refused with, naming the variables to put in the
    # source and export, and carries on.
    Scenario: Init warns when the agents' engine authenticates with a file alone
      # new: owner ruling 64 (2026-11-10).
      Given an initialized ctxloom project
      And the environment variable "CLAUDE_CODE_OAUTH_TOKEN" is set to ""
      And the home already has the file ".ctxloom/library/config.yaml":
        """
        schema_version: 9
        engines:
          claude-code:
            auth:
              file: ~/.claude/.credentials.json
        """
      When I run "ctxloom init --bare"
      Then the command succeeds
      And the output contains "engines.claude-code.auth names only a file"
      And the output contains "CLAUDE_CODE_OAUTH_TOKEN, ANTHROPIC_API_KEY"
      And the output contains "name one of those variables in engines.claude-code.auth.<type>.env and export it"

  Rule: A mistyped subcommand must not be mistaken for a bare init

    `init` is RUNNABLE as well as a namespace, and that combination made it the
    most destructive instance of the silent-namespace defect in the whole CLI.
    `ctxloom init prmopt` did not print help: it took the bare-init path,
    scaffolded `.ctxloom`, seeded remotes and cloned them, then exited 0 having
    ignored the argument entirely. Someone who mistyped one letter got a
    project set up around them and no indication that was not what they asked
    for.

    # The absence assertions are the point, so the same fixture proves it CAN
    # produce those files: `init --bare` scaffolds them right after, on the
    # identical empty directory. Without that, "no config.yaml" would be
    # equally consistent with the guard working and with the fixture never
    # being able to make one.
    Scenario: A mistyped subcommand fails and scaffolds nothing
      Given an empty project directory
      When Alice mistypes the one subcommand init has:
        """
        ctxloom init prmopt
        """
      Then the command fails
      And the output contains "unknown command"
      And the output contains "prmopt"
      And the file ".ctxloom/config.yaml" does not exist
      And the file ".ctxloom/remotes.yaml" does not exist
      And the file ".git" does not exist
      When I run "ctxloom init --bare"
      Then the command succeeds
      And the file ".ctxloom/config.yaml" exists
      And the file ".ctxloom/remotes.yaml" exists

  Rule: init is the one setup verb: the engine, a dry run, the pull of a re-run

    `init` records the engine of a new project's default agent (`--engine`),
    says what it would do and writes nothing (`--dry-run`), and, run again in a
    project that is there, gives its private state its ignore rules and ends
    with the pull of the dependencies the project declares (`--no-pull` skips
    it). `manage install`, `config create` and `manage gitignore install` are
    gone: each was a part of this.

    Scenario: --engine records the engine the new project's default agent runs on
      # new: the one setup verb (owner rulings 2026-12-03, the review's F2).
      Given an empty project directory
      When I run "ctxloom init --bare --engine mock"
      Then the command succeeds
      And the file ".ctxloom/config.yaml" contains "use: mock"

    Scenario: --engine over a project that is there is refused, and nothing changes
      Given an initialized ctxloom project
      When I run "ctxloom init --bare --engine mock"
      Then the command fails
      And the output contains "cannot be applied"
      And the file ".ctxloom/config.yaml" does not contain "use: mock"

    Scenario: --dry-run says what init would create and writes nothing
      Given an empty project directory
      When I run "ctxloom --format text init --dry-run --engine mock"
      Then the command succeeds
      And the output contains "init would:"
      And the output contains "scaffold .ctxloom"
      And the output contains "(engine: mock)"
      And the file ".ctxloom/config.yaml" does not exist

    Scenario: A misspelled engine is refused by name, and nothing is scaffolded
      Given an empty project directory
      When I run "ctxloom init --bare --engine totally-bogus-engine"
      Then the command fails
      And the output contains "unknown engine"
      And the output contains "totally-bogus-engine"
      And the file ".ctxloom/config.yaml" does not exist

    Scenario: A re-run of init gives the project's private state its ignore rules
      Given an initialized ctxloom project
      And the project already has the file ".ctxloom/.gitignore":
        """
        # an older ctxloom's
        /cache
        """
      When I run "ctxloom --format text init --bare"
      Then the command succeeds
      And the output contains "updated"
      And the file ".ctxloom/.gitignore" contains "/state"

    Scenario: A re-run of init with --no-pull says the dependencies were not pulled
      Given an initialized ctxloom project
      When I run "ctxloom --format text init --bare --no-pull"
      Then the command succeeds
      And the output contains "Dependencies were not pulled (--no-pull)"

  Rule: Init finishes a .ctxloom that holds ctxloom's own state and no config, and keeps what is there

    # A `.ctxloom` with a project id and a checkout name but no config.yaml is
    # no project yet: nothing in it says what the project is. Init is the
    # command that makes it one, and what it finds there is the project's.
    Scenario: Init writes the config, remotes and project content a half-made .ctxloom lacks
      Given an empty project directory that is a git repository
      And the project already has the file ".ctxloom/project":
        """
        deflected-sultry-viability
        """
      And the project already has the file ".ctxloom/state/checkout":
        """
        quiet-brisk-harbor
        """
      When I run "ctxloom init --bare --format text"
      Then the command succeeds
      And the output does not contain "already exists"
      And the file ".ctxloom/config.yaml" exists
      And the file ".ctxloom/remotes.yaml" exists
      And the file ".ctxloom/content/bundles/v2/project/bundle.yaml" exists
      And the file ".ctxloom/content/bundles/v2/project/profiles/default.yaml" exists
      And the file ".ctxloom/state/checkout" contains "quiet-brisk-harbor"

    Scenario: Finishing a half-made .ctxloom leaves a remotes registry and a profile that were there as they were
      Given an empty project directory that is a git repository
      And the project already has the file ".ctxloom/state/checkout":
        """
        quiet-brisk-harbor
        """
      And the project already has the file ".ctxloom/remotes.yaml":
        """
        schema_version: 2
        remotes:
          mine:
            url: https://example.invalid/mine
        """
      And the project already has the file ".ctxloom/content/bundles/v2/project/profiles/default.yaml":
        """
        description: hers
        """
      When I run "ctxloom init --bare --format text"
      Then the command succeeds
      And the file ".ctxloom/config.yaml" exists
      And the file ".ctxloom/remotes.yaml" contains "https://example.invalid/mine"
      And the file ".ctxloom/content/bundles/v2/project/profiles/default.yaml" contains "description: hers"

    # `CTXLOOM_ROOT` names the project's directory in these scenarios, as an
    # engine session does: a root with no `.ctxloom` is a project to be made
    # by init, so a read there registers none and writes nothing.
    Scenario: A read of the profiles in a root with no .ctxloom leaves none behind
      Given an empty project directory that is a git repository
      When I run "ctxloom profile list --format json"
      Then the command succeeds
      And the file ".ctxloom" does not exist

  Rule: The interview body is available on its own, for a shell or a script

    `init prompt` emits the same five-phase setup body `ctxloom init` hands the
    engine at bootstrap and `/ctxloom-init` loads in any ordinary session. It
    is a re-entry pointer, not a second copy: one body, the built-in bundle's
    `ctxloom#prompts/setup-interview` (owner ruling 117), reachable three
    ways, so they can never drift. Skipped the interview, or want to reconfigure? It
    is how you get back into it without re-running setup.

    # PHASE HEADINGS, NOT A WORD. Asserting a single token like "SCAN" is
    # satisfied by any fragment of the body that happens to survive a truncated
    # or partially-composed emit — and this command's failure mode is emitting
    # a prompt that is real but incomplete. Naming headings from opposite ends
    # of the body is what says the whole thing arrived.
    Scenario: Init prompt emits the whole setup interview body
      Given an initialized ctxloom project
      When Alice asks for the setup interview without launching one:
        """
        ctxloom init prompt
        """
      Then the command succeeds
      And the output contains "Step 1 — Open, orient, scan"
      And the output contains "Step 2 — Companions"
      And the output contains "Step 4 — Models"
      And the output contains "Step 5 — Content, then close"

    # Owner ruling 128: init reads the interview THROUGH the catalog. A
    # project bundle named `ctxloom` overrides the built-in one whole, once
    # the user has trusted the project (cli/trust.feature: an untrusted one
    # is passed over for the built-in prompts, with a notice): what it holds
    # is what init opens with, and a setup interview it lacks is refused,
    # naming the prompt, never taken from the built-in bundle.
    Scenario: A project bundle named ctxloom replaces the interview init opens with
      # new: owner ruling 128, on a project the user trusts (step 8, D4).
      Given an initialized ctxloom project
      And I run "ctxloom project trust --yes"
      And the project already has the file ".ctxloom/content/bundles/v2/ctxloom/bundle.yaml":
        """
        schema_version: 4
        version: 9.9.9
        """
      And the project already has the file ".ctxloom/content/bundles/v2/ctxloom/prompts/setup-interview.md":
        """
        OUR-OWN-SETUP-INTERVIEW
        """
      When Alice asks for the setup interview her project holds:
        """
        ctxloom init prompt
        """
      Then the command succeeds
      And the output contains "OUR-OWN-SETUP-INTERVIEW"
      And the output does not contain "Step 1 — Open, orient, scan"

    Scenario: A project bundle named ctxloom without the interview is refused, naming it
      # new: owner ruling 128, on a project the user trusts (step 8, D4).
      Given an initialized ctxloom project
      And I run "ctxloom project trust --yes"
      And the project already has the file ".ctxloom/content/bundles/v2/ctxloom/bundle.yaml":
        """
        schema_version: 4
        version: 9.9.9
        """
      And the project already has the file ".ctxloom/content/bundles/v2/ctxloom/prompts/distill.md":
        """
        OUR-OWN-DISTILL-PROMPT
        """
      When Alice asks for the setup interview her project holds:
        """
        ctxloom init prompt
        """
      Then the command exits with code 48
      And the output contains "overrides ctxloom's built-in one whole, and has no prompt \"setup-interview\""
      And the output contains "add prompts/setup-interview.md to it, or rename that bundle to use ctxloom's own"
      And the output does not contain "Step 1 — Open, orient, scan"

    # One body: the built-in bundle's prompt is what `init prompt` prints.
    Scenario: The setup interview is the built-in bundle's prompt
      # new: owner ruling 117.
      Given an initialized ctxloom project
      When Alice reads the prompt ctxloom ships for it:
        """
        ctxloom bundle command show ctxloom#prompts/setup-interview
        """
      Then the command succeeds
      And the output contains "Step 1 — Open, orient, scan"
      And the output contains "Step 5 — Content, then close"
      # Distill is not built yet; its prompt resolves all the same.
      When I run "ctxloom bundle command show ctxloom#prompts/distill"
      Then the command succeeds
      And the output contains "You are a text compression assistant."

  Rule: A first init asks its questions at the terminal, and says what it chose for the rest

    Init's questions are the daemon's preview, asked by the CLI on the
    user's own terminal, before any engine is involved. Two things are not asked: init says, in one line,
    that a delegation commits uncommitted work (the parent's off-branch before
    a child's worktree is carved from it, reaching the parent's branch only
    once the child has started; the child's on its own branch when its run
    ends), and,
    in another, which permissions document the default agent's engine is
    given and where to change it (its block in the config,
    `agents.default.engines.<e>.permissions`, passed to the engine verbatim;
    owner rulings 133-139). The project it leaves has a default agent whose
    claude runs accept file edits without asking (ctxloom's default document,
    `{defaultMode: acceptEdits}`).

    Init asks where a session's outputs go (`output.dir`), suggesting
    `ctxloom/` in the project and saying it is not gitignored, so what a
    session leaves there can be committed; a bare Enter takes the suggestion.
    Then it asks whether conditional guidance (a fragment with a premise)
    loads only when it applies, which keeps the context smaller, or always,
    suggesting on-demand; a bare Enter takes the suggestion, and the answer
    is written as `config.premised`. Off a terminal neither is asked and
    nothing is written: the defaults stand. These two questions are BUILT
    (owner rulings 89, 106, and of 2026-11-12; j000200's terminal scenarios
    and setup-cli's and init-application's tests hold them), and so is the
    companion offer below (M4); the delegation and permissions lines are not.

    Init also offers to add companions, by name. It seeds the offer with the
    companions it knows of whose programs are on her machine, each one she
    can decline (a bare Enter accepts), and she can name others. The
    companions it knows of are the three ctxloom ships, and local-pins when
    the project is a Rust project (a `Cargo.toml` at its root). Each accepted
    or named program is checked and registered in her home (`~/.ctxloom`),
    exactly as `companion add` would; a name whose program is not on her
    machine is refused, saying so, and the others are still added.

    For each companion it knows of whose program is not on her machine, init
    says so in one line: what the companion is and how to install it, after
    one line saying these are optional. Nothing is said when every companion
    it knows of is installed.

    # Hermetic: a stub `claude` makes claude-code the only installed engine
    # (so init announces it rather than asking), the https clone of the seeded
    # remote is refused, and --skip-launch stops before the auth probe and
    # the setup session. The stub records any execution, which is how "no
    # engine ran" is proven rather than assumed.
    @pending
    Scenario: A first init writes the answers given at the terminal
      Given an empty project directory
      And claude-code is the only engine installed, and nothing reaches the network
      When Alice answers init's questions at a terminal, taking every recommendation
      Then init told her which engine it chose, "Using claude-code (only available engine)"
      And no engine ran during the interview
      And the file ".ctxloom/config.yaml" contains "type: claude-code"
      And the default agent's claude permissions are '{"defaultMode": "acceptEdits"}'
      And init's terminal output says "Delegation commits: before a delegated agent's worktree is carved"
      And init's terminal output says "agents.default.engines.claude-code.permissions"

    Scenario: A first init adds the companions she names, and refuses one she does not have
      # new: init offers to add companions by name.
      # changed: step 10, G1: the directory is already a repository, so "nothing outside .ctxloom" still holds.
      Given an empty project directory that is a git repository
      And claude-code is the only engine installed, and nothing reaches the network
      And the "ltk" program is on Alice's machine
      And the "reprise" program is not on Alice's machine
      When Alice runs "ctxloom init --bare" at a terminal, answering:
        | question                | answer      |
        | Add companions by name? | ltk reprise |
      Then init told her it added the companion "ltk"
      And init told her it could not add "reprise" because its program is not on her machine
      And the companion "ltk" is registered in her home
      And the companion "reprise" is not registered
      And nothing in her project outside .ctxloom was written

    Scenario: A first init offers the shipped companions she has, and adds only those she accepts
      # new: init seeds its companion offer with ctxloom's shipped companions.
      Given an empty project directory
      And claude-code is the only engine installed, and nothing reaches the network
      And the shipped companions "ltk" and "reprise" are on Alice's machine
      When Alice runs "ctxloom init --bare" at a terminal, answering:
        | question                   | answer |
        | Add the ltk companion?     | yes    |
        | Add the reprise companion? | no     |
      Then init offered her the companions "ltk" and "reprise"
      And the companion "ltk" is registered in her home
      And the companion "reprise" is not registered

    Scenario: A shipped companion whose program she does not have is not offered
      # new: init offers only the shipped companions on her machine.
      Given an empty project directory
      And claude-code is the only engine installed, and nothing reaches the network
      And the shipped companion "ltk" is on Alice's machine
      And the shipped companion "reprise" is not on Alice's machine
      When Alice runs init at a terminal, taking every recommendation:
        """
        ctxloom init --bare
        """
      Then init offered her the companion "ltk"
      And init did not offer her the companion "reprise"

    Scenario: A Rust project is offered local-pins when its program is installed, and it is accepted by default
      # new: init offers local-pins to a Rust project.
      Given an empty project directory
      And claude-code is the only engine installed, and nothing reaches the network
      And the project is a Rust project
      And the "local-pins" program is on Alice's machine
      When Alice runs init at a terminal, taking every recommendation:
        """
        ctxloom init --bare
        """
      Then init offered her the companion "local-pins"
      And the companion "local-pins" is registered in her home
      And init did not tell her how to install the companion "local-pins"

    Scenario: A Rust project without local-pins is told how to install it, and is not offered it
      # new: init hints at a companion it knows of whose program is missing.
      Given an empty project directory
      And claude-code is the only engine installed, and nothing reaches the network
      And the project is a Rust project
      And the "local-pins" program is not on Alice's machine
      When Alice runs init at a terminal, taking every recommendation:
        """
        ctxloom init --bare
        """
      Then init did not offer her the companion "local-pins"
      And init told her how to install the companion "local-pins"

    Scenario: A project that is not Rust is neither offered local-pins nor told of it
      # new: local-pins is known only to a Rust project.
      Given an empty project directory
      And claude-code is the only engine installed, and nothing reaches the network
      And the "local-pins" program is on Alice's machine
      When Alice runs init at a terminal, taking every recommendation:
        """
        ctxloom init --bare
        """
      Then init did not offer her the companion "local-pins"
      And init did not tell her how to install the companion "local-pins"

    Scenario: A project that is not Rust and lacks local-pins is not told of it either
      Given an empty project directory
      And claude-code is the only engine installed, and nothing reaches the network
      And the "local-pins" program is not on Alice's machine
      When Alice runs init at a terminal, taking every recommendation:
        """
        ctxloom init --bare
        """
      Then init did not tell her how to install the companion "local-pins"

    Scenario Outline: A shipped companion whose program is not installed is told how to install
      # new: init hints at each companion it knows of whose program is missing.
      Given an empty project directory
      And claude-code is the only engine installed, and nothing reaches the network
      And the shipped companion "<companion>" is not on Alice's machine
      When Alice runs init at a terminal, taking every recommendation:
        """
        ctxloom init --bare
        """
      Then init told her how to install the companion "<companion>"
      And init led those hints in once, saying the companions are optional

      Examples:
        | companion |
        | ltk       |
        | taskloom  |
        | reprise   |

    Scenario: With every companion it knows of installed, init hints at nothing
      Given an empty project directory
      And claude-code is the only engine installed, and nothing reaches the network
      And the project is a Rust project
      And the shipped companions "ltk" and "taskloom" are on Alice's machine
      And the shipped companion "reprise" is on Alice's machine
      And the "local-pins" program is on Alice's machine
      When Alice runs init at a terminal, taking every recommendation:
        """
        ctxloom init --bare
        """
      Then init did not say any companion is optional
      And init did not tell her how to install the companion "ltk"
      And init did not tell her how to install the companion "taskloom"
      And init did not tell her how to install the companion "reprise"
      And init did not tell her how to install the companion "local-pins"
