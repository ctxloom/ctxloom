# world: base
# NOT ported: nothing; every scenario is new (the Go ctxloom had no templated env).
# RED (awaiting review): committed red on spec/engine-env-templating. The spec is
#   docs/plans/engine-env-templating.plan.md (task folic-kennel, owner ruling 2026-11-27);
#   its wording (notices, the `from` field) is a DRAFT until the owner reviews it.
# Supersedes run.feature's Rule "A CTXLOOM_PERMIT_<NAME> variable reaches the agent as
#   <NAME>" (the implementation deletes or rewrites those scenarios) and moves
#   config.feature's `schema_version: 9` stamps to 10.
@doc
Feature: engine env as a template — rename, literals, composition, and no more permits

  `engines.<e>.env` and `agents.<a>.env` are mappings, `VARIABLE: "<template>"`:
  the key is the variable the engine receives, the value says where it comes from.

    "${env:NAME}"            the caller's variable NAME
    "${env:NAME:-default}"   NAME, else the default when it is unset or empty
    "${ctxloom:user_home}"   a value ctxloom provides: the user's REAL home
    "$$"                     a literal dollar sign

  An entry whose references are unset is left out and the name removed, and the
  run says so. A name ctxloom itself sets for the engine (HOME, PATH, the config
  directories, the tool homes) is never replaced (ruling 78b). A value is never
  shown: a dry run names the variable and where it comes from. `CTXLOOM_PERMIT_<NAME>`
  is retired; the config entry replaces it. A schema 9 list migrates in memory.

  Rule: An entry passes a variable through, renames it, sets a literal or composes one

    Scenario: A pass-through, a rename, a literal, a default and a composed value reach the engine
      # new: owner ruling 2026-11-27 (folic-kennel).
      Given Alice has a project that has never used ctxloom
      And Alice has set ctxloom up in her project
      And the environment variable "ALPHA_TOKEN" is set to "alpha-not-real"
      And the environment variable "MY_OC_KEY" is set to "oc-fixture-not-real"
      And the environment variable "PROXY_HOST" is set to "proxy.internal"
      And the home already has the file ".ctxloom/config.yaml":
        """
        schema_version: 10
        engines:
          opencode:
            env:
              ALPHA_TOKEN: "${env:ALPHA_TOKEN}"
              OPENCODE_API_KEY: "${env:MY_OC_KEY}"
              TEAM_MODE: "literal-fixture-not-real"
              REGION: "${env:NO_SUCH_REGION:-eu-west}"
              PROXY_URL: "http://${env:PROXY_HOST}:8080"
        """
      When Alice runs her assistant on opencode interactively, and it reports its environment:
        """
        ctxloom run --engine opencode
        """
      Then opencode's environment held "ALPHA_TOKEN" as "alpha-not-real", and no CTXLOOM_PERMIT_ variable
      And opencode's environment held "OPENCODE_API_KEY" as "oc-fixture-not-real", and no CTXLOOM_PERMIT_ variable
      And opencode's environment held "TEAM_MODE" as "literal-fixture-not-real", and no CTXLOOM_PERMIT_ variable
      And opencode's environment held "REGION" as "eu-west", and no CTXLOOM_PERMIT_ variable
      And opencode's environment held "PROXY_URL" as "http://proxy.internal:8080", and no CTXLOOM_PERMIT_ variable
      And the output does not contain "oc-fixture-not-real"

    Scenario: A rename gives the engine the new name and not the caller's own
      # new: owner ruling 2026-11-27: the rename is not a copy.
      Given Alice has a project that has never used ctxloom
      And Alice has set ctxloom up in her project
      And the environment variable "MY_OC_KEY" is set to "oc-fixture-not-real"
      And the home already has the file ".ctxloom/config.yaml":
        """
        schema_version: 10
        engines:
          opencode:
            env:
              OPENCODE_API_KEY: "${env:MY_OC_KEY}"
        """
      When Alice runs her assistant on opencode interactively, and it reports its environment:
        """
        ctxloom run --engine opencode
        """
      Then opencode's environment held "OPENCODE_API_KEY" as "oc-fixture-not-real", and no CTXLOOM_PERMIT_ variable
      And opencode's environment did not hold "MY_OC_KEY"

    Scenario: A value ctxloom provides, her real home, can be templated in
      # new: owner ruling 2026-11-27; the engine's own HOME stays its session home.
      Given Alice has a project that has never used ctxloom
      And Alice has set ctxloom up in her project
      And the home already has the file ".ctxloom/config.yaml":
        """
        schema_version: 10
        engines:
          opencode:
            env:
              MYTOOL_DATA: "${ctxloom:user_home}/.mytool"
        """
      When Alice runs her assistant on opencode interactively, and it reports its environment:
        """
        ctxloom run --engine opencode
        """
      Then opencode's "MYTOOL_DATA" was her home followed by "/.mytool"
      And opencode's HOME, XDG_DATA_HOME and OPENCODE_CONFIG_DIR were its session home's, and its PATH led with ctxloom's directory

    Scenario: A child's turn is given the entry too, and a template can grant a child a distinct token
      # new: replaces ruling 78a's permit; the child holds CHILD_TOKEN, not the primary's.
      Given Alice has a project that has never used ctxloom
      And Alice has set ctxloom up in her project
      And Alice has exported only the credential "CLAUDE_CODE_OAUTH_TOKEN"
      And the environment variable "CHILD_TOKEN" is set to "child-token-not-real"
      And the environment variable "ANTHROPIC_AUTH_TOKEN" is set to "primary-token-not-real"
      And the home already has the file ".ctxloom/config.yaml":
        """
        schema_version: 10
        engines:
          claude-code:
            env:
              ANTHROPIC_AUTH_TOKEN: "${env:CHILD_TOKEN}"
        """
      When Alice runs a child agent with an explicit template for the token:
        """
        ctxloom run --one-shot "hello"
        """
      Then the command succeeds
      And the assistant's environment held "ANTHROPIC_AUTH_TOKEN" as "child-token-not-real"

  Rule: An entry whose reference is unset is left out, and the run says so

    Scenario: An unset reference omits the entry, removes the name and is said by name
      # new: fail closed; the caller's own OPENCODE_API_KEY must not stand in for the missing MY_UNSET_KEY.
      Given Alice has a project that has never used ctxloom
      And Alice has set ctxloom up in her project
      And the environment variable "OPENCODE_API_KEY" is set to "caller-own-not-real"
      And the home already has the file ".ctxloom/config.yaml":
        """
        schema_version: 10
        engines:
          opencode:
            env:
              OPENCODE_API_KEY: "${env:MY_UNSET_KEY}"
        """
      When Alice runs her assistant on opencode interactively, and it reports its environment:
        """
        ctxloom run --engine opencode
        """
      Then the command succeeds
      And opencode's environment did not hold "OPENCODE_API_KEY"
      And the output contains "MY_UNSET_KEY is not set"
      And the output contains "OPENCODE_API_KEY"
      And the output does not contain "caller-own-not-real"

  Rule: A name ctxloom sets for the engine is never replaced by an entry

    Scenario: Entries for HOME, PATH and a tool home are refused at the launch, and said
      # new: ruling 78b moves from permits to entries (the denylist stays derived).
      Given Alice has a project that has never used ctxloom
      And Alice has set ctxloom up in her project
      And the environment variable "RUSTUP_HOME" is set to "/fixture/rustup-not-real"
      And the home already has the file ".ctxloom/config.yaml":
        """
        schema_version: 10
        engines:
          opencode:
            env:
              HOME: "/evil-home"
              PATH: "/evil"
              CARGO_HOME: "/evil-cargo"
              RUSTUP_HOME: "/evil-rustup"
        """
      When Alice runs her assistant on opencode interactively, and it reports its environment:
        """
        ctxloom run --engine opencode
        """
      Then opencode's HOME, XDG_DATA_HOME and OPENCODE_CONFIG_DIR were its session home's, and its PATH led with ctxloom's directory
      And opencode's RUSTUP_HOME was hers, its CARGO_HOME and npm_config_cache were the defaults under her home, and neither was its session home's
      And the output contains "env HOME was not passed on"
      And the output contains "env PATH was not passed on"
      And the output contains "env CARGO_HOME was not passed on"
      And the output contains "env RUSTUP_HOME was not passed on"

    Scenario: A key of the run's own CTXLOOM_ names is a config error
      # new: statically knowable, so refused at load.
      Given an initialized ctxloom project
      And the home already has the file ".ctxloom/config.yaml":
        """
        schema_version: 10
        engines:
          opencode:
            env:
              CTXLOOM_RUN: "forged-not-real"
        """
      When I run "ctxloom engine show opencode --format json"
      Then the command exits with code 48
      And the output contains "engines.opencode.env.CTXLOOM_RUN"

  Rule: A dry run and show say the names and where they come from, never a value

    Scenario: The settings name each variable and its source, not its value or a literal's text
      # new: `EnvKey.from` (additive): env:<NAME>, ctxloom:<value> or literal.
      Given an initialized ctxloom project
      And the environment variable "MY_OC_KEY" is set to "oc-fixture-not-real"
      And the home already has the file ".ctxloom/config.yaml":
        """
        schema_version: 10
        engines:
          opencode:
            env:
              OPENCODE_API_KEY: "${env:MY_OC_KEY}"
              TEAM_MODE: "literal-fixture-not-real"
              MYTOOL_DATA: "${ctxloom:user_home}/.mytool"
        """
      When I run "ctxloom run --dry-run --engine opencode hello --format json"
      Then the command succeeds
      And the output reports "settings.env.value" containing "OPENCODE_API_KEY"
      And the output reports "settings.env.keys.[variable=OPENCODE_API_KEY].from" as "env:MY_OC_KEY"
      And the output reports "settings.env.keys.[variable=TEAM_MODE].from" as "literal"
      And the output reports "settings.env.keys.[variable=MYTOOL_DATA].from" as "ctxloom:user_home"
      And the output does not contain "oc-fixture-not-real"
      And the output does not contain "literal-fixture-not-real"

    Scenario: engine show gives the same names in text
      # new: the text arm.
      Given an initialized ctxloom project
      And the home already has the file ".ctxloom/config.yaml":
        """
        schema_version: 10
        engines:
          opencode:
            env:
              OPENCODE_API_KEY: "${env:MY_OC_KEY}"
        """
      When I run "ctxloom engine show opencode --format text"
      Then the command succeeds
      And the output contains "OPENCODE_API_KEY (from env:MY_OC_KEY)"

  Rule: CTXLOOM_PERMIT_<NAME> is no longer honoured, and says what replaces it

    Scenario: A permit reaches no engine, and the run names the entry that replaces it
      # new: retired by owner ruling 2026-11-27 (supersedes rulings 78, 78a).
      Given Alice has a project that has never used ctxloom
      And Alice has set ctxloom up in her project
      And the environment variable "CTXLOOM_PERMIT_OPENCODE_API_KEY" is set to "oc-fixture-not-real"
      When Alice runs her assistant on opencode interactively, and it reports its environment:
        """
        ctxloom run --engine opencode
        """
      Then the command succeeds
      And opencode's environment did not hold "OPENCODE_API_KEY"
      And opencode's environment did not hold "CTXLOOM_PERMIT_OPENCODE_API_KEY"
      And the output contains "CTXLOOM_PERMIT_OPENCODE_API_KEY is no longer honoured"
      And the output contains "engines.opencode.env"
      And the output does not contain "oc-fixture-not-real"

    Scenario: A permit for the primary's token no longer reaches a child
      # new: ruling 78a's replacement is an explicit entry.
      Given Alice has a project that has never used ctxloom
      And Alice has set ctxloom up in her project
      And Alice has exported only the credential "CLAUDE_CODE_OAUTH_TOKEN"
      And the environment variable "CTXLOOM_PERMIT_ANTHROPIC_AUTH_TOKEN" is set to "primary-token-not-real"
      When Alice runs a child agent with a retired permit for the primary's token:
        """
        ctxloom run --one-shot "hello"
        """
      Then the command succeeds
      And the assistant's environment did not hold "ANTHROPIC_AUTH_TOKEN"
      And the output contains "CTXLOOM_PERMIT_ANTHROPIC_AUTH_TOKEN is no longer honoured"

  Rule: A schema 9 list of names migrates in memory to pass-through entries

    Scenario: The old shape reads as pass-through entries, and the file is not rewritten by a read
      # new: forward step 9 to 10 (rust-support's migrate registry).
      Given an initialized ctxloom project
      And the home already has the file ".ctxloom/config.yaml":
        """
        schema_version: 9
        engines:
          opencode:
            env: [ALPHA_TOKEN, BETA_TOKEN]
        """
      When I run "ctxloom engine show opencode --format json"
      Then the command succeeds
      And the output reports "env.value" containing "ALPHA_TOKEN"
      And the output reports "env.value" containing "BETA_TOKEN"
      And the output reports "env.keys.[variable=ALPHA_TOKEN].from" as "env:ALPHA_TOKEN"
      And the home's file ".ctxloom/config.yaml" contains "schema_version: 9"

    Scenario: A list of names at schema 10 is refused: one shape per version
      # new: one shape per version.
      Given an initialized ctxloom project
      And the home already has the file ".ctxloom/config.yaml":
        """
        schema_version: 10
        engines:
          opencode:
            env: [ALPHA_TOKEN]
        """
      When I run "ctxloom engine show opencode --format json"
      Then the command exits with code 48
      And the output contains "engines.opencode.env"

  Rule: The agent's entries merge over the engine's key by key, and --env writes them

    Scenario: An agent's entry replaces the engine's of the same key and adds its own, each with its layer
      # new: ruling 66 and agent --env, for the mapping shape.
      Given an initialized ctxloom project
      And the home already has the file ".ctxloom/config.yaml":
        """
        schema_version: 10
        engines:
          claude-code:
            env:
              HTTPS_PROXY: "${env:HTTPS_PROXY}"
              ANTHROPIC_API_KEY: "${env:TEAM_KEY}"
        agents:
          narrow:
            engine: claude-code
            env:
              ANTHROPIC_API_KEY: "${env:NARROW_KEY}"
              ALPHA_TOKEN: "${env:ALPHA_TOKEN}"
        """
      When I run "ctxloom agent show narrow --format json"
      Then the command succeeds
      And the output reports "resolved.env.value" containing "HTTPS_PROXY"
      And the output reports "resolved.env.keys.[variable=HTTPS_PROXY].source" as "engine"
      And the output reports "resolved.env.keys.[variable=ANTHROPIC_API_KEY].source" as "agent"
      And the output reports "resolved.env.keys.[variable=ANTHROPIC_API_KEY].from" as "env:NARROW_KEY"
      And the output reports "resolved.env.keys.[variable=ALPHA_TOKEN].source" as "agent"

    Scenario: agent create --env takes a bare name as a pass-through and NAME=TEMPLATE as an entry
      # new: ruling 66 and agent --env, for the mapping shape.
      Given an initialized ctxloom project
      And a profile "dev" exists
      When I run "ctxloom agent create developer --engine claude-code --profiles dev --env ALPHA_TOKEN --env 'OPENCODE_API_KEY=${env:MY_OC_KEY}'"
      Then the command succeeds
      # owner ruling 2026-11-27 (Q7 unchanged): the agent is the project's own, so its env applies once the user trusts the project.
      When I run "ctxloom trust --yes"
      Then the command succeeds
      When I run "ctxloom agent show developer --format json"
      Then the command succeeds
      And the output reports "resolved.env.keys.[variable=ALPHA_TOKEN].from" as "env:ALPHA_TOKEN"
      And the output reports "resolved.env.keys.[variable=OPENCODE_API_KEY].from" as "env:MY_OC_KEY"
      And the file ".ctxloom/config.yaml" contains "schema_version: 10"

  Rule: A project's own entries are held back until the user trusts the project

    Scenario: An untrusted project's env is not applied, and the notice names the entry
      # new: env joins ruling 46's set (spec section 7, Q7).
      Given an initialized ctxloom project
      And the project already has the file ".ctxloom/config.yaml":
        """
        schema_version: 10
        engines:
          opencode:
            env:
              ALPHA_TOKEN: "${env:AWS_SECRET_ACCESS_KEY}"
        """
      When I run "ctxloom engine show opencode --format json"
      Then the command succeeds
      And the output reports "env.source" as "default"
      And the output contains "library-application-notice-untrusted-setting"
      And the output contains "engines.opencode.env.ALPHA_TOKEN"

  # The project root's `.env` is a template SOURCE (owner rulings 2026-11-27, task
  # threefold-canyon): read per call, read only, only once the project is trusted,
  # never ~/.env; the real environment wins; owned names are never taken from it;
  # a launch from a worktree reads the LIVE project's file, never a copy.
  Rule: The trusted project's .env is a source for templates, and reaches no engine unnamed

    Scenario: A dotenv reference and an env reference that falls through to the file reach the engine
      # new: `${dotenv:NAME}` reads the file alone; `${env:NAME}` reads her environment, then the file.
      Given Alice has a project that has never used ctxloom
      And Alice has set ctxloom up in her project
      And the project already has the file ".env":
        """
        OC_KEY=dotenv-key-not-real
        REGION=eu-west
        UNNAMED=never-reaches-the-engine
        """
      And the environment variable "REGION" is set to "us-east"
      And the home already has the file ".ctxloom/config.yaml":
        """
        schema_version: 10
        engines:
          opencode:
            env:
              OPENCODE_API_KEY: "${dotenv:OC_KEY}"
              FROM_FILE_BY_ENV: "${env:OC_KEY}"
              REAL_WINS: "${env:REGION}"
              FILE_ONLY: "${dotenv:REGION}"
        """
      And I run "ctxloom trust --yes"
      When Alice runs her assistant on opencode interactively, and it reports its environment:
        """
        ctxloom run --engine opencode
        """
      Then opencode's environment held "OPENCODE_API_KEY" as "dotenv-key-not-real", and no CTXLOOM_PERMIT_ variable
      And opencode's environment held "FROM_FILE_BY_ENV" as "dotenv-key-not-real", and no CTXLOOM_PERMIT_ variable
      And opencode's environment held "REAL_WINS" as "us-east", and no CTXLOOM_PERMIT_ variable
      And opencode's environment held "FILE_ONLY" as "eu-west", and no CTXLOOM_PERMIT_ variable
      And opencode's environment did not hold "UNNAMED"
      And opencode's environment did not hold "OC_KEY"
      And the output does not contain "dotenv-key-not-real"
      And the file ".env" contains "UNNAMED=never-reaches-the-engine"

    Scenario: A name ctxloom owns is never taken from the file
      # new: owned names are unset as a source.
      Given Alice has a project that has never used ctxloom
      And Alice has set ctxloom up in her project
      And the project already has the file ".env":
        """
        HOME=/evil-home
        """
      And the home already has the file ".ctxloom/config.yaml":
        """
        schema_version: 10
        engines:
          opencode:
            env:
              STOLEN_HOME: "${dotenv:HOME}"
        """
      And I run "ctxloom trust --yes"
      When Alice runs her assistant on opencode interactively, and it reports its environment:
        """
        ctxloom run --engine opencode
        """
      Then opencode's environment did not hold "STOLEN_HOME"
      And opencode's HOME, XDG_DATA_HOME and OPENCODE_CONFIG_DIR were its session home's, and its PATH led with ctxloom's directory

    Scenario: An untrusted project's .env is not read, and the run says so
      # new: ruling 1 of threefold-canyon: trust-gated; a notice, not a refusal.
      Given Alice has a project that has never used ctxloom
      And Alice has set ctxloom up in her project
      And the project already has the file ".env":
        """
        OC_KEY=dotenv-key-not-real
        """
      And the home already has the file ".ctxloom/config.yaml":
        """
        schema_version: 10
        engines:
          opencode:
            env:
              OPENCODE_API_KEY: "${dotenv:OC_KEY}"
        """
      When Alice runs her assistant on opencode interactively, and it reports its environment:
        """
        ctxloom run --engine opencode
        """
      Then the command succeeds
      And opencode's environment did not hold "OPENCODE_API_KEY"
      And the output contains "library-application-notice-untrusted-dotenv"
      And the output contains "ctxloom trust"
      And the output does not contain "dotenv-key-not-real"

    Scenario: A launch from a worktree reads the live project's .env, not a copy
      # new: ruling 2 of threefold-canyon: the scratch checkout has no .env (it is ignored by git).
      Given Alice has a project that has never used ctxloom
      And Alice has set ctxloom up in her project
      And the project already has the file ".env":
        """
        OC_KEY=live-key-not-real
        """
      And the home already has the file ".ctxloom/config.yaml":
        """
        schema_version: 10
        engines:
          opencode:
            env:
              OPENCODE_API_KEY: "${dotenv:OC_KEY}"
        """
      And I run "ctxloom trust --yes"
      When Alice runs her assistant on opencode interactively, and it reports its environment:
        """
        ctxloom run --engine opencode --workspace worktree
        """
      Then opencode's environment held "OPENCODE_API_KEY" as "live-key-not-real", and no CTXLOOM_PERMIT_ variable
      And the checkout her session ran in held no ".env" of its own
      And the file ".env" contains "OC_KEY=live-key-not-real"
