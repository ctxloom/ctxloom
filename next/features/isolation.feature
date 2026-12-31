@isolation
Feature: What an agent in a container can reach

  A container protects Alice from her own agents. Nearly every agent runs in
  one, her own workers at a terminal too. These rules say what goes through its
  wall. Where a role's agent runs is told by RUN-LIFE-006, that a container is
  made for one run by RUN-PLACE-006, and that a run's record is out of its
  reach by RUN-PLACE-003.

  One flag, for developing ctxloom itself, shows the agent ctxloom's own
  directory. All other scenarios are without it.

  Every agent in a container works in a worktree of its own, the person's own
  workers and orchestrators too, so "its project" in these rules is that worktree.

  Alice is the person. "amber-quiet-heron" is her own worker, "brisk-copper-moth"
  and "quiet-silver-fern" are children. The agent in a container is a stand-in
  that tries what it is told to; the container is a real one. "The machine" is
  what lies outside the container. Its way out is the proxy through which it
  connects. A scenario with the tag every-proxy is run once with each proxy that
  ctxloom has an adapter for.

  `[inferred]` stands where the owner has not yet confirmed the words of a rule.

  Background:
    Given an initialized ctxloom project under version control


  # ---- The wall ----

  # pending, for the scenarios: what is missing is found and said together by Containers::ready and before_start (unit tests of container-app
  # and of the command); the sentences wait for the start in a container, which they need to make a role that runs in one.
  @ISO-WALL-003 @pending
  Rule: A start in a container checks first that everything it needs is there; if anything is missing it is refused, naming all of it at once with what to do, and no container or network was made.

    Alice should not repair one thing only to be told of the next. Nothing is
    built or fetched for it unasked. A start does not try whether the wall holds:
    that is shown by ctxloom's own tests.

    @probe @every-container-runtime
    Scenario Outline: Everything that is missing is said at once
      # new: several things together, since each one alone is told by the rule that it belongs to.
      Given a role "developer" that runs in a container
      And <several things> are missing
      When Alice makes a one-off request in the role "developer", without a terminal
      Then it is refused, naming <several things>, each with what to do
      And no worktree, container or network was made, nothing was built or fetched, and no agent was started

      Examples:
        | several things                                                 |
        | the image, the program of the proxy, and the token             |
        | the container runtime and the token                            |
        | the image, and a fragment that the profile of the role names   |

    @probe @every-container-runtime
    Scenario: A child whose image is missing waits for it, and Alice is told how to mend it
      # from the owner's answer of 30 December. The child is opened before its start is made, so it cannot be as if it had never been.
      Given a role "developer" that runs in a container, and no image for its agents
      When an agent launches a child "brisk-copper-moth" in the role "developer" with the task "Add a test"
      Then no agent is started, and no image was built or fetched
      And the inbox and "ctxloom worker list" say that the image is missing, and name the command that builds it
      And the spawning agent is told the same
      When Alice builds the image, and runs "ctxloom worker resume brisk-copper-moth"
      Then its agent starts, and has been given "Add a test" once

  # ---- The image ----

  @ISO-IMAGE-001
  Rule: An agent's container has the tools of the project's dev container if it has one, unless the project says otherwise; else those that ctxloom brings.

    The agent needs the tools that the project is built with, and the project
    has said already which they are.

    @probe @every-container-runtime
    Scenario: A dev container that is neither a Dockerfile nor an image is refused by name
      # new: `[inferred]`. Its tools would be missing without a word.
      Given a project with a dev container that is made of several services
      When Alice builds the image
      Then it is refused, naming the services as what ctxloom does not take, and the setting for ctxloom's own image
