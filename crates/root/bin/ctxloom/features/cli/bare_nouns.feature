# world: base
# NOT ported: nothing; every scenario is new (cli-ux-review F5, owner rulings 2026-12-03).
@doc
Feature: a bare noun — it lists, or prints its usage, the same with or without a global flag

  Covers: every group of the command line asked for with no verb.

  A group that has a `list` verb runs it when it is bare (`ctxloom session` is
  `ctxloom session list`, `ctxloom project` is `ctxloom project list`). A group
  that has none prints its usage and succeeds. Neither depends on a global flag
  given beside it: clap's own help-when-empty fires only for a line with no
  argument at all, so `ctxloom project key --format text` once reached the
  command and was refused as no command of its crate.

  Rule: A bare group with no list verb prints its usage, flag or no flag

    Scenario Outline: The usage is printed whatever global flag is given
      # new: cli-ux-review F5, `key --format text` failed with key-cli-no-such-command (48).
      Given an initialized ctxloom project
      When I run "ctxloom <line>"
      Then the command succeeds
      And the output contains "Usage:"
      And the output contains "<verb>"

      Examples:
        | line                         | verb   |
        | project key                  | export |
        | project key --format text    | export |
        | project key --format json    | export |
        | --format text project key    | import |
        | daemon                       | status |
        | store                        | export |
        | store --format text          | export |
        | daemon --format text         | status |

  Rule: A bare group with a list verb runs it, flag or no flag

    Scenario Outline: A bare noun lists
      # new: every bare noun lists, and none is a silent success.
      Given an initialized ctxloom project
      When I run "ctxloom <line>"
      Then the command succeeds
      And the output does not contain "Usage:"
      And the output contains "<lists>"

      # An empty list says so in its own words: `[]` is the list a list
      # response always writes, and each text list names what it lacks.
      Examples:
        | line                         | lists                  |
        | session --format json        | []                     |
        | session --format text        | (no sessions)          |
        | project --format json        | []                     |
        | project --format text        | No project is trusted. |
        | remote --format json         | []                     |
        | profile --format text        | No profiles defined.   |
