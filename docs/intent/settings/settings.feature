@settings
Feature: What a project may do, and who says so

  A project that was cloned runs nothing before its user agrees. These rules
  say how the user agrees. The rest of the part is still to be designed.

  Alice is the person.

  Background:
    Given an initialized ctxloom project

  @SET-TRUST-001 @pending
  Rule: The user trusts a project by a command of its own, which shows what the project would run; the yes is kept in the user's own settings.

    Whoever agrees should have seen to what. The project's files are shared, so
    a yes that stood there would come with the clone.

    Scenario Outline: Alice is shown what would run, and her answer decides
      # new: from the owner's answer. Both answers, and what a worker is given after each.
      Given a cloned project that Alice does not trust, whose role "developer" brings a hook and the server "search"
      When Alice runs "ctxloom project trust"
      Then the output shows what the hook and the server would run
      And neither of them has run
      When Alice <answers>
      And she starts a worker of her own in the role "developer"
      Then its agent <was or was not> given the hook and the server "search"
      And Alice's own settings <name or do not name> the project as trusted
      And the files of the project are unchanged

      Examples:
        | answers | was or was not | name or do not name |
        | agrees  | was            | name                |
        | refuses | was not        | do not name         |

    @pending
    Scenario Outline: A command and a skill are held back like a hook, and guidance is not
      # new: from the high-level design: until the yes only what is known to be safe applies. Both kinds can hold a line that the program runs.
      Given a cloned project that Alice does not trust, whose role "developer" brings the fragment "naming" and <an item>
      When Alice starts a worker of her own in the role "developer"
      Then its agent was given "naming", and not <an item>
      And her terminal says that <an item> is held back until she trusts the project

      Examples:
        | an item            |
        | the command "ship" |
        | the skill "deploy" |

    @every-agent @pending
    Scenario: What an agent's program would run from the project's own files is shown too
      # new: from the owner's answer. The program reads these files by itself, past ctxloom, so the yes has to cover them.
      Given a cloned project that Alice does not trust, whose own settings for an agent's program bring the server "planted" and a hook
      When Alice runs "ctxloom project trust"
      Then the output shows what the server "planted" and the hook would run, and in which file each stands
      And neither of them has run

    # new: from the owner's decision of 29 December: one yes, which covers what the project brings later too, until it is taken back.
    Scenario: The yes holds when the project changes
      Given a cloned project that Alice does not trust, whose role "developer" brings a hook and the server "search"
      And Alice has trusted the project
      When the hook of the role "developer" is changed to run another program
      And she starts a worker of her own in the role "developer"
      Then its agent was given the hook as it is now and the server "search"

    # new: from the owner's decision of 29 December: taking the yes back works at the next start.
    Scenario: The yes is taken back
      Given a cloned project that Alice does not trust, whose role "developer" brings a hook and the server "search"
      And Alice has trusted the project
      When Alice takes back her yes
      And she starts a worker of her own in the role "developer"
      Then its agent was not given the hook and the server "search"
