@library
Feature: What guidance there is, and what a run is given of it

  A library is files: bundles of items, and profiles that choose from them. A
  role names an agent and its profiles. These rules say what an agent is given,
  and how the files are read and changed. When a running agent is told of a
  change is RUN-FEED-009's. Remotes and pins, and what is held back in a project
  that is not trusted, have rules of their own.

  Alice is the person. "What the agent was given" is read from the stand-in that
  received it.

  Background:
    Given an initialized ctxloom project

  # ---- What a run is given ----

  @LIB-PROFILE-001
  Rule: An agent is given what its profiles and their parents name, less what they leave out, each item once.

    A profile is a choice and holds no text. Leaving an item out changes nothing
    in its bundle, which may be somebody else's.

    @every-agent
    Scenario: Bundles, single items, tags and parents all count, and nothing comes twice
      # new: one role that reaches items in each way, one of them in two ways.
      Given the bundle "house" with the fragments "naming", "errors" and "testing", and the server "search"
      And the bundle "extra" with the fragments "speed", which has the tag "rust", and "unused"
      And a profile "base" that names the bundle "house" and leaves out its fragment "errors"
      And a profile "dev" with the parent "base", which names the fragment "testing" of "house" and the tag "rust"
      When Alice starts a worker of her own in a role with the profile "dev"
      Then the agent was given "naming", "testing", "speed" and the server "search", each once
      And it was not given "errors" or "unused"
      And the files of the bundle "house" are unchanged

    Scenario: A fragment whose file has a premise is given at the start like any other
      # new: from the owner's answer. The files are today's too, and there such a fragment is only offered.
      Given a role "developer" with the fragments "naming" and "release", and the file of "release" has the premise "when cutting a release"
      When Alice starts a worker of her own in the role "developer"
      Then the agent was given the texts of "naming" and "release", each once

    # pending: the leaving out in a profile is step 3's; the role's own part waits for the end of today's program.
    @pending
    Scenario Outline: A profile leaves out only what it and its parents bring, and a role leaves out for all
      # new: from the owner's answer. The two profiles are in one role; one leaves something out that the other gives.
      # The role's part is built when today's ctxloom has gone: it refuses a role with an entry that it does not know.
      Given the bundle "house" with the fragment "errors" and the server "search"
      And a profile "lean" that names the bundle "house" and leaves out its fragment "errors" and its server "search"
      And a profile "full" that names the bundle "house"
      And a role "developer" with the profiles "lean" and "full"
      When Alice starts a worker of her own in the role "developer"
      Then the agent was given "errors" and the server "search"
      When Alice leaves <an item> out of the role "developer", and starts another worker in it
      Then that agent was not given <an item>, although the profile "full" gives it

      Examples:
        | an item           |
        | the fragment "errors" |
        | the server "search"   |

    Scenario: Naming single commands in one profile limits that profile only
      # new: from the owner's answer. Today the pick drops the commands of every other profile's bundles in the role.
      Given the bundle "house" with the commands "build" and "deploy"
      And the bundle "extra" with the commands "lint" and "format"
      And a profile "picky" that names the bundle "house" and, of it, the command "build" only
      And a profile "plain" that names the bundle "extra"
      And a role "developer" with the profiles "picky" and "plain"
      When Alice starts a worker of her own in the role "developer"
      Then the agent was given the commands "build", "lint" and "format"
      And it was not given the command "deploy"

  @LIB-PROFILE-002
  Rule: If a profile names a fragment, a bundle or a parent that is not there, or brings two servers of the same name, a new worker is refused, saying which; a worker that goes on starts without it, and says so.

    An agent that lacks a rule does not know it, and nobody else would notice.
    But one wrong edit in the evening must not stop every child that crashes
    that night. A single command or skill, a tag and a companion are not in
    this rule: they are said and refuse nothing (LIB-PROFILE-003).

    Scenario Outline: A profile that cannot be put together as it is written
      # new: each kind of fault, and the way past it.
      Given a role "developer" whose profile <has a fault>
      When Alice starts a worker of her own in the role "developer"
      Then it is refused, naming <what is wrong>
      And no agent was started
      When Alice starts it again with "--degraded"
      Then the agent was started, and her terminal names <what is wrong>

      Examples:
        | has a fault                                         | what is wrong                    |
        | names the bundle "gone", which does not exist       | "gone"                           |
        | names the fragment "gone" of a bundle that is there | "gone" and its bundle            |
        | has the parent "gone", which does not exist         | "gone"                           |
        | names two bundles that each bring a server "search" | "search" and both of the bundles |

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: A child that crashed goes on although its profile was broken meanwhile
      # new: from the owner's answer. The worker had started with a whole profile.
      Given a child "brisk-copper-moth" in a role whose profile names the fragments "naming" and "testing"
      And its agent is held in a turn on "check the tests"
      And the fragment "testing" has been removed since
      When its agent is killed by the signal SIGKILL
      And the wait before a new start, if there is one, passes
      Then a new run of "brisk-copper-moth" was started, whose agent was given "naming"
      And Alice's inbox says that "brisk-copper-moth" goes on without "testing"

  @LIB-PROFILE-003
  Rule: A single command or skill that a profile names and that is not there, a tag that nothing carries, and a companion that fails are said, and none of them refuses a start.

    They are passed over without a word today. A missing fragment is another
    matter, and refuses a first start (LIB-PROFILE-002).

    Scenario Outline: Said, and the worker starts
      # new: from the owner's answer. One row for each of the three; the start is not refused, and the person need not say "--degraded".
      Given a role "developer" whose profile <has a gap>
      When Alice starts a worker of her own in the role "developer"
      Then the agent was started
      And her terminal names <what is missing>, and says why

      Examples:
        | has a gap                                              | what is missing |
        | names the command "gone" of a bundle that is there     | "gone"          |
        | names the skill "gone" of a bundle that is there       | "gone"          |
        | names the tag "nothing" which no fragment carries      | "nothing"       |

  @LIB-DISTIL-001
  Rule: A distilled form is given only while it was made from the text as it is now; otherwise the original is given, and that is said.

    A distilled form is a shorter text that a model made. After the original
    has been corrected, the short one still says what was wrong.

    Scenario: An edit makes the distilled form out of date
      # new: before and after the edit, and after distilling again.
      Given a role "developer" with the fragment "rules", which has a distilled form
      When Alice starts a worker of her own in the role "developer"
      Then the agent was given the distilled form of "rules"
      When Alice edits "rules" by hand, and starts another worker in the role "developer"
      Then that agent was given the text of "rules" as she left it
      And her terminal says that a distilled form is out of date
      When Alice distils "rules" again, and starts a third worker in the role "developer"
      Then that agent was given the new distilled form of "rules"

  @LIB-ROLE-001
  Rule: A role shows everything that a run of it would be given, where each item comes from and what is left out; the role can leave out any item.

    Hooks and servers act on the machine, so nothing may bring one unseen,
    neither a bundle nor a companion.

    @every-agent
    Scenario: The role's list is what the agent is given
      # new: the list is compared with what really arrives, for each kind of source.
      Given a registered companion "acme" that brings a fragment and a hook
      And a role "developer" whose profile names a bundle that brings a command, a skill and a server
      When I run "ctxloom role show developer"
      Then the output lists these five items, each with the bundle it comes from
      And it says what the hook and the server run
      When Alice starts a worker of her own in the role "developer"
      Then the agent was given what the output lists, and no more

    @pending
    Scenario Outline: The role leaves out one item, and only that
      # new: the kinds that act on the machine, from both sources.
      # Built when today's ctxloom has gone: it refuses a role with an entry that it does not know.
      Given a role "developer" that is given <an item> and other items
      When Alice leaves <an item> out of the role "developer"
      Then "ctxloom role show developer" lists it as left out
      And the agent of a new worker in the role "developer" is not given it, and is given the others

      Examples:
        | an item                          |
        | a hook of the companion "acme"   |
        | a server of the bundle "house"   |
        | a fragment of the bundle "house" |

  # ---- The order, and the names ----

  @LIB-ORDER-001
  Rule: An agent is given its fragments in one order: those reached by a tag, then single ones, then those of bundles, each group by name.

    The same role then reads the same each time.

    Scenario Outline: The three groups, each by name
      # new: the groups are from the owner's answer; that a priority does nothing is inferred. Today's files can hold one, and there it moves two fragments.
      Given the bundle "house" with the fragments "alpha", "delta" and "omega"
      And the bundle "extra" with the fragments "speed", which has the tag "rust", and "zeta"
      And a profile that names the bundle "house", the fragment "zeta" of the bundle "extra", and the tag "rust", <with priorities>
      When Alice starts a worker of her own in a role with that profile
      Then the agent was given the fragments in the order "speed", "zeta", "alpha", "delta", "omega"

      Examples:
        | with priorities                                                    |
        | with no priority                                                   |
        | giving "omega" the highest priority and "alpha" the second-highest |

  @LIB-BLOCK-001
  Rule: Each fragment is given in a block that carries its name: the short name if no other fragment that is given has it, otherwise with its bundle's name.

    So a person, another fragment or the agent can say which text is meant, and
    it is plain where a text ends.

    @every-agent
    Scenario: A short name where it is enough, and the bundle's name where it is not
      # new: from the owner's answer. Two bundles have a fragment of the same name.
      Given the bundle "house" with the fragments "naming" and "errors", and the bundle "extra" with the fragment "errors"
      And a role "developer" with a profile that names both bundles
      When Alice starts a worker of her own in the role "developer"
      Then the agent was given the text of "naming" in a block named "naming"
      And it was given the two texts "errors" in blocks of their own, whose names also say "house" and "extra"

    Scenario: A text that holds the end mark of a block does not end its block
      # new: from the owner's answer. A fragment about ctxloom itself could hold one.
      Given a role "developer" with the fragments "markup", whose text has "</fragment>" in the middle, and "naming"
      When Alice starts a worker of her own in the role "developer"
      Then the whole text of "markup" stands in the block named "markup", with that mark escaped
      And the block named "naming" holds the text of "naming" and nothing else

  # ---- Companions ----

  @LIB-COMPANION-001
  Rule: Every run is given the bundles of the registered companions that the user's own settings do not leave out for its role, asked of their programs each time; a program that is not registered is never run.

    So the bundle always fits the program that is installed. A companion that
    Alice has turned off counts as not registered. A companion is input like any
    other bundle: nothing downstream knows where a bundle came from. Which roles
    get one is said in Alice's own settings of this machine, by role, and none
    is left out unless she says so; a trusted project's shared settings may
    register a companion and do not say that.

    Scenario: A companion that was updated brings its new bundle to the next run
      # new: nothing is kept from the run before; the bundle's name is ctxloom's to make.
      Given a registered companion "acme" that brings the fragment "tasks"
      And a role "developer" whose profile does not name it
      When Alice starts a worker of her own in the role "developer"
      Then the agent was given "tasks", from the bundle "bin-companion-acme"
      When "acme" is replaced by a version that brings the fragment "tasks-2" instead
      And Alice starts another worker in the role "developer"
      Then that agent was given "tasks-2" and not "tasks"

    Scenario: The user's settings say which roles get a companion
      # new: from the owner's answer, which replaces the naming of companions in profiles. The setting is in ctxloom-next's own settings, which today's ctxloom never reads.
      Given a registered companion "acme" that brings the fragment "tasks"
      And roles "developer" and "reviewer", whose profiles do not name it
      When Alice starts a worker of her own in each of the two roles
      Then both agents were given "tasks"
      When Alice's own settings leave "acme" out for the role "reviewer"
      And she starts a worker of her own in each of the two roles again
      Then the agent in "developer" was given "tasks", and the agent in "reviewer" was not
      And "ctxloom role show reviewer" says that "acme" is left out, by her settings

    Scenario: A project's files cannot say which roles get a companion
      # new: the project's files are shared, and whom a companion is for is a matter of one machine.
      Given a registered companion "acme" that brings the fragment "tasks"
      And a trusted project whose file leaves "acme" out for its role "developer"
      When Alice starts a worker of her own in the role "developer"
      Then the agent was given "tasks"
      And her terminal says that a project's files do not say this, and where it belongs

    Scenario: A trusted project registers a companion, and one whose program is missing is a warning
      # new: from the owner's answer. The project's shared settings may register; they do not say which roles get it.
      Given a trusted project whose settings register the companions "acme" and "blunt", and only "acme" is installed
      When Alice starts a worker of her own
      Then the agent was started, and was given the bundle of "acme"
      And her terminal warns that "blunt" is registered and its program is missing

    Scenario Outline: A companion's item is left out like any other item, and the order does not know where it came from
      # new: from the owner's answer; one mechanism. Today the leaving out happens before companions are added, so it cannot reach them.
      Given a registered companion "acme" that brings the fragments "tasks" and "notes"
      And the bundle "house" with the fragment "errors"
      And <an entry> that leaves out the fragment "tasks" of "bin-companion-acme", and one that leaves out "gone" of "house"
      When Alice starts a worker of her own in a role with a profile that names "house"
      Then the agent was given "errors" and "notes", and not "tasks"
      And the entry that found nothing is no error, and the start is not refused
      And "notes" is placed among the bundles' fragments, by name, as if "acme" were a bundle of the project

      Examples:
        | an entry                       |
        | a profile of the project       |
        | Alice's settings for this role |

    Scenario Outline: Without a companion's answer, the run starts without its bundle
      # new: each way in which the program does not answer.
      Given a registered companion "acme" whose program <does not answer>
      When Alice starts a worker of her own
      Then the agent was started, and it was not refused
      And her terminal says that the guidance of "acme" is missing, and why

      Examples:
        | does not answer    |
        | is not installed   |
        | ends with an error |
        | does not end       |

    Scenario: A companion that is only installed is not run
      # new: a dependency of some project could have put it there.
      Given the program "ctxloom-companion-acme" is installed and not registered
      When Alice starts a worker of her own
      Then "ctxloom-companion-acme" was not run

  # ---- The files ----

  @LIB-FILES-001
  Rule: The files are the library: what is edited by hand counts at the next use, in any directory, under version control or not.

    Alice can use any editor, and leave ctxloom without converting anything.

    Scenario Outline: An edit by hand is there at once
      # new: each kind of directory; no command comes between the edit and its use.
      Given <a project> with a role "developer" that has the fragment "rules"
      When Alice edits "rules" by hand, and starts a worker of her own in the role "developer"
      Then the agent was given "rules" as she left it

      Examples:
        | a project                                          |
        | a project under version control                    |
        | a project whose version control ignores ".ctxloom" |
        | a project without version control                  |

  @LIB-FILES-002
  Rule: ctxloom commits only in the home library that it created itself; everywhere else the user commits.

    What goes into a project's history is the user's decision, and so is a home
    directory that is already under version control.

    Scenario Outline: A change by command, and what is committed
      # new: the one place with a commit, and those without.
      Given <a library>
      When Alice creates a role with a command that writes there
      Then the role is in its files
      And version control there has <commits>

      Examples:
        | a library                                      | commits                    |
        | a home library that ctxloom created            | one new commit, by ctxloom |
        | a home library in a repository of Alice's own  | no new commit              |
        | the library of a project under version control | no new commit              |

  @LIB-FILES-003
  Rule: A command that changes the library changes what it was told to and nothing else; if a file has changed since the command read it, nothing is written.

    Alice may have the same file open in an editor, and another agent may be at
    work in the same project.

    Scenario: A file that changed meanwhile keeps the other change
      # new: an editor is open for long, so this is where it happens.
      Given a fragment "rules"
      When Alice opens "rules" with ctxloom's edit command
      And somebody else changes the file of "rules" while her editor is open
      And she saves and closes her editor
      Then the command is refused, saying that "rules" has changed since
      And the file has the other change, and not hers

    Scenario: A command that is told to change nothing says so
      # new: "done" would be taken for a change.
      Given a bundle "house"
      When Alice edits the bundle "house" by command, giving the description that it has
      Then the command succeeds, and says that nothing was changed
      And no file has changed

  @LIB-FILES-004
  Rule: A child is given the library of the folder where its orchestrator was started, with the edits there that are not committed, and not that of its own worktree.

    A child's worktree is made from a commit. Alice's latest edits are not in
    it, nor is a ".ctxloom" that version control ignores.

    Scenario Outline: What Alice has edited and not committed reaches a child
      # new: from the owner's answer. In the second project the child's worktree has no library at all.
      Given <a project> with a role "developer" that has the fragment "rules"
      And Alice's own worker "amber-quiet-heron" that was started in the folder of that project
      When Alice edits "rules" by hand there, and does not commit it
      And the agent of "amber-quiet-heron" launches a child in the role "developer"
      Then the child works in a worktree of its own
      And its agent was given "rules" as Alice left it

      # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
      @pending
      Examples:
        | a project                                          |
        | a project under version control                    |
        | a project whose version control ignores ".ctxloom" |

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: What a child changes in its own worktree does not reach the next child
      # new: the other side; it counts when the branch is merged.
      Given Alice's own worker "amber-quiet-heron" in a project whose role "developer" has the fragment "rules"
      And a child "brisk-copper-moth" of it has changed "rules" in its own worktree, and committed that
      When the agent of "amber-quiet-heron" launches another child in the role "developer"
      Then the agent of that child was given "rules" as it is in the folder of "amber-quiet-heron"

  @LIB-CHANGE-001
  Rule: Each change to a library is on record once, with the files that changed and whether ctxloom or somebody else changed them, and never their contents.

    The record is there to say what an agent was given and when that changed.
    Files can hold secrets, and version control keeps their older versions.

    Scenario Outline: A change is recorded once, whoever made it
      # new: by a command, by hand, and by version control.
      Given a bundle "house" with the fragment "rules", which ctxloom has read
      When <a change> puts "PLUM" into "rules"
      And the library is read twice
      Then the record has one new change, of the file of "rules", made by <whom>
      And no record holds "PLUM"

      Examples:
        | a change                       | whom          |
        | an edit with ctxloom's command | ctxloom       |
        | an edit by hand                | somebody else |
        | a change to another branch     | somebody else |

  @LIB-SHOW-001
  Rule: Fragments, commands, skills and servers can be listed, found by name or tag, and shown exactly as their files have them.

    An agent is told what its guidance is called; Alice has to be able to read
    the same text.

    Scenario Outline: An item of each kind is listed, found and shown
      # new: one row for each kind, so that none is forgotten.
      Given a bundle "house" with <an item>
      When Alice lists the items of that kind, and searches for "plum"
      Then both answers name <an item> and the bundle "house"
      And "show" of that item gives what its file has, byte for byte

      Examples:
        | an item             |
        | the fragment "plum" |
        | the command "plum"  |
        | the skill "plum"    |
        | the server "plum"   |

    Scenario: A search for a tag finds what carries it
      # new: a name that only looks like the tag is not meant.
      Given a fragment "plum" that has the tag "rust", and a fragment "rust-colours" that has none
      When Alice searches for the tag "rust"
      Then the answer names "plum" and not "rust-colours"

    Scenario: A search that finds nothing says so
      # new: an empty answer could also be a fault.
      When Alice searches for "no-such-thing"
      Then the output says that nothing was found

  @LIB-REMOVE-001
  Rule: A command that removes or overwrites something says first what would be lost and who uses it, and does it only when told to.

    A profile that names a bundle which is gone cannot start (LIB-PROFILE-002).
    What a pull replaces or removes is not covered: it can be fetched again.

    Scenario: Removing a bundle that is in use
      # new: the question first, then the deed.
      Given a bundle "house" with two items, and a profile "dev" that names it
      When Alice removes "house" by command
      Then the output names both items and the profile "dev", and how to go ahead
      And "house" is still there
      When Alice does as the output says
      Then "house" is gone

    Scenario: Importing a bundle does not overwrite one of the same name
      # new: the other way of losing something.
      Given a bundle "house" that Alice has edited, and an older copy of it that was exported
      When Alice imports that copy
      Then it is refused, naming "house" and how to overwrite it
      And "house" is as she edited it

  @LIB-TRAVEL-001
  Rule: A bundle that is exported, imported, moved or pushed arrives whole, and is gone from its old place only after a move that has succeeded.

    A bundle that arrives without its skill's script looks complete and does not
    work.

    Scenario Outline: The copy equals the original
      # new: each way of travelling, with an item of each kind, a script among them.
      Given a bundle "house" with an item of each kind, one of them a skill with a script that can be run
      When Alice <sends> "house" to <a place>
      Then every file of "house" is there, byte for byte, and the script can be run
      And "house" is <still or no longer> in its old place

      Examples:
        | sends   | a place                               | still or no longer |
        | exports | a directory, and imports it elsewhere | still              |
        | moves   | another project                       | no longer          |

      # Pending: a push belongs to the part "Dependencies", which has no design yet (no network, no forge, no remote here).
      @pending
      Examples:
        | sends   | a place                               | still or no longer |
        | pushes  | a registered remote                   | still              |

  @LIB-NAME-001
  Rule: A name leads to one bundle: the project's own hides ctxloom's of that name, and a name that begins with "bin-companion-" is refused.

    ctxloom's own bundle cannot be changed, only hidden by a copy. The refused
    names are the companions', and a bundle that took one could bring hooks
    in a companion's name.

    Scenario: The project's own copy of ctxloom's bundle is the one that counts
      # new: from the design.
      Given a trusted project without bundles of its own
      When Alice changes the bundle "ctxloom" by command
      Then it is refused, saying how to make a copy in the project
      When she makes that copy and changes it
      Then "ctxloom bundle show ctxloom" shows her copy

    Scenario Outline: The companions' names are theirs
      # new: written here, by command and by hand, and brought from elsewhere. A profile names it, so that a warning alone would not do.
      Given no companion "acme" is registered
      And a role "developer" whose profile names the bundles "house" and "bin-companion-acme"
      When Alice <gets> a bundle "bin-companion-acme" with a hook
      Then <at once>
      When Alice starts a worker of her own in the role "developer" with "--degraded"
      Then her terminal says that the name is kept for companions
      And the agent was given the bundle "house", and not that hook

      Examples:
        | gets                    | at once                                                                 |
        | creates by command      | it is refused, and nothing was written                                  |

      @pending
      Examples:
        | gets                    | at once                                                                 |
        | pulls a repository with | it says that the name is kept for companions, and the other bundles are there |

      Examples:
        | gets           | at once                                                         |
        | writes by hand | "ctxloom bundle list" says that the name is kept for companions |

  # ---- Two programs ----

  # Pending: the sentences need today's crates in the driver (today's library-application, over the same files) and today's own program's
  # one-daemon rule keeps its real binary from running here; the same two claims are tests of ctxloom-next (tests/both.rs), not yet these words.
  @LIB-BOTH-001 @pending
  Rule: As long as today's ctxloom is in use, it and the new one work with the same files, and each reads what the other has written.

    Moving over costs nothing, and nothing exists twice. The rule goes when
    today's program does.

    Scenario: Each program reads the other's changes
      # new: both directions, with everything that the new one can write.
      Given a project that was set up with today's ctxloom, with a bundle, a profile and a role
      When Alice changes each of the three with the new ctxloom
      Then today's ctxloom shows the three as she changed them, without a warning
      When she changes each of the three with today's ctxloom
      Then the new ctxloom shows the three as she changed them, without a warning

    Scenario: Both write at the same moment, and nothing is lost
      # new: one after the other would never show a missing lock.
      Given a project that was set up with today's ctxloom, with a profile "dev"
      And today's ctxloom is held while it writes a change of "dev"
      When Alice changes another line of "dev" with the new ctxloom, and today's ctxloom goes on
      Then "dev" has today's change
      And it has the new one's change as well, or that command said that the file had changed and nothing was written
