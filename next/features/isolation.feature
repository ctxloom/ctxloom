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

  @ISO-WALL-003
  Rule: If the wall does not hold on this machine, no agent is started in a container, and the refusal says what was reached.

    `[inferred]` Runtimes and their versions differ, so the wall is tried from
    inside at each start and not taken from a list. A start makes a few attempts;
    "ctxloom container check" makes all of them, without an agent.

    @probe @every-container-runtime
    Scenario Outline: The check says whether the wall holds
      # new: a check that could not have failed must not pass; so it is also made once without the wall.
      Given a container runtime whose wall <holds or not>
      When I run "ctxloom container check"
      Then it says that <what it says>

      Examples:
        | holds or not                                                    | what it says                                         |
        | holds                                                           | the wall holds, and how many attempts were refused   |
        | leaves an address of the machine open to containers             | the wall does not hold, and what was reached         |
        | cannot be judged, as nothing is reached without the wall either | the check proves nothing, and containers are refused |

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
