@agents
Feature: What the program of an agent makes of its role

  A role is written once and used by several programs. These rules say what
  holds where a program cannot take all of it, or brings something of its own.
  What an agent is told and when, how it asks, and how it is stopped are other
  rules; their scenarios tagged every-agent are run with each program.

  Alice is the person. Where programs differ, the scenario names the ability.

  Background:
    Given an initialized ctxloom project

  # pending: the adapter's answer for each item (engine-ports `Carried`, engine-claude `carry`) is built and tested beside this file; these scenarios start a worker from a role, which needs the role's items collected into the start (Library step 3). The effort row is the role's start path, not an item.
  @AGENT-CARRY-001 @pending
  Rule: What a role brings and its agent's program cannot take is named at the start and in the role's list, with the reason.

    An agent that lacks a hook does not know it, and neither would Alice. A
    hook that can forbid something is AGENT-GUARD-001's.

    Scenario Outline: The start names the one thing that the program cannot take, and the rest is given
      # new: one row for each kind that a program is known not to take, and both who can start a worker.
      Given a role "developer" with the fragment "naming" and <an item>, whose program <cannot take it>
      When <somebody starts> a worker in the role "developer"
      Then <who> is told that <an item> is not given, and why
      And the new agent was given "naming", and not <an item>
      And "ctxloom role show developer" lists <an item> as not taken by the program, with the same reason

      Examples:
        | an item                                    | cannot take it                                 | somebody starts              | who              |
        | a hook "tidy" at the end of a conversation | has no such hook                               | an orchestrator starts       | the orchestrator |
        | the effort "high"                          | does not know that effort for the role's model | Alice, at a terminal, starts | Alice            |

    @probe @every-agent
    Scenario: A real program has what the role's list says it was given
      # new: the adapter's list is compared with what the program itself reports, not with what the agent says of itself.
      Given a role "developer" that brings a command, a skill, a server and a hook after a shell command
      When a child in the role "developer" is started and runs a shell command
      Then the commands, skills and servers that its program reports are those that "ctxloom role show developer" lists as given
      And the hook has run once

  # pending: `judge_guards` and the setting `guards.allow-lost-for` are built and tested beside this file; these scenarios need the role's hooks handed to the start, which is Library step 3's.
  @AGENT-GUARD-001 @pending
  Rule: If an agent's program cannot take a hook that can forbid something, the start is refused, naming the hook and the program, unless Alice's own settings allow it for that role.

    Whoever wrote such a hook relies on it. One that is silently missing is
    worse than a role that does not start.

    Scenario Outline: A role with a guard that its program cannot take
      # new: from the owner's answer. The yes counts for the role that it names, and only from Alice's own settings.
      Given a role "developer" with a hook "no-push" that can forbid what the agent asks for, and whose program has no such hook
      And <who allows it>
      When an orchestrator launches a child in the role "developer"
      Then <what follows>

      Examples:
        | who allows it                                                             | what follows                                                             |
        | nobody allows it                                                          | it is refused, naming "no-push", the program and the setting             |
        | Alice's own settings allow it for the role "reviewer"                     | it is refused, naming "no-push", the program and the setting             |
        | the settings of the project, which Alice trusts, allow it for "developer" | it is refused, naming "no-push", the program and the setting             |
        | Alice's own settings allow it for the role "developer"                    | the child runs, and its orchestrator is told that "no-push" is not given |

  # pending: the program's switch (`Engine::without_project_settings`, Claude's `--setting-sources user`) and `ProjectSwitch::needed` are built and tried with the real program; `@probe` scenarios need a real program and the start needs the project's trust in its order, which `Role` does not carry yet.
  @AGENT-TRUST-001 @pending
  Rule: In a project that Alice has not trusted, an agent's program does not run what the project's own files would have it run, and the start says so.

    Every program reads settings from the project's folder by itself. Without
    this, a cloned project would act before anybody agreed. Instruction files
    are text and are read. How Alice agrees is SET-TRUST-001's.

    @probe @every-agent
    Scenario Outline: A cloned project's own settings for the program run nothing until Alice agrees
      # new: both sides of the yes for each kind, so that a thing that could never run is noticed.
      Given a cloned project that Alice <has or has not> trusted, whose settings for the program bring <a thing>, and whose instruction file says "be kind"
      When an agent of that program is started there
      Then <a thing> <was or was not> run
      And the agent has the text "be kind"
      And the start <says or does not say> that the project's settings for the program are left out

      Examples:
        | has or has not | a thing                                 | was or was not | says or does not say |
        | has not        | a server                                | was not        | says                 |
        | has            | a server                                | was            | does not say         |
        | has not        | a hook or a plugin that runs at a start | was not        | says                 |
        | has            | a hook or a plugin that runs at a start | was            | does not say         |

  # pending: the worker's home has her plugins (`Claude::with_person_plugins`, tested beside this file, and tried with the real program in a throwaway home); `@probe` scenarios need a real program and a plugin installed by it.
  @AGENT-PLUGIN-001 @pending
  Rule: The plugins that Alice has set up for herself in an agent's program are there for every worker of that program, and what she has answered about one is not asked again.

    The program goes on finding, installing and asking. Each worker has a home
    of its own, and Alice should not notice it. This is for programs that have
    plugins of a person's own.

    @probe
    Scenario: Two workers in two worktrees have the plugin that Alice installed once
      # new: from the owner's word that plugins of Claude Code are to be supported.
      Given Alice has installed the plugin "words" for herself in the program, outside of ctxloom
      When an orchestrator launches two children of that program, each in a worktree of its own
      Then each of the two has the plugin "words"

    @probe
    Scenario Outline: An answer about a plugin holds in the next worktree
      # new: from the owner's word that each worktree asks again. A yes and a no are kept in different files.
      Given the program asked Alice in a worker of her own whether she wants the plugin "words", and she answered <answer>
      When she starts another worker of that program in another worktree
      Then she is not asked about "words"
      And that worker <has or has not> the plugin "words"

      Examples:
        | answer                | has or has not |
        | yes, in every project | has            |
        | never                 | has not        |
