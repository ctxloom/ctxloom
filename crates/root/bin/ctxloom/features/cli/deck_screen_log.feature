# world: base
# NOT ported: nothing; the noun is new, and Go had no daemon.

Feature: deck — the screen's log, filter, sort, size and quit

  The text-frame screen: the log, the filter and sort keys, resizing and quitting. Its frame format is described under the Rule in deck_screen.feature.
  The usage, the stream's message and the model are described in deck_stream.feature; the contract is split across deck_*.feature.

  Rule: At a terminal, the screen is an inbox of sessions above the reading pane of the selected one

    Scenario: The log section shows the selected session's transcript lines and its daemon's events, oldest first
      # new: DRAFT.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" whose hooks delivered the prompt "review the migration"
      When I start "ctxloom deck --format text" in a terminal and read its frames
      And I press "down" until "brisk-copper-moth" is marked
      Then the log section has "started" and then "review the migration"
      When "brisk-copper-moth" says "the migration is reversible"
      Then a later frame's log section ends with "the migration is reversible"

    Scenario: The log scrolls back with the keys, holds its view while entries arrive, and follows again at the end
      # new: DRAFT (owner ruling 2026-11-30). The seam names the keys pgup, pgdn, home and end.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" whose hooks delivered the prompt "review the migration"
      When I start "ctxloom deck --format text" in a terminal and read its frames
      And I press "down" until "brisk-copper-moth" is marked
      And "brisk-copper-moth" is given the prompt "line 01"
      And "brisk-copper-moth" is given the prompt "line 02"
      And "brisk-copper-moth" is given the prompt "line 03"
      And "brisk-copper-moth" is given the prompt "line 04"
      And "brisk-copper-moth" is given the prompt "line 05"
      And "brisk-copper-moth" is given the prompt "line 06"
      And "brisk-copper-moth" is given the prompt "line 07"
      And "brisk-copper-moth" is given the prompt "line 08"
      And "brisk-copper-moth" is given the prompt "line 09"
      And "brisk-copper-moth" is given the prompt "line 10"
      And "brisk-copper-moth" is given the prompt "line 11"
      And "brisk-copper-moth" is given the prompt "line 12"
      And "brisk-copper-moth" is given the prompt "line 13"
      And "brisk-copper-moth" is given the prompt "line 14"
      Then a later frame's log section ends with "line 14"
      # brisk-copper-moth has no ask, so its asks pane is hidden and one tab
      # reaches the log.
      When I press "tab"
      And I press "pgup"
      Then the log section never shows "line 14"
      When "brisk-copper-moth" is given the prompt "late news"
      Then a later frame's log section ends with "1 new"
      And the log section never shows "late news"
      When I press "end"
      Then a later frame's log section ends with "late news"
      When I press "home"
      Then the log section never shows "late news"
      And the log section has "started" and then "review the migration"

    Scenario: The log section says a tool call by its summary and the first lines of its result
      # new: DRAFT (owner ruling 2026-11-25: a tool's one meaningful input field and
      # up to five lines of its result are its engine's data).
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" whose hooks delivered the prompt "build it"
      When I start "ctxloom deck --format text" in a terminal and read its frames
      And I press "down" until "brisk-copper-moth" is marked
      And "brisk-copper-moth" ran the tool "Bash" with the command "cargo build --release" and the output "Compiling demo\nFinished release"
      Then the log section has "tool Bash: cargo build --release" and then "Compiling demo"
      And a later frame's log section ends with "Finished release"

    Scenario: A filter typed on the screen narrows the table, and clearing it widens it again
      # new: DRAFT; the filter re-opens the daemon's watch.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" launched on agent "reviewer"
      And a child "quiet-silver-fern" of "amber-quiet-heron" launched on agent "fixer"
      When I start "ctxloom deck --format text" in a terminal and read its frames
      And I press "f" and type "agent=reviewer"
      Then the frame's header names the filter "agent=reviewer"
      And the frame has a row for "brisk-copper-moth" and no row for "quiet-silver-fern"
      When I press "f" and type nothing
      Then the frame has a row for "quiet-silver-fern" again

    Scenario: Sorting on the screen follows the columns, and r reverses it
      # new: DRAFT.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" launched on agent "reviewer"
      And a child "quiet-silver-fern" of "amber-quiet-heron" launched on agent "fixer"
      When I start "ctxloom deck --format text --sort agent" in a terminal and read its frames
      Then the frame's header names the sort "agent:asc"
      And the row for "quiet-silver-fern" is above the row for "brisk-copper-moth"
      When I press "r"
      Then the row for "brisk-copper-moth" is above the row for "quiet-silver-fern"

    Scenario: A terminal too small for the screen shows one line saying so, and the screen is back when it grows
      # new: DRAFT wording. The seam's input `resize <columns>x<rows>` is the
      # terminal's size changing; a real terminal's resize is the same input.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" launched on agent "reviewer"
      When I start "ctxloom deck --format text" in a terminal and read its frames
      And I resize the terminal to 30 columns and 8 rows
      Then the screen shows that line alone
      When I resize the terminal to 100 columns and 30 rows
      Then the frame has a row for "brisk-copper-moth" again

    Scenario: q ends the screen, exit 0, and the daemon is left as it was
      # new: DRAFT.
      Given an initialized ctxloom project
      When I start "ctxloom deck --format text" in a terminal and read its frames
      And I press "q"
      Then the command exits with code 0
      And the daemon is still serving

    Scenario: --format text off a terminal is refused, naming json
      # new: DRAFT code `session-cli-deck-needs-terminal`; its fix names `--format json`, said in words under `--format text`.
      Given an initialized ctxloom project
      When I run "ctxloom deck --format text" with its output not a terminal
      Then the command exits with code 48
      And the output contains "draws a full screen"
      And the output contains "--format json"

