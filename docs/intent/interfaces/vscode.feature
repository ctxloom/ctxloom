# For the repository of the VS Code extension; it stands here until it is taken over there.
@vscode
Feature: The VS Code extension shows ctxloom's work and passes on what Alice asks for

  The extension calls the program "ctxloom-next" in the directory of the project
  and reads its JSON. It decides nothing by itself. taskloom, ltk and reprise
  are programs of their own, and what the extension does with them is not said
  here.

  Alice is the person. The program is a stand-in that records how it was called
  and gives the answers that the scenario names.

  Background:
    Given a directory with a ctxloom project, open in VS Code

  @UI-VSCODE-001 @pending
  Rule: What the extension shows is what the program said, and what it does is a call of the program.

    A rule that stood in the extension too would soon differ from the
    program's.

    Scenario: The workers of this project are shown as the program lists them
      # new: with a child in a worktree, a worker of another project, one without a title, and a state that the extension has never heard of.
      Given the program lists the worker "amber-quiet-heron" with the title "Night work", which is idle, of this project
      And its child "brisk-copper-moth" without a title, of this project, which works in a worktree outside of its directory, in a state that the extension does not know
      And the worker "quiet-silver-fern" of another project
      When Alice opens the view "Workers"
      Then it shows "Night work" as idle, and "brisk-copper-moth" with the program's own words for its state
      And it does not show "quiet-silver-fern"

    Scenario Outline: What Alice asks for is one call of the program, with the name as the program gave it
      # new: one row for each command on a worker.
      Given the program lists the worker "amber-quiet-heron" of this project
      When Alice chooses <a command> for it
      Then the program is called once <where>, with "<words>"

      Examples:
        | a command                    | where         | words                                                  |
        | "Open Transcript"            | unseen        | worker transcript show amber-quiet-heron --format text |
        | "Resume in Terminal"         | in a terminal | worker resume amber-quiet-heron                        |
        | "Set Title" and types "Docs" | unseen        | worker retitle amber-quiet-heron Docs                  |
        | "Stop"                       | unseen        | worker stop amber-quiet-heron                          |
        | "Close"                      | unseen        | worker close amber-quiet-heron                         |

    Scenario: A new worker is started in a terminal, in the role that Alice picked
      # new: the picked role is remembered by the editor and by nothing else.
      Given the program lists the roles "developer" and "reviewer"
      When Alice picks the role "reviewer" and chooses "Run in Terminal"
      Then a terminal opens in the project's directory and runs "ctxloom-next run reviewer"
      And after VS Code was closed and opened again, "reviewer" is still picked

    Scenario: A refusal is shown in the program's words
      # new: a guess of the extension's would send Alice the wrong way.
      Given the program will refuse to close "amber-quiet-heron", because it has the open child "brisk-copper-moth"
      When Alice chooses "Close" for "amber-quiet-heron"
      Then she is shown the program's own sentence
      And "amber-quiet-heron" is still shown

  @UI-VSCODE-002 @pending
  Rule: A role and a profile are shown as the program works them out, and changed only by the program.

    What a role gives depends on parents, tags, companions and trust. Only the
    program knows them all.

    Scenario: A role shows each item with where it comes from, and what is not given with the reason
      # new: one item of each state.
      Given the program shows the role "developer" with one item given, one left out, one held back, one that its program cannot take and one missing
      When Alice opens the role "developer" in "Configure"
      Then all five are shown, each with its bundle
      And each of the last four is shown with the program's reason

    Scenario: Leaving a fragment out changes the profile by command, and then shows what the program says
      # new: the page never shows what it only hoped for.
      Given the program shows the profile "dev" with the fragment "naming" as given
      When Alice leaves "naming" out of "dev"
      Then the program is called once to change the profile "dev"
      And the profile is asked for again, and shown as the program then gives it

    Scenario: Opening a fragment opens its file
      # new: an edit by hand counts at the next use, so nothing else is needed.
      Given the program lists the fragment "naming" with the file ".ctxloom/content/bundles/house/fragments/naming.md"
      When Alice opens "naming"
      Then that file is open in the editor, and can be edited

  @UI-VSCODE-003 @pending
  Rule: What needs Alice is shown in the editor, and her answer goes to the program.

    She should not have to look into a terminal to see that an agent waits.

    Scenario: An ask is shown with its options, and answered with one of them
      # new: the options are the program's, and none is made up.
      Given the program lists the ask "calm-amber-otter" of "brisk-copper-moth" to run "rm -rf build/", with the options "allow-once" and "deny"
      When Alice opens the view "Inbox" and answers it with "deny"
      Then she was offered "allow-once" and "deny" and nothing else
      And the program is called once, with "inbox answer calm-amber-otter deny"

  @UI-VSCODE-004 @pending
  Rule: If the program is missing or speaks another form, the extension says so once, with what to do, and shows nothing old.

    Views that stay empty without a word look like an empty project.

    Scenario Outline: Alice is told what is wrong
      # new: not found, too old, too new, and today's ctxloom in its place.
      Given <the program>
      When Alice opens the project
      Then she is told once <what>
      And the views of ctxloom show that instead of rows

      Examples:
        | the program                                        | what                                                         |
        | no program where the setting says                  | that it was not found, and which setting names its place     |
        | a program that speaks an older form                | which version of the program to install                      |
        | a program that speaks a newer form                 | that the extension has to be updated                         |
        | today's ctxloom where ctxloom-next is expected     | that it is another program, and which setting names its place |
