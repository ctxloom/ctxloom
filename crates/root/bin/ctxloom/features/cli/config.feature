# world: base
# Ported from cli/config.feature (rev f36e8dfb2)
# NOT ported: the scenarios tagged @pending, each with its reason.
# OD-40 (aip/configuration, 2026-11-13; OQ-19): the JSON steps read the AIP resource (library.proto's
#   `Config` singleton, design §3.9, §5.8): `{name: projects/{project}/config, document: {...}}`, so
#   a path into the configuration starts `document.`.

@doc
Feature: config — the project's one configuration document, read and scaffolded

  Covers: `ctxloom config show [section]`, `config edit`,
  and the bare `ctxloom config` form.

  Configuration is a SINGLETON, not a collection. A project has exactly one
  `.ctxloom/config.yaml`, so there is no `list` for the bare noun to fall back
  on — the read-one view IS the default, and `ctxloom config` renders the whole
  document the way `git config --list` does. That is the shape of this noun:
  one document, one place, addressable in whole or by section.

  THE DOCUMENT IS SHARED, WHICH IS WHY THE SECTION VIEW MATTERS. `agent set`,
  `init` and the init interview all write into the same file, and `config show <section>` is how a person reads
  back what another command just wrote. A section view that silently rendered
  the whole document would look right and answer the wrong question, so every
  scenario here pins the narrowing by what must be ABSENT as well as present.

  WHAT `create` IS AND IS NOT. It scaffolds the minimum a project needs to be a
  ctxloom project — config.yaml, remotes.yaml, the seeded default profile — and
  refuses to overwrite a config that already exists. It is deliberately NOT the
  setup interview: `ctxloom init` owns that (see cli/init.feature), reaches the
  network on a fresh project, and wires engine hooks; `init` writes
  files and stops. Which ENGINE the scaffold records is asserted per engine in
  cli/manage.feature, beside `init`, because that is where the
  engine-axis matrix lives; this file asserts what create writes and what it
  refuses.

  Rule: The bare noun renders the whole document

    Someone typing a noun on its own wants to know what they have. `ctxloom
    config` answers with the configuration rather than teaching which
    subcommands exist — the same bare-noun-answers seam `ctxloom remote` and
    `ctxloom deps` use — and `--help` remains the teaching surface.

    # PAYLOAD, NOT EXISTENCE. This scenario used to assert `the output matches
    # "."` — one arbitrary character, which a single space, a stray newline or
    # a warning banner satisfies exactly as well as the whole config does. That
    # is a vacuous assertion over precisely the surface ctxloom's
    # characteristic bug (exit 0, success message, zero real payload) hides in,
    # so it names keys the rendered document must actually carry.
    Scenario Outline: Show renders the whole configuration document
      Given an initialized ctxloom project
      And the project already has the file ".ctxloom/config.yaml":
        """
        schema_version: 9
        agents:
          default:
            engine: claude-code
            profiles: [default]
            runtime: host
        default_agent: default
        """
      When Alice reads her project's configuration:
        """
        ctxloom config show <flags>
        """
      Then the command succeeds
      And the output contains "claude-code"
      And the output reports "config.document.agents.default.engine.use.value" as "<names the agents section>"
      And the output reports "config.document.default_agent.value" as "<names the default agent>"

    @json-default
    Examples: no --format at all takes the derived default off a terminal; an explicit one wins in both directions
      | flags         | names the agents section | names the default agent |
      |               | claude-code              | default                 |
      | --format json | claude-code              | default                 |
      | --format text | use: claude-code         | default_agent: default  |

    # The bare noun answers rather than teaches, through the same seam
    # `ctxloom remote` uses. "Available Commands:" is cobra's help heading —
    # its absence is what says a document was rendered rather than a menu.
    Scenario Outline: Bare config shows the document instead of printing help
      Given an initialized ctxloom project
      And the project already has the file ".ctxloom/config.yaml":
        """
        schema_version: 9
        agents:
          default:
            engine: claude-code
            profiles: [default]
            runtime: host
        default_agent: default
        """
      When I run "ctxloom config <flags>"
      Then the command succeeds
      And the output reports "config.document.agents.default.engine.use.value" as "<names the agents section>"
      And the output reports "config.document.default_agent.value" as "<names the default agent>"
      And the output does not contain "Available Commands:"

    @json-default
    Examples: no --format at all takes the derived default off a terminal; an explicit one wins in both directions
      | flags         | names the agents section | names the default agent |
      |               | claude-code              | default                 |
      | --format json | claude-code              | default                 |
      | --format text | use: claude-code         | default_agent: default  |

    # THE ZERO-PAYLOAD TRAP, and the reason this scenario exists at all.
    # Config's fields are unexported and it renders through a custom
    # MarshalYAML, so handing the struct straight to a reflective encoder
    # yields "{}" — a well-formed, entirely empty document with a 0 exit. Valid
    # JSON is therefore NOT the assertion; valid JSON that still carries a
    # value only the real config has is.
    Scenario: The machine-readable rendering carries the document, not an empty object
      Given an initialized ctxloom project
      And the project already has the file ".ctxloom/config.yaml":
        """
        schema_version: 9
        agents:
          default:
            engine: claude-code
            profiles: [default]
            runtime: host
        default_agent: default
        """
      When Alice asks for the configuration in a form a script can parse:
        """
        ctxloom --format json config show
        """
      Then the command succeeds
      And the output is valid JSON
      And the output contains "claude-code"

  Rule: A section view narrows, and narrowing is asserted by what is absent

    `config show <section>` claims to answer a smaller question than bare `show`.
    Nothing proves that by presence alone — a full dump contains every
    section's contents too — so each scenario names a key that IS in the whole
    document and must NOT be in the section view.

    Scenario Outline: The agents section carries the engine bindings and nothing above it
      Given an initialized ctxloom project
      And the project already has the file ".ctxloom/config.yaml":
        """
        schema_version: 9
        agents:
          default:
            engine: claude-code
            profiles: [default]
            runtime: host
        default_agent: default
        """
      When Alice asks which engines this project's agents are bound to:
        """
        ctxloom config show agents <flags>
        """
      Then the command succeeds
      And the output contains "claude-code"
      And the output reports "config.document.default.engine.use.value" as "<names the engine>"
      And the output reports "config.document.default.runtime.use.value" as "<names the runtime>"
      And the output does not contain "editor:"
      And the output does not contain "agents:"

    @json-default
    Examples: no --format at all takes the derived default off a terminal; an explicit one wins in both directions
      | flags         | names the engine    | names the runtime |
      |               | claude-code         | host              |
      | --format json | claude-code         | host              |
      | --format text | use: claude-code    | use: host         |

    # A key the config schema does not describe — a typo, or a block that once
    # meant something, such as an inline `profiles:` — fails the command and
    # is named, rather than silently ignored with its settings gone.
    Scenario: A config carrying an inline profiles block is refused, naming the key
      Given an initialized ctxloom project
      And a bundle "demo" exists
      And a profile "dev" is defined inline in config with bundle "demo"
      When Alice reads a section of the document:
        """
        ctxloom config show agents
        """
      Then the command fails
      And the output contains "unknown key `profiles`"

    # A key the schema DOES describe, holding a value of the wrong type, is
    # refused the same way: by file, key path and the type that was expected.
    # It used to be a warning, and the command ran on a setting the schema
    # could not vouch for.
    # Redrafted (owner, 2026-11-19): angzarr-yaml keeps a scalar as its text and
    # cannot tell `5` from `"5"`, so no build can say "expected string"; the
    # finding is the pattern's own words.
    Scenario: A config value of the wrong type is refused, naming the file, key and pattern
      Given an initialized ctxloom project
      And the project already has the file ".ctxloom/config.yaml":
        """
        schema_version: 8
        session_reap_age: 5
        """
      When Alice reads a section of the document:
        """
        ctxloom config show agents
        """
      Then the command fails
      And the output contains ".ctxloom/config.yaml"
      And the output contains "`session_reap_age`"
      And the output contains "does not match pattern"

    # --degraded is the escape hatch for every fatal startup finding, this one
    # included: the violation is still reported, and the command runs.
    # Redrafted (owner, 2026-11-19): the finding's words are the pattern's.
    Scenario: Under --degraded a config value of the wrong type is warned about and the config loads
      Given an initialized ctxloom project
      And the project already has the file ".ctxloom/config.yaml":
        """
        schema_version: 8
        session_reap_age: 5
        """
      When Alice reads a section of the document:
        """
        ctxloom --degraded config show agents
        """
      Then the command succeeds
      And the output contains "`session_reap_age`"
      And the output contains "does not match pattern"

    # The refusal has to be USEFUL, not merely correct: a caller who guessed
    # wrong recovers from the message or not at all, so it names every section
    # that does exist.
    Scenario: An unknown section is refused and the real ones are named
      Given an initialized ctxloom project
      When Alice mistypes the section she wanted:
        """
        ctxloom config show nonsense
        """
      Then the command fails
      And the output contains "nonsense"
      And the output contains "config"
      And the output contains "engines"

    # A namespace that printed its own help on a misspelling and exited 0 is
    # this project's characteristic silent no-op wearing the CLI's dispatch as
    # a disguise: the caller's question is never answered and the exit status
    # says everything went fine.
    Scenario: A misspelled subcommand fails instead of printing help
      Given an initialized ctxloom project
      When I run "ctxloom config shwo"
      Then the command fails
      And the output contains "unknown command"
      And the output contains "shwo"

  Rule: Edit refuses to open an editor on a config that is not there

    `config edit` hands the file to $EDITOR, which is why its success path has
    no hermetic fixture (it is listed in completeness_test.go's excludedLeaves
    for exactly that reason, and the editor round trip is exercised where an
    editor can be faked — see cli/fragment.feature and cli/mcp.feature). What
    IS specifiable here is the guard in front of it: the command must not
    launch an editor on a path it has nothing to edit, and must name the
    command that creates one.

    # The positive half of this claim lives in the create scenarios above: a
    # scaffolded project genuinely HAS the file this refusal is about, so
    # "absent" here means absent, not unwritten-by-the-fixture.
    # Still pending (step 11): awaiting the git-free undo (owner, 2026-11-18).
    # The empty directory is refused `library-tree-not-in-git` before the
    # config is looked for; under the git-free ruling the library works in
    # any directory, and the undo unit that drops the refusal has not landed.
    @pending
    Scenario: Editing a project with no config says so and names the fix
      Given an empty project directory
      When Alice reaches for the editor before the project has a config:
        """
        ctxloom config edit
        """
      Then the command fails
      And the output contains "no config at"
      And the output contains "ctxloom init"
      And the file ".ctxloom/config.yaml" does not exist

  Rule: --raw shows only what the configuration's layers set

    `config show` gives the configuration in effect: the home's layer, the
    project's laid over it, then the environment's and the flags' overrides.
    `--raw` answers the other question, what the files themselves say: the
    two layers merged, and nothing a run adds over them.

    Scenario: --raw shows what the home and the project set, and no override
      # new: owner ruling 2026-11-17: `--raw` (GetConfig's SET view) is the
      # layers merged, home and project, nothing filled in; it was a copy of
      # the effective configuration.
      Given an initialized ctxloom project
      And the home already has the file ".ctxloom/library/config.yaml":
        """
        schema_version: 9
        editor:
          command: vim
        """
      And the project already has the file ".ctxloom/config.yaml":
        """
        schema_version: 9
        output:
          dir: notes/
        """
      When Alice reads what her configuration files say:
        """
        ctxloom --config-set sync.on_run=none config show --raw
        """
      Then the command succeeds
      And the output reports "config.document.editor.command.value" as "vim"
      And the output reports "config.document.output.dir.value" as "notes/"
      And the output does not contain "on_run"
