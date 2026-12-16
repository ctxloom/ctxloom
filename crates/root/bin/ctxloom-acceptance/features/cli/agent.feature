# world: surfaces
# Ported from cli/agent.feature (rev f36e8dfb2)
# Ported from journeys/j002000_engine_switch.feature (rev f36e8dfb2) (the last Rule)
# NOT ported: nothing; no scenario remains @pending.
# OD-40 (aip/configuration, 2026-11-13): the JSON steps read the AIP resources (library.proto's
#   `ListAgentsResponse`, `Agent` and the write responses, design §5.6): a list is
#   `{agents: [...]}` (an empty one prints nothing at `agents`), an agent is named
#   `projects/{project}/agents/<agent>` (selected by suffix, `[name$=...]`), `show` is the resource
#   itself (no `definition` level), a write answers the agent under `agent` with `applied` and
#   `apply_command`, and an env key says `variable` (AIP-122 reserves `name`).
# Design §2 (B2's references): an agent's `engine` and `profiles`, and `resolved.engine`, are
#   resource names (`projects/{project}/engines/<e>`, a profile's name under its bundle); so
#   are the dry run's `Run`'s agent, engine and profiles, which asks the daemon for them (owner
#   ruling 2026-11-14: "dry run *absolutely* calls (and spawns, if necessary) a daemon").
@doc
Feature: agent — the bindings that decide what runs, on what context, and where

  Covers: `ctxloom agent list`, `agent show`, `agent create`, `agent edit`,
  `agent default`, `agent remove`, and the bare `ctxloom agent` form.

  An agent is a NAME for a decision you would otherwise retype: which
  engine, which composed profiles, and — the axis that makes it more than a
  shortcut — which RUNTIME that engine process executes in: host, container-rootless
  or container-rootful.
  `ctxloom run --agent dev` is then one word instead of four flags, and every
  colleague who runs it gets the same four.

  Agents are LOCAL and stay local. They live under the `agents:` key of
  .ctxloom/config.yaml — the one source — and are never
  shipped in a bundle or pulled from a remote: the engine you pay for and the
  runtime you are willing to execute in are yours to choose, and a publisher
  who could choose them for you would be choosing what runs on your machine.

  WHAT A BINDING IS NOT is the other half of the definition. It carries no
  workspace choice — worktree vs. shared directory is a SESSION trait picked at
  invocation (`run --workspace`), because the same agent is run both ways on the
  same day. And a binding is not a session: nothing here starts anything.

  The engine labels these bindings name are the other noun — see cli/engine.feature.

  This is the comprehensive per-noun spec: what the noun DOES, leaf by leaf,
  hermetically against a seeded project.

  Rule: A binding is written down, and read back whole

    Every axis an invocation names is stored, and the listing reads all of them
    back. Asserting only that the name reappears would pass against a writer
    that recorded the name and dropped the engine, the profiles and the
    runtime — which is a binding that binds nothing, reported as success.

    # Emptiness is the one claim the value-addressing steps cannot make, so it
    # is asserted positively: the payload IS empty, and the renderer says so in
    # its own words. Both sentences the text arm owes the reader are kept, each
    # on its own line, because they answer different questions — that there are
    # none, and where you would write one.
    Scenario Outline: A project with no bindings says so, and says where to define one
      Given an initialized ctxloom project
      When Alice asks what agents this project defines:
        """
        ctxloom agent list <flags>
        """
      Then the command succeeds
      And the output reports "agents" as empty, saying "No agents defined"
      And the output reports "agents" as empty, saying "'agents:' in .ctxloom/config.yaml"

      @json-default
      Examples: no --format at all takes the derived default off a terminal; an explicit one wins in both directions
        | flags         |
        |               |
        | --format json |
        | --format text |

    # The "Created agent" line is composed by the renderer from the request, so
    # it has no field of its own. The structured rows pin the ENTRY the write
    # returned instead — which is the same claim made against the thing that
    # was actually stored, rather than against the echo.
    Scenario Outline: Creating a binding records every axis, and the listing reads each one back
      # changed: step 11 (draft), owner ruling 2026-11-17: text prints a reference as its short library reference (project#profiles/dev, demo), json its resource name
      Given an initialized ctxloom project
      And a profile "dev" exists
      When Alice binds an engine and a runtime to a profile:
        """
        ctxloom agent create developer --engine claude-code --profile dev --runtime container-rootless <flags>
        """
      Then the command succeeds
      And the output reports "agent.name" containing "<the binding written>"
      # The EFFECT, not the echo: the confirmation above is printed from the
      # request, so it is true of a writer that saved nothing.
      And the file ".ctxloom/config.yaml" contains "developer"
      When I run "ctxloom agent list <flags>"
      Then the command succeeds
      And the output reports "agents[name$=/agents/developer].engine" as "<the engine>"
      And the output reports "agents[name$=/agents/developer].profiles" containing "<the profile>"
      And the output reports "agents[name$=/agents/developer].runtime" as "<the runtime>"

      @json-default
      Examples: no --format at all takes the derived default off a terminal; an explicit one wins in both directions
        | flags         | the binding written | the engine                            | the profile                                     | the runtime                 |
        |               | developer           | projects/{project}/engines/claude-code | projects/{project}/bundles/project/profiles/dev | container-rootless          |
        | --format json | developer           | projects/{project}/engines/claude-code | projects/{project}/bundles/project/profiles/dev | container-rootless          |
        | --format text | Created agent       | engine: claude-code                   | profiles: project#profiles/dev                  | runtime: container-rootless |

    # The bare noun answers the question somebody typing it has, rather than
    # teaching them what they could have typed instead. The help-banner check
    # needs no row of its own: cobra's usage block is prose in every encoding,
    # so its absence is the same assertion whichever one is resolved.
    Scenario Outline: Bare agent lists the bindings
      Given an initialized ctxloom project
      And a profile "dev" exists
      And I run "ctxloom agent create developer --profile dev"
      When I run "ctxloom agent <flags>"
      Then the command succeeds
      And the output reports "agents[name$=/agents/developer].name" as "<the binding listed>"
      And the output does not contain "Available Commands:"

      @json-default
      Examples: no --format at all takes the derived default off a terminal; an explicit one wins in both directions
        | flags         | the binding listed                   |
        |               | projects/{project}/agents/developer  |
        | --format json | projects/{project}/agents/developer  |
        | --format text | developer                            |

    # `show` answers two questions a listing cannot: what the definition
    # DECLARES, and what that declaration actually RESOLVES to. Both halves are
    # asserted, because a binding whose engine resolves to nothing still lists
    # perfectly.
    # "Composed fragments: N" is a length the renderer computes; the payload
    # carries the fragments themselves and no count. The structured rows name
    # a fragment that must actually be in the composition, which is the
    # stronger claim — a resolution that composed the wrong things reports a
    # perfectly good number.
    Scenario Outline: Showing one binding reports what was declared and what it resolves to
      Given an initialized ctxloom project
      And a profile "dev" exists
      And I run "ctxloom agent create developer --engine claude-code --profile dev --runtime container-rootless"
      When Alice inspects one binding:
        """
        ctxloom agent show developer <flags>
        """
      Then the command succeeds
      And the output reports "agent.name" as "<the binding named>"
      And the output reports "agent.engine" as "<the engine declared>"
      And the output reports "agent.runtime" as "<the runtime declared>"
      And the output reports "agent.profiles" containing "<the profile declared>"
      And the output reports "agent.resolved.engine" as "<what the engine resolves to>"
      And the output reports "agent.resolved.fragments" containing "<what the profiles compose>"

      @json-default
      Examples: no --format at all takes the derived default off a terminal; an explicit one wins in both directions
        | flags         | the binding named | the engine declared         | the runtime declared        | the profile declared | what the engine resolves to | what the profiles compose               |
        |               | projects/{project}/agents/developer | projects/{project}/engines/claude-code | container-rootless | projects/{project}/bundles/project/profiles/dev | projects/{project}/engines/claude-code | ctxloom+local:dev-base#fragments/example |
        | --format json | projects/{project}/agents/developer | projects/{project}/engines/claude-code | container-rootless | projects/{project}/bundles/project/profiles/dev | projects/{project}/engines/claude-code | ctxloom+local:dev-base#fragments/example |
        | --format text | Agent: developer  | Engine (declared): claude-code | Runtime: container-rootless | dev                  | Resolved engine:               | Composed fragments:                     |

    # Reporting nothing for a name nobody defined would be a listing of one,
    # not an answer: "this agent has no axes set" and "this agent does not
    # exist" are different facts about the project.
    Scenario: Showing a binding nobody defined fails, naming what was asked for
      Given an initialized ctxloom project
      When I run "ctxloom agent show nosuchagent"
      Then the command fails
      And the output contains "nosuchagent"

  Rule: create and edit are NOT an upsert — each refuses the case the other owns

    `create` refuses a name that already names an agent; `edit` refuses a name
    no agent has. The upsert `agent set` they replaced silently minted a new
    agent on a typo'd name, and silently overwrote a live one on a reused name.

    A request to make these an upsert again was REJECTED on 2026-08-08
    (taskloom vivacious-overlook). Recorded here because the request will
    recur — two verbs is real friction, and the reason to keep them is not
    obvious from the surface:

    create and edit already share ONE body (operations.SetAgent, which
    j002000_engine_switch.feature relies on for its --engine validation), so the
    refusals are the only thing that distinguishes the verbs. Making them upsert
    is DELETING TWO GUARDS from a shared function, not merging two
    implementations. And a binding carries engine, profiles, runtime and
    each engine's settings, so a silent overwrite loses whatever the invocation did not
    name — the exact loss the merge scenario below pins.

    If the friction needs answering, an explicit `--force` on create (or a
    separate upsert verb) gives idempotence without removing the guards.

    # The refusal is asserted on the SURVIVING BINDING, not just the exit code:
    # a `create` that refused loudly and overwrote anyway would pass an
    # exit-code-and-message scenario, and that is precisely the defect the
    # guard exists to stop.
    # Only the SURVIVING BINDING is tabled. A command that fails writes its
    # error to stderr and leaves stdout empty in every encoding, so the two
    # refusal-message assertions are prose whichever format is resolved — they
    # are not a rendering the table could vary.
    Scenario Outline: Create refuses an existing name, and leaves the live binding untouched
      Given an initialized ctxloom project
      And a profile "dev" exists
      And a profile "ops" exists
      And I run "ctxloom agent create developer --engine claude-code --profile dev"
      When Alice re-uses a name that is already bound:
        """
        ctxloom agent create developer --profile ops
        """
      Then the command fails
      And the output contains "already exists"
      And the output contains "ctxloom agent edit developer"
      When I run "ctxloom agent show developer <flags>"
      Then the command succeeds
      And the output reports "agent.profiles" containing "<the profile that survived>"
      And the output reports "agent.resolved.profiles" not containing "<the profile that did not survive>"

      @json-default
      Examples: no --format at all takes the derived default off a terminal; an explicit one wins in both directions
        | flags         | the profile that survived                       | the profile that did not survive |
        |               | projects/{project}/bundles/project/profiles/dev | ops                              |
        | --format json | projects/{project}/bundles/project/profiles/dev | ops                              |
        | --format text | dev                        | ops                               |

    # The other half: a typo'd `edit` must not quietly mint a brand-new agent.
    # The listing afterward is what proves nothing was created — the refusal
    # message alone is true of a command that refused AND wrote.
    Scenario Outline: Edit refuses a name no agent has, and creates nothing
      Given an initialized ctxloom project
      And a profile "dev" exists
      When Alice edits a name she has not defined:
        """
        ctxloom agent edit nosuchagent --profile dev
        """
      Then the command fails
      And the output contains "no agent named"
      And the output contains "ctxloom agent create nosuchagent"
      When I run "ctxloom agent list <flags>"
      Then the command succeeds
      And the output reports "agents" as empty, saying "No agents defined"

      @json-default
      Examples: no --format at all takes the derived default off a terminal; an explicit one wins in both directions
        | flags         |
        |               |
        | --format json |
        | --format text |

    # THE LOSS THIS SPLIT EXISTS TO PREVENT. Every field the invocation did not
    # name survives — asserted one axis at a time, because a merge that kept
    # the engine and wiped the profiles would satisfy any single one of them.
    # The text arm reads the surviving profiles off one comma-joined line; the
    # payload carries them as an array, so BOTH are named individually. A
    # single membership check would pass against a merge that kept one profile
    # and dropped the other, which is exactly the loss under test.
    Scenario Outline: An edit naming only --runtime leaves every other axis intact
      # changed: step 10a U2, owner ruling 2026-11-17: text prints a reference as its short library reference (project#profiles/dev, demo), json its resource name
      Given an initialized ctxloom project
      And a profile "dev" exists
      And a profile "ops" exists
      And I run "ctxloom agent create developer --engine claude-code --profile dev,ops --runtime host --model haiku"
      When Alice moves one binding into a container and changes nothing else:
        """
        ctxloom agent edit developer --runtime container-rootless <flags>
        """
      Then the command succeeds
      And the output reports "agent.name" containing "<the binding written>"
      When I run "ctxloom agent list <flags>"
      Then the command succeeds
      And the output reports "agents[name$=/agents/developer].runtime" as "<the axis that changed>"
      And the output reports "agents[name$=/agents/developer].engine" as "<the engine that survived>"
      And the output reports "agents[name$=/agents/developer].profiles" containing "<the first profile>"
      And the output reports "agents[name$=/agents/developer].profiles" containing "<the second profile>"
      And the output reports "agents[name$=/agents/developer].engines.claude-code.model" as "<the model that survived>"

      @json-default
      Examples: no --format at all takes the derived default off a terminal; an explicit one wins in both directions
        | flags         | the binding written | the axis that changed       | the engine that survived | the first profile | the second profile | the model that survived |
        |               | developer           | container-rootless          | projects/{project}/engines/claude-code | projects/{project}/bundles/project/profiles/dev | projects/{project}/bundles/project/profiles/ops | haiku |
        | --format json | developer           | container-rootless          | projects/{project}/engines/claude-code | projects/{project}/bundles/project/profiles/dev | projects/{project}/bundles/project/profiles/ops | haiku |
        | --format text | Updated agent       | runtime: container-rootless | engine: claude-code         | profiles: project#profiles/dev, project#profiles/ops | project#profiles/ops | engines.claude-code: {model: haiku} |

    # --surface is the delivery-preference axis (kind=approach, repeatable):
    # which mechanism a surface reaches the engine through, distinct from
    # engine/profiles/runtime/model above. It carries no listing render
    # (agent list never prints a "surfaces:" line), so the only honest read
    # of the effect is the binding it was written to.
    Scenario Outline: Setting a surface delivery preference records it in the binding
      Given an initialized ctxloom project
      And a profile "dev" exists
      And I run "ctxloom agent create developer --engine claude-code --profile dev"
      When Alice sets how this binding's context should be delivered:
        """
        ctxloom agent edit developer --surface context=system-prompt <flags>
        """
      Then the command succeeds
      And the output reports "agent.name" containing "<the binding written>"
      And the file ".ctxloom/config.yaml" contains "context: system-prompt"

      @json-default
      Examples: no --format at all takes the derived default off a terminal; an explicit one wins in both directions
        | flags         | the binding written |
        |               | developer           |
        | --format json | developer           |
        | --format text | Updated agent       |

    # --surface-root picks, per surface kind, WHICH root that surface is written
    # under (kind=root, repeatable). Like --surface it has no listing render,
    # so the binding is the effect. The refusal is the other half: a root the
    # engine's approach does not offer must fail at write time, not be stored
    # and silently ignored at launch.
    Scenario: Selecting a root for a surface kind records it in the binding
      Given an initialized ctxloom project
      And a profile "dev" exists
      And I run "ctxloom agent create developer --engine claude-code --profile dev"
      When Alice picks where this binding's MCP config is written:
        """
        ctxloom agent edit developer --surface-root mcp=project-root
        """
      Then the command succeeds
      And the file ".ctxloom/config.yaml" contains "mcp: project-root"

    Scenario: A root the engine does not offer is refused, and the binding is left alone
      Given an initialized ctxloom project
      And a profile "dev" exists
      And I run "ctxloom agent create developer --engine claude-code --profile dev"
      When I run "ctxloom agent edit developer --surface-root context=nowhere"
      Then the command fails
      And the output contains "context=nowhere"
      And the file ".ctxloom/config.yaml" does not contain "roots:"

    # An agent has no auth to choose: every agent ctxloom spawns authenticates
    # with the token the human mints (`claude setup-token`), so there is no
    # flag that could point one at anything else -- the human's login above all.
    Scenario: There is no flag that gives an agent an auth mode
      Given an initialized ctxloom project
      And a profile "dev" exists
      And I run "ctxloom agent create developer --engine claude-code --profile dev"
      When I run "ctxloom agent edit developer --auth login"
      Then the command fails
      And the output contains "unknown flag: --auth"
      And the file ".ctxloom/config.yaml" does not contain "auth:"

    # A binding written before the removal still carries `auth:`. It is
    # REFUSED, never ignored: ignored, a stale auth would silently change
    # which credential the agent's runs use. An agent's `auth` is now the
    # selector `{ use: TYPE }`, so the old word is refused as a value of the
    # wrong shape, naming the key.
    Scenario: A binding still carrying auth is refused, naming the key
      Given an initialized ctxloom project
      And the project already has the file ".ctxloom/config.yaml":
        """
        schema_version: 8
        agents:
          developer:
            profiles: [dev]
            auth: login
        """
      When I run "ctxloom agent list"
      Then the command fails
      And the output contains "`agents.developer.auth` holds a string, expected object"

  Rule: --session-home decides WHOSE engine configuration this binding's runs get

    The other axes above pick what runs. `--session-home` picks whose engine
    configuration (~/.claude, say) it runs against: the directory the engine
    reads its hooks, MCP registrations, prompts and skills from, and writes its
    session state back into. `session`, and leaving it unsaid, gives this
    binding's runs a disposable PER-SESSION home under
    `<ctxloom home>/projects/<project id>/sessions/<harp>/home`, so a ctxloom agent is not handed the
    human's memory, plugins and personal registrations by default. `host` keeps
    the human's own, and only from her home config: a project cannot hand her
    home to an agent.

    # THE EFFECT, MEASURED WHERE IT LANDS. Every other scenario in this file
    # can stop at the binding, because the binding is all their axis is: no
    # engine is launched, so there is nothing further to look at. These
    # cannot, because a `--session-home` that persisted perfectly and changed no
    # engine's environment is precisely the silent no-op the flag exists to
    # prevent — and `agent list`/`agent show` would report it as a success.
    #
    # So this borrows J002200's PATH-sandboxed recording spy (see
    # j002200_isolation.feature) rather than a real engine binary, and reads
    # CLAUDE_CONFIG_DIR back out of the spawned process's OWN environment. The
    # difference from the sibling scenarios there is the only thing under test
    # here: that fixture writes `session_home` into config.yaml itself,
    # while these render NO session_home at all and make `ctxloom agent
    # create|edit --session-home` the sole writer. Both halves are asserted, because
    # they fail apart — a flag dropped before the binding leaves the file
    # without the key, and a consumer that ignores the key leaves the engine on
    # the wrong home.
    Scenario: --session-home session keeps the engine on a per-session home
      # new: this port's own.
      Given Alice has a git-backed project
      And Alice has whatever credentials "claude-code" needs to authenticate
      And Alice declares session_home "session" on her agent with the ctxloom CLI
      When Alice runs the isolated "claude-code" agent under workspace "none"
      Then the file ".ctxloom/config.yaml" contains "session_home: session"
      And the spy "claude-code" process's "CLAUDE_CONFIG_DIR" env var points at this session's config-home instance
      And Alice's own "claude-code" home directory was never created by the run

    Scenario: --session-home host written to her home config keeps Alice's own home
      # new: owner ruling of 2026-11-14 (each layer takes the values valid for it).
      Given Alice has a git-backed project
      And Alice has whatever credentials "claude-code" needs to authenticate
      And Alice declares session_home "host" on her agent in her home config with the ctxloom CLI
      When Alice runs the isolated "claude-code" agent under workspace "none"
      Then the spy "claude-code" process's "CLAUDE_CONFIG_DIR" env var points at Alice's own "claude-code" home
      And the run says it runs in her own home

    Scenario: --session-home host is refused for the project config
      # new: owner ruling of 2026-11-14 (a project cannot hand her home to an agent).
      Given Alice has a git-backed project
      When I run "ctxloom agent edit developer --session-home host"
      Then the command fails
      And the output contains "home config"
      And the file ".ctxloom/config.yaml" does not contain "session_home: host"

  Rule: --env declares which host environment variables a binding's runs see

    Scenario: Create records the declared environment names, and show reads them back
      Given an initialized ctxloom project
      And a profile "dev" exists
      When I run "ctxloom agent create developer --engine claude-code --profile dev --env ALPHA_TOKEN --env BETA_TOKEN"
      Then the command succeeds
      When I run "ctxloom agent show developer --format text"
      Then the command succeeds
      And the output contains "ALPHA_TOKEN"
      And the output contains "BETA_TOKEN"

    Scenario: An edit passing an empty --env clears the names
      Given an initialized ctxloom project
      And a profile "dev" exists
      And I run "ctxloom agent create developer --engine claude-code --profile dev --env ALPHA_TOKEN"
      When I run "ctxloom agent edit developer --env ''"
      Then the command succeeds
      When I run "ctxloom agent show developer --format text"
      Then the command succeeds
      And the output does not contain "ALPHA_TOKEN"

  Rule: --description says what an agent is for, and the listing and show read it back

    Scenario: Create records the description, list and show read it back, and an empty edit clears it
      Given an initialized ctxloom project
      And a profile "dev" exists
      When I run "ctxloom agent create developer --engine claude-code --profile dev --description 'Implements Rust changes test-first'"
      Then the command succeeds
      When I run "ctxloom agent list --format text"
      Then the output contains "description: Implements Rust changes test-first"
      When I run "ctxloom agent show developer --format text"
      Then the output contains "Description: Implements Rust changes test-first"
      When I run "ctxloom agent edit developer --description ''"
      Then the command succeeds
      When I run "ctxloom agent show developer --format text"
      Then the output does not contain "Implements Rust changes"

  # RED (awaiting review): committed red on port/engines-schema. An agent is an
  # engine with its settings; model, effort and permissions are the agent's
  # (owner rulings 40-44), the runtime/env it may override from the engine.
  Rule: An agent names its engine and carries its own model, effort and permissions

    Scenario: Creating an agent records engine, model and effort, and show reads each back with its source
      # new: --engine replaces --llm; the settings are the agent's. Its
      # permissions are its engine's own document, written in config by hand
      # (owner ruling 138: no flag writes them).
      Given an initialized ctxloom project
      And a profile "dev" exists
      When I run "ctxloom agent create reviewer --engine claude-code --model haiku --effort low --profile dev"
      Then the command succeeds
      And the file ".ctxloom/config.yaml" contains "use: claude-code"
      And the file ".ctxloom/config.yaml" contains "engine:"
      And the file ".ctxloom/config.yaml" contains "model: haiku"
      And the file ".ctxloom/config.yaml" contains "effort: low"
      And the file ".ctxloom/config.yaml" does not contain "permissions:"
      And the file ".ctxloom/config.yaml" does not contain "llm:"
      When I run "ctxloom agent show reviewer --format json"
      Then the command succeeds
      And the output reports "agent.engine" as "projects/{project}/engines/claude-code"
      And the output reports "agent.engines.claude-code.model" as "haiku"
      And the output reports "agent.resolved.model.value" as "haiku"
      And the output reports "agent.resolved.model.source" as "project/.ctxloom/config.yaml"
      And the output reports "agent.resolved.effort.value" as "low"
      And the output reports "agent.resolved.permissions.value.defaultMode" as "acceptEdits"
      And the output reports "agent.resolved.permissions.source" as "default"

    # Ruling 57: the settings are per engine, under `agents.<n>.engine.<e>`;
    # `--engine` with them names the block (and the agent's engine), and a
    # dry run on another engine (`run --engine`) takes the agent's block for
    # it, else that engine's defaults, keeping the agent's runtime.
    Scenario: The settings are written per engine, and a run on another engine takes that engine's block
      # new: owner ruling 57 (2026-11-09)
      Given an initialized ctxloom project
      And a profile "dev" exists
      And I run "ctxloom agent create reviewer --engine claude-code --model haiku --runtime host --profile dev"
      When I run "ctxloom agent edit reviewer --engine opencode --model opencode/big-pickle"
      Then the command succeeds
      And the file ".ctxloom/config.yaml" contains "model: haiku"
      And the file ".ctxloom/config.yaml" contains "model: opencode/big-pickle"
      When I run "ctxloom agent show reviewer --format json"
      Then the command succeeds
      And the output reports "agent.resolved.model.value" as "opencode/big-pickle"
      And the output reports "agent.resolved.model.source" as "project/.ctxloom/config.yaml"
      When I run "ctxloom run --dry-run --agent reviewer --engine claude-code hello --format json"
      Then the command succeeds
      And the output reports "run.agent" as "projects/{project}/agents/reviewer"
      And the output reports "run.engine" as "projects/{project}/engines/claude-code"
      And the output reports "run.settings.model.value" as "haiku"
      And the output reports "run.settings.model.source" as "project/.ctxloom/config.yaml"
      And the output reports "run.settings.effort.source" as "default"
      And the output reports "run.settings.runtime.value" as "host"

    # A client passes back the name `list` printed (AIP-122): `--agent` takes
    # the full resource name as it takes the short one, and a name in another
    # project is refused, naming both, not run there.
    Scenario: A run takes the agent's full resource name as it takes the short one
      # new: unvisited-pedigree
      Given an initialized ctxloom project
      And a profile "dev" exists
      And I run "ctxloom agent create reviewer --engine claude-code --model haiku --runtime host --profile dev"
      When I run "ctxloom run --dry-run --agent reviewer hello --format json"
      Then the command succeeds
      And the output reports "run.agent" as "projects/{project}/agents/reviewer"
      When I run "ctxloom run --dry-run --agent projects/{project}/agents/reviewer hello --format json"
      Then the command succeeds
      And the output reports "run.agent" as "projects/{project}/agents/reviewer"
      When I run "ctxloom run --dry-run --agent projects/other-project/agents/reviewer hello --format json"
      Then the command fails
      And the output contains "is in projects/other-project"

    # Ruling 72 (2026-11-10): the dry run's text shows each setting with the
    # place in the config that said it, as its JSON `settings` does.
    Scenario: A dry run's text shows each setting with the place that said it
      # new: owner ruling 72
      Given an initialized ctxloom project
      # changed: owner ruling 2026-11-27 (folic-kennel, Q7): a project's own `env` is held back until the user trusts the project, so the scenario trusts it.
      And the project already has the file ".ctxloom/config.yaml":
        """
        schema_version: 9
        engines:
          claude-code:
            env: [HTTPS_PROXY]
        agents:
          dev:
            engine: claude-code
            runtime: host
            env: [ALPHA_TOKEN]
            engines:
              claude-code:
                model: sonnet
        """
      And I run "ctxloom project trust --yes"
      When I run "ctxloom run --dry-run --agent dev hello --format text"
      Then the command succeeds
      And the output contains "=== Settings ==="
      And the output contains "model        sonnet  (project/.ctxloom/config.yaml)"
      And the output contains "effort       engine default, no flag passed  (default)"
      And the output contains "permissions  {defaultMode: acceptEdits}  (default)"
      And the output contains "passed to claude-code verbatim; ctxloom does not check it"
      And the output does not contain "not passed to the engine yet"
      And the output contains "runtime      host  (project/.ctxloom/config.yaml)"
      And the output contains "env          HTTPS_PROXY (from env:HTTPS_PROXY)  (project/.ctxloom/config.yaml), ALPHA_TOKEN (from env:ALPHA_TOKEN)  (project/.ctxloom/config.yaml)"

    # Owner rulings 135, 137, 139: an agent's `permissions` block for an engine
    # IS that engine's own document, passed verbatim (opencode's becomes its
    # config's `permission`), and ctxloom checks nothing in it; the dry run
    # shows it as written, and says so.
    Scenario: The dry run shows opencode's block as written, passed on unchecked
      # new: owner rulings 135, 137, 139 (2026-11-11)
      Given an initialized ctxloom project
      And the project already has the file ".ctxloom/config.yaml":
        """
        schema_version: 9
        agents:
          dev:
            engine: opencode
            engines:
              opencode:
                permissions:
                  edit: deny
                  bash: ask
        """
      When I run "ctxloom run --dry-run --agent dev hello --format text"
      Then the command succeeds
      And the output contains "permissions  {bash: ask, edit: deny}  (project/.ctxloom/config.yaml)"
      And the output contains "passed to opencode verbatim; ctxloom does not check it"
      And the output does not contain "not passed to the engine yet"
      When I run "ctxloom run --dry-run --agent dev hello --format json"
      Then the command succeeds
      And the output reports "run.settings.permissions.value.edit" as "deny"
      And the output reports "run.settings.permissions.source" as "project/.ctxloom/config.yaml"

    # Owner ruling 168: an opencode agent with no model lets opencode choose
    # its own, and its fallback can be a model with no tool support ("no
    # endpoints found that support tool use"). The engine says so, a notice
    # and never a refusal, on the dry run as at the launch; with a model, or on
    # claude-code, it says nothing.
    Scenario: A dry run of an opencode agent without a model says opencode will choose its own
      # new: owner ruling 168 (2026-11-11)
      Given an initialized ctxloom project
      And the project already has the file ".ctxloom/config.yaml":
        """
        schema_version: 9
        agents:
          bare:
            engine: opencode
          chosen:
            engine: opencode
            engines:
              opencode:
                model: openrouter/anthropic/claude-sonnet-4
          claude:
            engine: claude-code
        """
      When I run "ctxloom run --dry-run --agent bare hello --format text"
      Then the command succeeds
      And the output contains "opencode will choose its own model for agent bare"
      And the output contains "agents.bare.engine.opencode.model"
      And the output contains "note: ctxloom agent edit bare --engine opencode --model <provider/model>"
      When I run "ctxloom run --dry-run --agent bare hello --format json"
      Then the command succeeds
      And the output contains "opencode will choose its own model for agent bare"
      When I run "ctxloom run --dry-run --agent chosen hello --format text"
      Then the command succeeds
      And the output does not contain "will choose its own model"
      When I run "ctxloom run --dry-run --agent claude hello --format text"
      Then the command succeeds
      And the output does not contain "will choose its own model"

    # Owner ruling 135 (replacing ruling 125's refusal): a hand-written claude
    # block is claude's, so a word ctxloom does not know, the retired `mode`
    # key among them, is shown and passed on, never refused.
    Scenario: The dry run shows a claude block ctxloom does not understand, and refuses nothing
      # new: owner rulings 135, 137 (2026-11-11)
      Given an initialized ctxloom project
      And the project already has the file ".ctxloom/config.yaml":
        """
        schema_version: 9
        agents:
          dev:
            engine: claude-code
            engines:
              claude-code:
                permissions:
                  mode: dontAsk
        """
      When I run "ctxloom run --dry-run --agent dev hello --format text"
      Then the command succeeds
      And the output contains "permissions  {mode: dontAsk}  (project/.ctxloom/config.yaml)"
      And the output contains "passed to claude-code verbatim; ctxloom does not check it"
      And the output does not contain "approver"

    # Ruling 67 (2026-11-10): what you see is what you write. The listing and
    # the write summary show each engine block in the config's shape,
    # `engines.<e>: {...}`, never a flat model or `<engine>={mode=...}`; a
    # block that holds permissions says they are passed on verbatim (139).
    Scenario: The listing and the write summary show the engine blocks as the config holds them
      # new: owner rulings 67, 139
      Given an initialized ctxloom project
      And the project already has the file ".ctxloom/config.yaml":
        """
        schema_version: 9
        agents:
          reviewer:
            engine: claude-code
            engines:
              claude-code:
                permissions:
                  defaultMode: plan
        """
      When I run "ctxloom agent edit reviewer --model haiku --format text"
      Then the command succeeds
      And the output contains "engines.claude-code: {model: haiku, permissions: {defaultMode: plan}}"
      And the output contains "permissions passed to claude-code verbatim; ctxloom does not check it"
      When I run "ctxloom agent list --format text"
      Then the command succeeds
      And the output contains "engines.claude-code: {model: haiku, permissions: {defaultMode: plan}}"
      And the output contains "permissions passed to claude-code verbatim; ctxloom does not check it"
      And the output does not contain "    model: haiku"
      When I run "ctxloom agent list --format json"
      Then the command succeeds
      And the output reports "agents[name$=/agents/reviewer].engines.claude-code.model" as "haiku"
      And the output reports "agents[name$=/agents/reviewer].engines.claude-code.permissions.defaultMode" as "plan"

    # Ruling 68 (2026-11-10): an agent that names no engine has its settings
    # written into the default engine's block, and the write says which.
    Scenario: A setting written for an agent that names no engine names the block it went to
      # new: owner ruling 68
      Given an initialized ctxloom project
      And a profile "dev" exists
      When I run "ctxloom agent create plain --profile dev --model haiku --format text"
      Then the command succeeds
      And the output contains "agent plain names no engine: its settings were written to agents.plain.engine.claude-code, the default engine's block"
      And the output contains "engines.claude-code: {model: haiku}"
      And the file ".ctxloom/config.yaml" contains "claude-code:"

    Scenario: A flat model, effort or engine-keyed permissions map is refused as an unknown key
      # new: owner ruling 57, hard migrate (no alias, no migration)
      Given an initialized ctxloom project
      And the project already has the file ".ctxloom/config.yaml":
        """
        schema_version: 9
        agents:
          reviewer:
            engine: claude-code
            model: haiku
        """
      When I run "ctxloom agent show reviewer"
      Then the command exits with code 48
      And the output contains "unknown key `agents.reviewer.model`"

    Scenario: An agent that sets neither model nor effort passes no flag, and says so
      # new: ruling 42, unset means the engine's own default
      Given an initialized ctxloom project
      And a profile "dev" exists
      And I run "ctxloom agent create plain --engine claude-code --profile dev"
      When I run "ctxloom agent show plain --format text"
      Then the command succeeds
      And the output contains "Model: engine default, no flag passed"
      And the output contains "Effort: engine default, no flag passed"
      And the output contains "Permissions: {defaultMode: acceptEdits} (default)"
      When I run "ctxloom run --dry-run --agent plain hello --format json"
      Then the command succeeds
      And the output does not contain "--model"

    Scenario: An edit passing an empty --model returns the agent to the engine's default
      # new: empty clears, as every flag of this noun
      Given an initialized ctxloom project
      And a profile "dev" exists
      And I run "ctxloom agent create reviewer --engine claude-code --model haiku --profile dev"
      When I run "ctxloom agent edit reviewer --model ''"
      Then the command succeeds
      And the file ".ctxloom/config.yaml" does not contain "model:"
      And the file ".ctxloom/config.yaml" contains "use: claude-code"

    Scenario: The --permissions flag is gone, and the binding is left alone
      # new: owner ruling 138 (hard migrate): the block is written in config
      Given an initialized ctxloom project
      And a profile "dev" exists
      And I run "ctxloom agent create reviewer --engine claude-code --profile dev"
      When I run "ctxloom agent edit reviewer --permissions plan"
      Then the command fails
      And the output contains "unknown flag: --permissions"
      And the file ".ctxloom/config.yaml" does not contain "plan"

    Scenario Outline: An engine-neutral posture key on an agent is an unknown key
      # new: owner ruling 134 (hard migrate, no alias)
      Given an initialized ctxloom project
      And the project already has the file ".ctxloom/config.yaml":
        """
        schema_version: 9
        agents:
          reviewer:
            engine: claude-code
            permissions:
              <key>: <value>
        """
      When I run "ctxloom agent show reviewer"
      Then the command exits with code 48
      And the output contains "unknown key `agents.reviewer.permissions`"

      Examples:
        | key              | value     |
        | approver         | human     |
        | approval_timeout | 90s       |
        | sandbox          | read-only |
        | network          | open      |

    Scenario: Binding an unknown engine is refused with the engines named
      # new: --engine is validated before the write
      Given an initialized ctxloom project
      And a profile "dev" exists
      When I run "ctxloom agent create reviewer --engine gpt-9 --profile dev"
      Then the command fails
      And the output contains "claude-code"
      And the output contains "opencode"
      And the file ".ctxloom/config.yaml" does not contain "reviewer"

    Scenario: An agent silent about runtime inherits the engine's, and show says whose it is
      # new: precedence agent > engine > project > host
      Given an initialized ctxloom project
      And the project already has the file ".ctxloom/config.yaml":
        """
        schema_version: 9
        engines:
          claude-code:
            runtime: container-rootless
        agents:
          kept:
            engine: claude-code
        """
      When I run "ctxloom agent show kept --format json"
      Then the command succeeds
      And the output reports "agent.resolved.runtime.value" as "container-rootless"
      And the output reports "agent.resolved.runtime.source" as "project/.ctxloom/config.yaml"
      When I run "ctxloom agent show kept --format text"
      Then the command succeeds
      And the output contains "Runtime: container-rootless (project/.ctxloom/config.yaml)"

    Scenario: An agent that weakens the engine's runtime says so when it is written and when it is shown
      # new: the isolation guard; an override is exact and never silent
      Given an initialized ctxloom project
      And the project already has the file ".ctxloom/config.yaml":
        """
        schema_version: 9
        engines:
          claude-code:
            runtime: container-rootless
        """
      When I run "ctxloom agent create loose --engine claude-code --runtime host --format text"
      Then the command succeeds
      And the output contains "runtime host replaces engines.claude-code.runtime container-rootless: weakens isolation"
      And the file ".ctxloom/config.yaml" contains "use: host"
      When I run "ctxloom agent show loose --format text"
      Then the command succeeds
      And the output contains "Runtime: host (project/.ctxloom/config.yaml; replaces project/.ctxloom/config.yaml container-rootless: weakens isolation)"

    Scenario: Moving from rootless to rootful weakens isolation, by the runtime order
      Given an initialized ctxloom project
      And the project already has the file ".ctxloom/config.yaml":
        """
        schema_version: 9
        engines:
          claude-code:
            runtime: container-rootless
        """
      When I run "ctxloom agent create swapped --engine claude-code --runtime container-rootful --format text"
      Then the command succeeds
      And the output contains "weakens isolation"
      When I run "ctxloom agent show swapped --format json"
      Then the command succeeds
      And the output reports "agent.resolved.runtime.value" as "container-rootful"
      And the output reports "agent.resolved.runtime.change" as "weakens"

    # Ruling 66 (2026-11-10): env MERGES. The engine's names apply to every
    # run on it, the agent's own are added key by key (agent > engine), on
    # the agent's own engine and under `run --engine X` alike.
    Scenario: An agent's env is added to the engine's list, and each name says whose it is
      # new: owner ruling 66 (amends the earlier "a list replaces")
      Given an initialized ctxloom project
      # changed: owner ruling 2026-11-27 (folic-kennel, Q7): a project's own `env` is held back until the user trusts the project, so the scenario trusts it.
      And the project already has the file ".ctxloom/config.yaml":
        """
        schema_version: 9
        engines:
          claude-code:
            env: [HTTPS_PROXY, NPM_TOKEN]
          opencode:
            env: [OPENCODE_ONLY]
        agents:
          narrow:
            engine: claude-code
            env: [ALPHA_TOKEN]
        """
      And I run "ctxloom project trust --yes"
      When I run "ctxloom agent show narrow --format json"
      Then the command succeeds
      And the output reports "agent.resolved.env.value" containing "ALPHA_TOKEN"
      And the output reports "agent.resolved.env.value" containing "NPM_TOKEN"
      And the output reports "agent.resolved.env.source" as "project/.ctxloom/config.yaml"
      And the output reports "agent.resolved.env.keys.[variable=NPM_TOKEN].source" as "project/.ctxloom/config.yaml"
      And the output reports "agent.resolved.env.keys.[variable=ALPHA_TOKEN].source" as "project/.ctxloom/config.yaml"
      When I run "ctxloom run --dry-run --agent narrow --engine opencode hello --format json"
      Then the command succeeds
      And the output reports "run.settings.env.value" containing "OPENCODE_ONLY"
      And the output reports "run.settings.env.value" containing "ALPHA_TOKEN"
      And the output reports "run.settings.env.keys.[variable=OPENCODE_ONLY].source" as "project/.ctxloom/config.yaml"
      And the output does not contain "NPM_TOKEN"

    Scenario: An agent can no longer be given an engine home
      # new: the retired name; the agent's own key is session_home again
      # (owner ruling of 2026-11-13, superseding ruling 44(b) for it)
      Given an initialized ctxloom project
      When I run "ctxloom agent edit developer --engine-home session"
      Then the command fails
      And the output contains "unknown flag: --engine-home"

  # Owner rulings 133-139: ctxloom has no posture of its own to explain (the
  # approver and its "Headless posture" are gone, ruling 134); what an agent
  # runs with is its engine's own document, which `agent show` prints as
  # written and says ctxloom passes on unchecked.
  Rule: show prints the agent's permissions as written, and says ctxloom does not check them

    Scenario: show prints the block and the line that it is passed on verbatim
      # new: owner rulings 134, 137, 139 (2026-11-11)
      Given an initialized ctxloom project
      And the project already has the file ".ctxloom/config.yaml":
        """
        schema_version: 9
        agents:
          developer:
            engine: claude-code
            engines:
              claude-code:
                permissions:
                  defaultMode: plan
                  deny: [WebFetch]
        """
      When I run "ctxloom agent show developer --format text"
      Then the command succeeds
      And the output contains "Permissions: {defaultMode: plan, deny: [WebFetch]} (project/.ctxloom/config.yaml)"
      And the output contains "passed to claude-code verbatim; ctxloom does not check it"
      And the output does not contain "Headless posture"
      And the output does not contain "approver"
      When I run "ctxloom agent show developer --format json"
      Then the command succeeds
      And the output reports "agent.resolved.permissions.value.defaultMode" as "plan"
      And the output reports "agent.resolved.permissions.value.deny" containing "WebFetch"
      And the output does not contain "approver"
      And the output does not contain "effectivePermissions"

  # A profile's `bundles:` may name ONE fragment of a bundle
  # (`<bundle>#fragments/<name>`): it selects that fragment and names no
  # bundle to bring servers, hooks or requirements from, so it contributes
  # none and is no finding (Go's `reportBundleRefLoadFailure`,
  # internal/core/config/config_bundles.go).
  Rule: An agent whose profile names one fragment of a bundle launches on that fragment alone

    Scenario: An agent whose profile names one fragment of a bundle launches without a finding
      # new: the owner's first use found every such agent refused by a fatal
      # finding (the reference was looked up as a whole bundle); Go's
      # acceptance suite has no scenario for it.
      Given an initialized ctxloom project
      And a bundle "roles" exists
      And a fragment "developer" in bundle "roles" exists
      And a profile "dev" with bundle "roles#fragments/developer"
      And I run "ctxloom agent create developer --engine claude-code --profile dev"
      When I run "ctxloom run --dry-run --agent developer hello --format json"
      Then the command succeeds
      And the output contains "FRAGMENT-BODY-developer"
      And the output does not contain "failed to load bundle"
      When I run "ctxloom agent show developer --format json"
      Then the command succeeds
      And the output does not contain "for its requirements"

  Rule: The default agent is what a bare run binds

    `ctxloom run` with no --agent and no -p/-f/-t binds the DEFAULT AGENT: its
    profiles become the context and its engine, runtime and posture the
    transport. This replaced the retired `profile default` — the default
    context is now whatever the default agent composes, so there is no "unset",
    only a different name.

    # NOT TABLED BY FORMAT, and the reason is a tracked debt rather than a
    # choice: `agent default` never routes its result through emit(), so it is
    # carried in internal/adapters/cli's formatDebtAllowlist. It renders prose whatever
    # format resolves, and asking it for a structured one FAILS the command
    # outright — so the derived default off a terminal cannot be used here
    # either. `--format text` is stated explicitly to name the only encoding
    # this command can currently answer in. When the allowlist entry is paid
    # down, this becomes an Outline like its neighbours.
    Scenario: With nothing bound, the report says so; naming an agent binds it
      Given an initialized ctxloom project
      When I run "ctxloom agent default --format text"
      Then the command succeeds
      And the output contains "No default agent set."
      Given a profile "dev" exists
      And I run "ctxloom agent create developer --profile dev"
      When Alice makes one binding the one a bare run picks up:
        """
        ctxloom agent default developer --format text
        """
      Then the command succeeds
      And the file ".ctxloom/config.yaml" contains "default_agent: developer"
      When I run "ctxloom agent default --format text"
      Then the command succeeds
      And the output contains "Default agent: developer"

    # Fault tolerance, deliberately: a name that is not defined YET is bound
    # with a warning rather than refused, because the ordinary order of work is
    # to name the default and then define it. The warning is what stops that
    # from being a silent misconfiguration.
    # Same format debt as the scenario above: `agent default` is on
    # formatDebtAllowlist, so `--format text` is named rather than derived.
    Scenario: Naming an agent that does not exist yet warns, and still binds it
      Given an initialized ctxloom project
      When I run "ctxloom agent default ghost --format text"
      Then the command succeeds
      And the output contains "not defined yet"
      And the file ".ctxloom/config.yaml" contains "default_agent: ghost"

  Rule: Removing reports before it destroys

    A bare `remove` is a PREVIEW: it prints what would go and removes nothing,
    naming the exact invocation that would. A plan and an outcome otherwise
    render identically, and the difference is the whole point.

    # `applied` is the payload's own answer to "did anything happen", not a
    # word the renderer chose — so a preview that quietly destroyed would have
    # to lie in a field rather than merely print the wrong sentence.
    Scenario Outline: Bare remove reports and destroys nothing
      Given an initialized ctxloom project
      And a profile "dev" exists
      And I run "ctxloom agent create developer --profile dev"
      When I run "ctxloom agent remove developer <flags>"
      Then the command succeeds
      And the output reports "applied" as "<nothing was applied>"
      And the output reports "apply_command" as "<the invocation that would>"
      # The follow-up listing is what actually catches a guard that reported
      # and destroyed anyway; the exit code cannot see it.
      When I run "ctxloom agent list <flags>"
      Then the output reports "agents[name$=/agents/developer].name" as "<the binding that survived>"

      @json-default
      Examples: no --format at all takes the derived default off a terminal; an explicit one wins in both directions
        | flags         | nothing was applied | the invocation that would          | the binding that survived |
        |               | false               | ctxloom agent remove developer --yes | projects/{project}/agents/developer |
        | --format json | false               | ctxloom agent remove developer --yes | projects/{project}/agents/developer |
        | --format text | Nothing was removed | ctxloom agent remove developer --yes | developer               |

    # `status` is the one verb in this noun that IS a payload field rather than
    # a rendered word, so the removal can be asserted structurally where the
    # create/edit confirmations could not be.
    Scenario Outline: --yes takes the binding out of the config it was written to
      Given an initialized ctxloom project
      And a profile "dev" exists
      And I run "ctxloom agent create developer --profile dev"
      And the file ".ctxloom/config.yaml" contains "developer"
      When Alice retires a binding for good:
        """
        ctxloom agent remove developer --yes <flags>
        """
      Then the command succeeds
      And the output reports "applied" as "<the binding is gone>"
      And the file ".ctxloom/config.yaml" does not contain "developer"
      When I run "ctxloom agent list <flags>"
      Then the output reports "agents" as empty, saying "No agents defined"

      @json-default
      Examples: no --format at all takes the derived default off a terminal; an explicit one wins in both directions
        | flags         | the binding is gone |
        |               | true                |
        | --format json | true                |
        | --format text | Removed agent       |

    Scenario: Removing a binding nobody defined fails rather than reporting success
      Given an initialized ctxloom project
      When I run "ctxloom agent remove nosuchagent"
      Then the command fails
      And the output contains "nosuchagent"

  Rule: An agent's engine switches in place, and only to an engine ctxloom knows

    The fixture is an agent "dev" on claude-code, its profile carrying the
    team's guidance and a session_end hook, and a second engine (mock-lossy)
    to move to.

    # The swap is asserted on the config on disk and on what `agent show`
    # reports: the two can disagree, and a binding that changed in config
    # while the inspector reports the old engine is a switch nobody can
    # verify. The context is compared as bytes, materialized on either side
    # of the swap: a switch that delivers different-but-valid content is
    # worse than one that fails. Dropping the engine from the edit (so `agent
    # edit` reports success and writes the old engine back) turns it red on
    # the on-disk assertion.
    Scenario: The engine changes under the binding and the context does not
      # substitution: Go's Background (the team standardised on one engine) is the scenario's first Given
      Given Alice's team has standardised on one engine and is moving to another
      And the team's guidance reaches the old engine's own surface
      When Alice swaps the engine under the binding
      Then the binding on disk names the new engine, and so does what ctxloom reports
      And the same guidance reaches the new engine's own surface, unchanged

    # `agent create` and `agent edit` validate the engine before the write, so
    # a typo cannot corrupt a live binding, and the refusal names the engines
    # ctxloom knows.
    Scenario: Binding an agent to an engine that does not exist is refused
      # substitution: Go's Background (the team standardised on one engine) is the scenario's first Given
      Given Alice's team has standardised on one engine and is moving to another
      When Alice types an engine name that does not exist while swapping the binding:
        """
        ctxloom agent edit dev --engine bogus-engine
        """
      Then ctxloom refuses and names the engines it knows
