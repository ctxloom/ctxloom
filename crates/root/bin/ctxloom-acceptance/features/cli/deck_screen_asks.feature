# world: base
# NOT ported: nothing; the noun is new, and Go had no daemon.

Feature: deck — the screen's asks, bell and hotkeys

  The text-frame screen: asks, the bell, and the message, close and stop keys. Its frame format is described under the Rule in deck_screen.feature.
  The usage, the stream's message and the model are described in deck_stream.feature; the contract is split across deck_*.feature.

  Rule: At a terminal, the screen is an inbox of sessions above the reading pane of the selected one

    Scenario: An ask already waiting when the screen opens rings the bell once
      # new: Captain's ruling 2026-12-15: an ask waiting at open is news to the person who opens the
      # deck, so it rings once (it used to ring only for asks made while the screen was open).
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" whose engine has asked to run "Bash" with "rm -rf build/"
      And a child "quiet-silver-fern" of "amber-quiet-heron" whose engine has asked to run "Bash" with "make release"
      When I start "ctxloom deck --format text" in a terminal and read its frames
      Then the first frame has a row for "brisk-copper-moth" and the line "bell"
      And exactly one frame has the line "bell"

    Scenario: The header always says how many asks wait, whatever the filter
      # new: Captain's ruling 2026-12-15.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" launched on agent "reviewer"
      And "brisk-copper-moth"'s engine has also asked to run "Bash" with "rm -rf build/"
      And a child "quiet-silver-fern" of "amber-quiet-heron" launched on agent "fixer"
      When I start "ctxloom deck --format text --agent fixer" in a terminal and read its frames
      Then the first frame's header says "1 ask waiting"
      And the first frame has no row for "brisk-copper-moth" and none for "amber-quiet-heron"

    Scenario: An ask of a session the filter hides is listed deck-wide and answered from there
      # new: Captain's ruling 2026-12-15: filters narrow the session table, never the asks.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" launched on agent "reviewer"
      And "brisk-copper-moth"'s engine has also asked to run "Bash" with "rm -rf build/"
      And a child "quiet-silver-fern" of "amber-quiet-heron" launched on agent "fixer"
      When I start "ctxloom deck --format text --agent fixer" in a terminal and read its frames
      Then the first frame has no row for "brisk-copper-moth" and none for "amber-quiet-heron"
      And the first frame's asks section lists "Bash" and "rm -rf build/"
      When I press "tab"
      And I press "1"
      Then the child's engine was told to run the tool
      And a later frame's header does not say "ask waiting"

    Scenario: A new ask rings the bell once, in the frame that shows it
      # new: the bell is a line `bell` in the one frame drawn for the new ask; the terminal
      # writes BEL for it. DRAFT.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron"
      When I start "ctxloom deck --format text" in a terminal and read its frames
      And the engine of "brisk-copper-moth" asks to run "Bash" with "rm -rf build/"
      Then a frame has the line "bell"
      And that frame's row for "brisk-copper-moth" shows the state "! ASK"
      When I press "down" until "brisk-copper-moth" is marked
      And the ask is answered from another terminal with "deny"
      Then exactly one frame has the line "bell"

    Scenario: The asks section lists each ask with its options, numbered
      # new: DRAFT.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" whose engine has asked to run "Bash" with "rm -rf build/"
      When I start "ctxloom deck --format text" in a terminal and read its frames
      And I press "down" until "brisk-copper-moth" is marked
      Then the asks section holds the ask's name, "Bash", "rm -rf build/" and the options "1 allow-once", "2 allow-session", "3 allow-always", "4 deny"

    Scenario: Choosing an option answers the ask as the user, and the screen shows it settled
      # new: the same answer as `session answer`; DRAFT.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" whose engine has asked to run "Bash" with "rm -rf build/"
      When I start "ctxloom deck --format text" in a terminal and read its frames
      And I press "down" until "brisk-copper-moth" is marked
      And I press "tab"
      And I press "1"
      Then the child's engine was told to run the tool
      And a later frame's asks section for "brisk-copper-moth" says the ask was answered "allow-once"
      And the frame's row for "brisk-copper-moth" shows the state "idle"

    Scenario: allow-always answers at once, with no confirmation, and the engine is told to keep the rule in claude's local settings
      # new: DRAFT (owner ruling 2026-12-02: on asks in deck, drop the confirm; claude stores
      # the rule, so ctxloom writes none: the answer carries updatedPermissions, destination
      # localSettings).
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" whose engine has asked to run "Bash" with "rm -rf build/"
      When I start "ctxloom deck --format text" in a terminal and read its frames
      And I press "down" until "brisk-copper-moth" is marked
      And I press "tab"
      And I press "3"
      Then the child's engine was told to run the tool, and to keep "Bash(rm -rf build/)" in claude's local settings
      And the file ".ctxloom/config.yaml" does not contain "Bash(rm -rf build/)"
      And a later frame's asks section for "brisk-copper-moth" says the ask was answered "allow-always"

    Scenario: An ask of another project's session is answered from deck, through its own project
      # new: DRAFT; the answer is `session answer`'s, made in the ask's own project.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" in the project "api" whose engine has asked to run "Bash" with "rm -rf build/"
      When I start "ctxloom deck --format text" in a terminal and read its frames
      And I press "down" until "brisk-copper-moth" is marked
      And I press "tab"
      And I press "1"
      Then the child's engine was told to run the tool
      And a later frame's asks section for "brisk-copper-moth" says the ask was answered "allow-once"

    Scenario: allow-always of another project's ask is answered through its own project, and nothing is said outside the frames
      # new: DRAFT; the engine of the asking session is told the rule, and claude stores it.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" in the project "api" whose engine has asked to run "Bash" with "rm -rf build/"
      When I start "ctxloom deck --format text" in a terminal and read its frames
      And I press "down" until "brisk-copper-moth" is marked
      And I press "tab"
      And I press "3"
      Then the child's engine was told to run the tool, and to keep "Bash(rm -rf build/)" in claude's local settings
      And the file ".ctxloom/config.yaml" of the project "api" does not contain "Bash(rm -rf build/)"
      And the file ".ctxloom/config.yaml" does not contain "Bash(rm -rf build/)"
      When I press "q"
      Then nothing was written outside the frames

    Scenario: m sends a message to the selected session, asking its text then its delivery, as `session send` does
      # new: DRAFT (owner ruling 2026-11-30). The delivery's default is wake.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" that is open and idle
      When I start "ctxloom deck --format text" in a terminal and read its frames
      And I press "down" until "brisk-copper-moth" is marked
      And I press "m" and type "check the tests"
      Then the status says "delivery to brisk-copper-moth"
      When I press "wake"
      Then the status says "recorded"
      And the child ran a turn on "check the tests"

    Scenario: A message with no delivery typed is a wake
      # new: DRAFT.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" that is open and idle
      When I start "ctxloom deck --format text" in a terminal and read its frames
      And I press "down" until "brisk-copper-moth" is marked
      And I press "m" and type "check the tests"
      And I press ""
      Then the status says "recorded"
      And the child ran a turn on "check the tests"

    Scenario: c asks before it closes the selected session, and the default is no
      # new: DRAFT.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" that is open and idle
      When I start "ctxloom deck --format text" in a terminal and read its frames
      And I press "down" until "brisk-copper-moth" is marked
      And I press "c"
      Then the status says "close brisk-copper-moth? [y/N]"
      When I press "n"
      Then the status says "not closed"
      When I press "c"
      And I press "y"
      Then the status says "closed"
      And the child "brisk-copper-moth" is listed as closed, its engine has exited and its hand-off file is gone

    Scenario: x asks before it stops the selected session's run, which stays open
      # new: DRAFT.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" that is in the middle of a turn
      When I start "ctxloom deck --format text" in a terminal and read its frames
      And I press "down" until "brisk-copper-moth" is marked
      And I press "x"
      Then the status says "stop brisk-copper-moth? [y/N]"
      When I press "y"
      Then the status says "asked to stop"
      And "brisk-copper-moth"'s assistant was asked to stop, and has exited

    Scenario: The hotkeys act from a directory in no ctxloom project, on the session's own project
      # new: DRAFT; the session is addressed by its full name.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" in the project "api" that is open and idle
      And a directory that is in no ctxloom project
      When I start "ctxloom deck --format text" in a terminal and read its frames
      And I press "down" until "brisk-copper-moth" is marked
      And I press "c"
      And I press "y"
      Then the status says "closed"

    Scenario: deck run from a directory in no ctxloom project answers an ask through its own project
      # new: DRAFT; the owner's ruling 2026-11-30: approvals work from any directory.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" in the project "api" whose engine has asked to run "Bash" with "rm -rf build/"
      And a directory that is in no ctxloom project
      When I start "ctxloom deck --format text" in a terminal and read its frames
      And I press "down" until "brisk-copper-moth" is marked
      And I press "tab"
      And I press "1"
      Then the child's engine was told to run the tool
      And a later frame's asks section for "brisk-copper-moth" says the ask was answered "allow-once"

    Scenario: allow-always from a directory in no ctxloom project is answered through the ask's project
      # new: DRAFT.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" in the project "api" whose engine has asked to run "Bash" with "rm -rf build/"
      And a directory that is in no ctxloom project
      When I start "ctxloom deck --format text" in a terminal and read its frames
      And I press "down" until "brisk-copper-moth" is marked
      And I press "tab"
      And I press "3"
      Then the child's engine was told to run the tool, and to keep "Bash(rm -rf build/)" in claude's local settings
      And the file ".ctxloom/config.yaml" of the project "api" does not contain "Bash(rm -rf build/)"

    Scenario: An answer to an ask that was settled meanwhile is said on the screen, and nothing else changes
      # new: DRAFT; the refusal is `runs-ask-settled`'s.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" whose engine has asked to run "Bash" with "rm -rf build/"
      When I start "ctxloom deck --format text" in a terminal and read its frames
      And I press "down" until "brisk-copper-moth" is marked
      And I press "tab"
      And the ask is answered from another terminal with "deny"
      And I press "1"
      Then the frame says the ask was already settled, answered "deny"
      And the child's engine was not told to run the tool

