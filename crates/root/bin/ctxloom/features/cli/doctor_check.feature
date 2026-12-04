# world: base
# Ported from cli/auth.feature (rev f36e8dfb2): the exported-token scenario, which never reveals the value, and the one that no command stores a credential, as `doctor --check credentials`.
# NOT ported: the status text rows of cli/auth.feature, which doctor.feature's credentials rule says in the report's own words.
# new: the one health verb (owner rulings 2026-12-03, cli-ux-review F2): the
#   checks `auth status`, `manage check`, `manage hooks check` and
#   `container check` made are rows of `doctor` now, and `doctor --check <name>`
#   asks for one.
@doc
Feature: doctor --check — the one health verb, asked for one check at a time

  Covers: `ctxloom doctor --check <name>` and `--strict`.

  `--check <name>` reports the one check that is named, and a name that is no
  check is refused with the names there are. The credentials row is what
  `ctxloom auth status` was, the engine-wiring row what `manage check` was,
  and the container row what `container check` was: each is `doctor --check
  <name>` now, and the verbs they replace are gone. A `warn` is advisory and
  exits 0; under `--strict` it refuses (48) as a `fail` does, after the whole
  report.

  Background:
    Given the environment variable "CLAUDE_CODE_OAUTH_TOKEN" is set to ""
    And the environment variable "ANTHROPIC_API_KEY" is set to ""

  Rule: One check by name, and only that one

    Scenario: --check reports that one check and no other
      Given an initialized ctxloom project
      When I run "ctxloom --format json doctor --check credentials"
      Then the command succeeds
      And the output reports "checks" having "1" entries
      And the JSON output array "checks" contains an object whose "check" is "credentials" and whose "status" is "warn"
      And the output does not contain "git-identity"

    Scenario: A name that is no check is refused, and the checks are named
      Given an initialized ctxloom project
      When I run "ctxloom doctor --check nope"
      Then the command fails
      And the output contains "credentials"
      And the output contains "engine-wiring"

    # THE SECRET MUST APPEAR IN NO OUTPUT: a report that echoed the value it
    # found would leak the credential into logs and transcripts, silently.
    Scenario: An exported token is reported present without revealing it
      Given an initialized ctxloom project
      And the environment variable "CLAUDE_CODE_OAUTH_TOKEN" is set to "sk-ant-oat01-acceptance-fixture-not-real"
      When I run "ctxloom --format json doctor --check credentials"
      Then the command succeeds
      And the JSON output array "checks" contains an object whose "check" is "credentials" and whose "status" is "ok"
      And the output does not contain "sk-ant-oat01-acceptance-fixture-not-real"

    # Anthropic does not allow a third party to collect, store or intermediate
    # Claude.ai credentials, so there is no command that hands ctxloom one.
    Scenario: ctxloom takes no credential: there is no auth command
      Given an initialized ctxloom project
      When I run "ctxloom auth set --engine claude-code --mode token"
      Then the command fails
      And the output contains "unknown command"
      And exactly 0 home files match ".ctxloom/auth/*"

  Rule: The rows that were verbs of their own

    Scenario: The engine-wiring row names what ctxloom has wired into each engine's files
      Given an initialized ctxloom project
      When I run "ctxloom --format json doctor --check engine-wiring"
      Then the command succeeds
      And the JSON output array "checks" contains an object whose "check" is "engine-wiring" and whose "status" is "info"
      And the output contains "claude-code: settings"

    Scenario: The container row says whether containerized agents can launch here
      Given an initialized ctxloom project
      When I run "ctxloom --format text doctor --check container"
      Then the command succeeds
      And the output contains "containerized agents"

  Rule: --strict fails on a warning, after the whole report

    Scenario: A warning exits 48 under --strict
      Given an initialized ctxloom project
      When I run "ctxloom --format text doctor --strict"
      Then the command exits with code 48
      And the output contains "[warn] credentials"
      And the output contains "engine-ingestion"

    Scenario: Without --strict the same warning exits 0
      Given an initialized ctxloom project
      When I run "ctxloom --format text doctor"
      Then the command succeeds
      And the output contains "[warn] credentials"
