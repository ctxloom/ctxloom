@agents
Feature: What the program of an agent makes of its role

  A role is written once and used by several programs. These rules say what
  holds where a program cannot take all of it, or brings something of its own.
  What an agent is told and when, how it asks, and how it is stopped are other
  rules; their scenarios tagged every-agent are run with each program.

  Alice is the person. Where programs differ, the scenario names the ability.

  Background:
    Given an initialized ctxloom project

  @AGENT-CARRY-001 @pending
  Rule: What a role brings and its agent's program cannot take is named at the start and in the role's list, with the reason.

    An agent that lacks a hook or a server does not know it, and neither would
    Alice.

    Scenario Outline: The start names the one thing that the program cannot take, and the rest is given
      # new: one row for each kind that a program is known not to take.
      Given a role "developer" with the fragment "naming" and <an item>, whose program <cannot take it>
      When Alice starts a worker of her own in the role "developer"
      Then she is told that <an item> is not given, and why
      And its agent was given "naming", and not <an item>
      And "ctxloom role show developer" lists <an item> as not taken by the program, with the same reason

      Examples:
        | an item                                      | cannot take it                                      |
        | a hook "tidy" at the end of a conversation   | has no such hook                                    |
        | a skill "Big_Plum"                           | refuses a skill of that name                        |
        | a server "search" whose key holds a quote    | would read a broken file if the key were put in it  |
        | the effort "high"                            | does not know that effort for the role's model      |

    @probe @every-agent
    Scenario: A real program has what the role's list says it was given
      # new: the adapter's list is compared with what the program itself reports.
      Given a role "developer" that brings a fragment, a command, a skill, a server and a hook before a shell command
      When a child in the role "developer" is asked which commands, skills and servers it has, and runs a shell command
      Then what it has is what "ctxloom role show developer" lists as given
      And the hook has run once

  @AGENT-TRUST-001 @pending
  Rule: In a project that Alice has not trusted, her agent's program does not run what the project's own files would have it run.

    Every program reads settings from the project's folder by itself. Without
    this, a cloned project would act before anybody agreed. Instruction files
    are text and are read.

    @every-agent
    Scenario Outline: A cloned project's own settings for the program run nothing until Alice agrees
      # new: both sides of the yes, for the kinds that run something.
      Given a cloned project that Alice <has or has not> trusted, whose settings for the program bring <a thing>, and whose instruction file says "be kind"
      When Alice starts a worker of her own there
      Then <a thing> <was or was not> run
      And its agent has the text "be kind"

      Examples:
        | has or has not | a thing                                 | was or was not |
        | has not        | a server                                | was not        |
        | has not        | a hook or a plugin that runs at a start | was not        |
        | has            | a server                                | was            |
