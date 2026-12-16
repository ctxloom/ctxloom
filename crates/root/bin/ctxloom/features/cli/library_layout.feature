# world: base
# NOT ported: nothing; new (D-layout and D-secrets, owner 2026-12-12).

@doc
Feature: library layout — the home library is a directory of its own, a repository ctxloom owns, and its MCP secrets are in an overlay

  The home's own bundles, config, remotes and lock are in `<home>/library`
  (D-layout), beside the store, the daemon's state, the sessions and the keys,
  none of which is in it. It is a git repository ctxloom made and marked as its
  own, so each write is a commit with its request as a trailer, and `ctxloom
  library migrate` moves a home that still has them at its root, keeping the
  originals whole. An MCP server's secret values are in `library/secrets/`,
  private and untracked, and the committed file holds references (D-secrets).

  Rule: A home that still holds its library at its root is refused until it is migrated

    The home's config is the exception (owner 2026-12-16): a config still at the
    root is read there, as it is, and a write puts it in the library. Every other
    library file at the root is refused.

    Scenario: A command that reads the home's library says which verb moves it
      # new: D-layout. A library file that moved must never be read as absent.
      Given an initialized ctxloom project
      And the home keeps its library files at its root, as before the library directory
      And the home keeps a lock at its root, as before the library directory
      When I run "ctxloom bundle list"
      Then the command fails
      And the output contains "ctxloom library migrate"

    Scenario Outline: A home entry point with no project refuses an unmigrated home and names the verb
      # new: D-layout. One layout: the old place is never read, and a home that moved is never read as empty.
      Given an empty project directory that is a git repository
      And the home keeps its library files at its root, as before the library directory
      And the home keeps a lock at its root, as before the library directory
      When I run "<command>"
      Then the command fails
      And the output contains "ctxloom library migrate"
      And the home's file ".ctxloom/library" does not exist

      Examples:
        | command                                         |
        | ctxloom bundle list                             |
        | ctxloom config show --format json               |
        | ctxloom remote list                             |
        | ctxloom profile list                            |
        | ctxloom agent list                              |
        | ctxloom search anything                         |
        | ctxloom deps list                               |
        | ctxloom doctor                                  |
        | ctxloom bundle list --format json               |

    Scenario: A home whose only old file is its config is read and served, not refused
      # new: upcast on read, owner 2026-12-16. Nothing is moved or made by a read.
      Given an initialized ctxloom project
      And the home keeps only its config at its root, as before the library directory
      When I run "ctxloom config show --format json"
      Then the command succeeds
      And the home's file ".ctxloom/config.yaml" exists
      And the home's file ".ctxloom/library" does not exist

    Scenario: A migration completes a library that is only a config written since
      # new: "migrate completes it", owner 2026-12-16. The library's config wins; the root's is kept.
      Given an initialized ctxloom project
      And the home keeps only its config at its root, as before the library directory
      And the home library holds only a config of its own, written since
      When I run "ctxloom library migrate"
      Then the command succeeds
      And the home's file ".ctxloom/library/config.yaml" contains "written since"
      And the home's file ".ctxloom/library/state/checkout" contains "OLD-ROOT-HARP"
      And the home's file ".ctxloom/library-pre-migrate/config.yaml" exists
      And the home's file ".ctxloom/config.yaml" does not exist
      And the home library is a repository of ctxloom's own

    Scenario: A migrated tree keeps its identity, so its stream continues
      # new: D-layout. The tree's harp is in state/checkout and moves with it.
      Given an initialized ctxloom project
      And the home keeps its library files at its root, as before the library directory
      And the home's tree has the identity "CHECKOUT-HARP-BEFORE"
      When I run "ctxloom library migrate"
      Then the command succeeds
      And the home's file ".ctxloom/library/state/checkout" contains "CHECKOUT-HARP-BEFORE"

    Scenario: The migration moves the library, keeps the originals whole and splits the secrets out
      # new: D-layout, D-secrets, and the way back.
      Given an initialized ctxloom project
      And the home keeps its library files at its root, as before the library directory
      And the home's MCP server "docs" holds the inline header secret "SECRET-HEADER-VALUE"
      When I run "ctxloom library migrate"
      Then the command succeeds
      And the home's file ".ctxloom/library/config.yaml" exists
      And the home's file ".ctxloom/config.yaml" does not exist
      And the home's file ".ctxloom/library-pre-migrate/MIGRATED" exists
      And the home library's file "secrets/demo/docs.yaml" is private and holds "SECRET-HEADER-VALUE"
      And no file of the home library holds "SECRET-HEADER-VALUE" but its secrets overlay
      When I run "ctxloom bundle list"
      Then the command succeeds

    Scenario: A home already migrated is said to be, and left as it is
      # new: the migration is run twice without harm.
      Given an initialized ctxloom project
      When I run "ctxloom library migrate"
      Then the command succeeds
      And the output contains "already"

  Rule: The home library is a repository ctxloom owns, and each write is a commit

    Scenario: A write to the home library is a commit with its request, and its bytes are readable from it
      # new: S6, ruling R-commits: commits only in a repository ctxloom made.
      Given an initialized ctxloom project
      And the home keeps its library files at its root, as before the library directory
      When I run "ctxloom library migrate"
      Then the command succeeds
      When I run "ctxloom agent create reviewer --engine claude-code --home"
      Then the command succeeds
      And the home library is a repository of ctxloom's own
      And the home library's last commit carries a "Ctxloom-Request" trailer
      When I run "ctxloom test library-events --home --content --format json"
      Then the output contains "reviewer"
