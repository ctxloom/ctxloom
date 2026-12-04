# world: base
# Ported from cli/clean.feature
# NOT ported: nothing.
Feature: clean — reclaiming this project's regenerable cache

  `ctxloom project clean` removes what a named command rebuilds and nothing else.
  Like every destroyer, it only reports until it is told --yes.

  Scenario: Without --yes, clean reports the cache it would remove and removes nothing
    Given an initialized ctxloom project
    And the project already has the file ".ctxloom/cache/context/assembled.md":
      """
      assembled context
      """
    When I run "ctxloom project clean"
    Then the command succeeds
    And the output contains ".ctxloom/cache/context"
    And the output contains "ctxloom project clean --yes"
    And the file ".ctxloom/cache/context/assembled.md" exists

  Scenario: With --yes, clean removes the cache it reported
    Given an initialized ctxloom project
    And the project already has the file ".ctxloom/cache/context/assembled.md":
      """
      assembled context
      """
    When I run "ctxloom project clean --yes"
    Then the command succeeds
    And the output contains ".ctxloom/cache/context"
    And the file ".ctxloom/cache/context/assembled.md" does not exist
