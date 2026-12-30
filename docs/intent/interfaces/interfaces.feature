@interfaces
Feature: What a program that reads ctxloom's output can rely on

  The text output is for people. The JSON is for an editor, a script or any
  other program. These rules hold for every command that lists or shows.

  Alice is the person.

  Background:
    Given an initialized ctxloom project

  @UI-JSON-001 @pending
  Rule: As JSON, a list is an array and a show is one object that has at least the fields of its entry in the list.

    A reader learns a thing's fields once.

    Scenario Outline: What the list says of a thing, its show says too
      # new: one row for each kind of thing that can be listed.
      Given <a thing>
      When I run "ctxloom <kind> list --format json"
      Then the output is an array with one object for <a thing>
      When I run "ctxloom <kind> show" with the name that this object gives, as JSON
      Then the output is one object that has the same fields with the same values

      Examples:
        | a thing                                  | kind     |
        | a worker "amber-quiet-heron" of Alice's  | worker   |
        | an ask that waits for Alice              | inbox    |
        | the role "developer"                     | role     |
        | the profile "dev"                        | profile  |
        | the fragment "plum"                      | fragment |
        | the command "plum"                       | command  |
        | the skill "plum"                         | skill    |
        | the server "plum"                        | server   |

    Scenario: A list of nothing is an empty array
      # new: no output at all could also be a fault.
      Given a project with no workers
      When I run "ctxloom worker list --format json"
      Then the output is an empty array

  @UI-JSON-002 @pending
  Rule: An item is described in the same way wherever it stands: in a list, in a role, in a profile and in the record of a run.

    Alice compares what a role shows with what a run was given. Two shapes would
    make a difference look like one that is none.

    Scenario: One fragment has the same fields in all four places
      # new: the four places are read and compared.
      Given a role "developer" whose profile "dev" brings the fragment "naming" of the bundle "house"
      And a worker of Alice's own in the role "developer"
      When she reads "naming" as JSON in the list of fragments, in the role, in the profile and in what the worker's run was given
      Then its kind, name, bundle, source, file and content id are the same in all four
      And the last three say that it is given

  @UI-VERSION-001 @pending
  Rule: The program says which form its JSON has, by a number that changes only when a field goes or means something else.

    An editor's extension is updated at another time than the program.

    Scenario: The number is there without a project and without a daemon
      # new: it is the first thing that an extension asks.
      Given a directory without a ctxloom project, and no daemon that serves
      When I run "ctxloom version --format json"
      Then the output gives the program's version and the number of the form
      And no daemon was started

    Scenario: What this form once promised is still there
      # new: a field that goes, or holds another kind of value, without a new number would break an editor unseen.
      Given the fields, each with its kind of value, that were written down for each command when the program's present form got its number
      When I list and show one thing of each kind as JSON
      Then each answer has all of these fields, with the same kinds of value
