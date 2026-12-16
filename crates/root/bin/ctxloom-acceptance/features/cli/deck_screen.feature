# world: base
# NOT ported: nothing; the noun is new, and Go had no daemon.

Feature: deck — the screen's inbox above the reading pane, its rows and states

  The text-frame screen: rows, states and the details.
  The usage, the stream's message and the model are described in deck_stream.feature; the contract is split across deck_*.feature.

  Rule: At a terminal, the screen is an inbox of sessions above the reading pane of the selected one

    The model is an email client's: the sessions are the messages. The INBOX
    (the top) is one row per session, sortable and filterable like a mail
    list, the selected row highlighted and moved with the keys; the READING
    PANE (the bottom) is the selected session's waiting asks, each answerable
    there, and its log. `ctxloom deck <harp>` and `<harp> --tree` draw the same
    screen over their scope: an inbox of that session alone, or of its subtree.

    Everything below is what a TEST can observe. A real full-screen UI needs
    a pseudo-terminal, which these scenarios do not use (DRAFT; the owner's to
    rule): under `test-support`, with `CTXLOOM_TEST_TERMINAL` set, `ctxloom
    deck --format text` draws each FRAME as plain text on stdout (no screen
    control codes), a frame ended by a line holding only `---`, and takes its
    keys from stdin, one key name per line: `down`, `up`, `tab` (moves
    between the table and the asks), `1`..`9` (choose the nth option of the
    ask in focus), `y` and `n` (answer a close or stop confirmation), `s` (sort by the next
    column), `r` (reverse the sort), `f` (opens the filter prompt: the next
    line is `<field>=<value>`, an empty one clears), `q` (quit), `m`, `c` and `x` (message, close and stop the selected session), `d` or `enter` (open its details, `esc` closes them; with them open, `a` types its agent's description on the prompt line and Enter writes it as `agent edit --description` does, Esc or a blank line writing nothing), `pgup`, `pgdn`, `home` and `end` (scroll the log). A frame is:
    a header line naming the scope, the filter and the sort, an inbox table (its
    header row `NAME STATE AGENT HARP` and one row
    per session, the selected one marked `>`, a row an ask waits on in the state `! ASK`, and `! ASK x2` when two wait; a live session's state is `working` while a turn is in flight (a prompt with no turn end after it), `waiting` while a tool it started has not ended, and `idle` otherwise, and each state is followed by the time since the session's last activity (any log entry), `idle 3m`, `! ASK 12s`, rounded down to the largest whole unit: `s`, `m`, `h`, `d`), a line `--- asks of <harp>`,
    its asks, a line `--- log of <harp>`, and its log entries oldest first.
    A line `resize <columns>x<rows>` tells the screen the terminal's size (a
    real terminal's resize is the same input); below 40 columns or 10 rows
    the frame is the one line `terminal too small (needs 40x10)` (DRAFT
    wording), and the screen's state (a prompt, the selection) is kept.
    A real terminal's drawing, its alternate screen and its restoring on
    exit are the one pty scenario's, below.

    Scenario: The screen is an inbox above, and the selected row's reading pane below
      # new: the layout, as the owner ruled it (an email client's); DRAFT texts.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" launched on agent "reviewer"
      When I start "ctxloom deck --format text" in a terminal and read its frames
      Then the first frame's header row is "NAME STATE AGENT HARP"
      And the first frame has a row for "amber-quiet-heron" and a row for "brisk-copper-moth"
      And exactly one row is marked "> ", the first row until a key moves it
      And the table comes before the line "--- asks of <the selected row's harp>", which comes before the line "--- log of <the selected row's harp>"
      And nothing but the table's rows, those two sections and the header is in the frame

    Scenario: A project line names the project and the end of its root's path
      # new: DRAFT (owner ruling 2026-12-15): a harp says nothing of where the project is, and a checkout's leaf is often just `main`, so the project's root, from the session's `project_root`, stands beside its name, the home shown as `~` and a path too long for the screen trimmed from the left.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" in the project "api" that is open and idle
      And a directory that is in no ctxloom project
      When I start "ctxloom deck --format text" in a terminal and read its frames
      Then the first frame has a project line ending with "/api]"

    Scenario: A session is labelled by its title, then its first prompt, then its harp, the harp beside it
      # new: DRAFT (owner decision 2026-11-30: the title is the row's main label; the harp is secondary).
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" whose hooks delivered the prompt "review the migration"
      And the session "brisk-copper-moth" is titled "projections: success on failure"
      When I start "ctxloom deck --format text" in a terminal and read its frames
      Then the first frame's header row is "NAME STATE AGENT HARP"
      And the row for "brisk-copper-moth" is labelled "projections: success on failure"
      And the row for "amber-quiet-heron" is labelled "amber-quiet-heron"

    Scenario: The on-screen filter name matches the title as well as the harp
      # new: DRAFT.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" that is open and idle
      And the session "brisk-copper-moth" is titled "projections: success on failure"
      When I start "ctxloom deck --format text" in a terminal and read its frames
      And I press "f" and type "name=projections"
      Then the frame has a row for "brisk-copper-moth" and no row for "amber-quiet-heron"

    Scenario: d or enter opens the selected session's details in the reading pane's place, and esc closes them
      # new: DRAFT (owner 2026-11-30). Profiles, engine and owner are here, no longer in the table.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" launched on agent "reviewer"
      And the session "brisk-copper-moth" is titled "projections: success on failure"
      When I start "ctxloom deck --format text" in a terminal and read its frames
      And I press "down" until "brisk-copper-moth" is marked
      And I press "d"
      Then the details section shows "projections: success on failure"
      And the details section shows "amber-quiet-heron"
      And the details section shows "reviewer"
      And the details section shows "claude-code"
      When I press "esc"
      Then the details section is closed

    Scenario: a in the details writes the agent's description as agent edit --description does, and the details show it
      # new: owner 2026-12-02. The prompt line, as t for a title; Esc and a blank line write nothing.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" launched on agent "dev"
      When I start "ctxloom deck --format text" in a terminal and read its frames
      And I press "down" until "brisk-copper-moth" is marked
      And I press "d"
      And I press "a" and type "Implements Rust changes"
      Then the details section shows "Implements Rust changes"

    Scenario: e turns the ended sessions on and off, which the screen leaves out by default
      # new: owner ruling 2026-12-02: only ENDED is hidden by default, as in `session list`.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" that is open and idle
      When I start "ctxloom deck --format text" in a terminal and read its frames
      And "brisk-copper-moth"'s run ends
      Then the frame has a row for "amber-quiet-heron" and no row for "brisk-copper-moth"
      When I press "e"
      Then the frame has a row for "brisk-copper-moth" again
      When I press "e"
      Then the frame has a row for "amber-quiet-heron" and no row for "brisk-copper-moth"

    Scenario: A scoped screen is an inbox of its scope alone
      # new: DRAFT.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron"
      And a child "quiet-silver-fern" of "brisk-copper-moth"
      And a child "steady-lunar-pike" of "amber-quiet-heron"
      When I start "ctxloom deck brisk-copper-moth --tree --format text" in a terminal and read its frames
      Then the first frame has a row for "brisk-copper-moth" and a row for "quiet-silver-fern"
      And the first frame has no row for "steady-lunar-pike" and none for "amber-quiet-heron"
      When I start "ctxloom deck steady-lunar-pike --format text" in a terminal and read its frames
      Then the first frame has one row, "steady-lunar-pike", marked "> "

    Scenario: Children are shown under their owner, indented, until a sort says otherwise
      # new: the owner tree in the table; DRAFT.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron"
      And a child "quiet-silver-fern" of "brisk-copper-moth"
      When I start "ctxloom deck --format text" in a terminal and read its frames
      Then the first frame's rows are, in order, "amber-quiet-heron", "  brisk-copper-moth", "    quiet-silver-fern"
      When I press "s"
      Then the next frame's rows are in the sort's order, none indented

    Scenario: Moving the selection changes what the bottom part shows
      # new: the details are the selected row's alone; DRAFT.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" whose engine has asked to run "Bash" with "rm -rf build/"
      And a child "quiet-silver-fern" of "amber-quiet-heron" that is open and idle
      When I start "ctxloom deck --format text" in a terminal and read its frames
      And I press "down" until "brisk-copper-moth" is marked
      Then the frame has "--- asks of brisk-copper-moth" and its asks section holds "rm -rf build/"
      When I press "down"
      Then the frame has "--- asks of quiet-silver-fern" and its asks section holds no ask

    Scenario: Waiting on an ask is the row's state, with the count when several wait
      # changed: the ASKS column is gone; the state cell says it (owner 2026-11-24); DRAFT.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" whose engine has asked to run "Bash" with "rm -rf build/"
      When I start "ctxloom deck --format text" in a terminal and read its frames
      Then the frame's row for "brisk-copper-moth" shows the state "! ASK"
      And the frame's row for "amber-quiet-heron" shows the state "idle"

    Scenario: A row's state carries the time since its last status change
      # new: the state cell is the state word and the time since the session's last log entry (owner 2026-11-27: activity), rounded down to its largest whole unit (`12s`, `3m`, `5h`, `2d`); owner
      # 2026-11-24; DRAFT. The clock is `CTXLOOM_TEST_CLOCK_OFFSET`, the one every ctxloom clock reads under test-support, so
      # no scenario waits.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" that is open and idle
      And the clock is moved on by "3h"
      When I start "ctxloom deck --format text" in a terminal and read its frames
      Then the frame's row for "brisk-copper-moth" shows the state "idle 3h"

    Scenario: A live session is working while a turn is in flight, and idle once it ends
      # new: owner 2026-11-27; DRAFT. Working is a prompt with no turn end after it.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" that is open and idle
      When I start "ctxloom deck --format text" in a terminal and read its frames
      Then the frame's row for "brisk-copper-moth" shows the state "idle"
      When "brisk-copper-moth" is given the prompt "build it"
      Then the frame's row for "brisk-copper-moth" shows the state "working"
      When the turn of "brisk-copper-moth" ends
      Then the frame's row for "brisk-copper-moth" shows the state "idle"

    Scenario: A session whose tool has started is waiting, from the tool's start, until the call is recorded
      # new: owner 2026-11-30; DRAFT. `waiting` reads like `working` (no tool name in the cell); its age counts
      # from the tool's start (the PreToolUse), and the call's record (the PostToolBatch of the same call) ends it.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" whose hooks delivered the prompt "build it"
      When I start "ctxloom deck --format text" in a terminal and read its frames
      Then the frame's row for "brisk-copper-moth" shows the state "working"
      When "brisk-copper-moth" started the tool "Bash" with the command "cargo build --release"
      Then the frame's row for "brisk-copper-moth" shows the state "waiting"
      When "brisk-copper-moth" ran the tool "Bash" with the command "cargo build --release" and the output "ok"
      Then the frame's row for "brisk-copper-moth" shows the state "working"
      When the turn of "brisk-copper-moth" ends
      Then the frame's row for "brisk-copper-moth" shows the state "idle"

    Scenario: A tool's start is an entry of the log, with its summary and no input
      # new: owner 2026-11-30; DRAFT.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" whose hooks delivered the prompt "build it"
      When I start "ctxloom deck --format text" in a terminal and read its frames
      And I press "down" until "brisk-copper-moth" is marked
      And "brisk-copper-moth" started the tool "Bash" with the command "cargo build --release"
      Then a later frame's log section ends with "tool Bash started: cargo build --release"

    Scenario: A failed tool ends the wait and the log says it failed and why
      # new: owner 2026-11-30; DRAFT. PostToolUseFailure closes the tool's start by its call id and is a log entry
      # of its own (nothing else is wired to it).
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" whose hooks delivered the prompt "build it"
      When I start "ctxloom deck --format text" in a terminal and read its frames
      And I press "down" until "brisk-copper-moth" is marked
      And "brisk-copper-moth" started the tool "Bash" with the command "make"
      Then the frame's row for "brisk-copper-moth" shows the state "waiting"
      When "brisk-copper-moth" had the tool "Bash" fail with "exit 2"
      Then the frame's row for "brisk-copper-moth" shows the state "working"
      And a later frame's log section ends with "exit 2"

    Scenario: A failed turn ends the turn and the log says why
      # new: owner 2026-11-30; DRAFT. StopFailure is a log entry that ends the turn in the fold; the session reads idle.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" whose hooks delivered the prompt "build it"
      When I start "ctxloom deck --format text" in a terminal and read its frames
      And I press "down" until "brisk-copper-moth" is marked
      Then the frame's row for "brisk-copper-moth" shows the state "working"
      When the turn of "brisk-copper-moth" fails with "rate_limit"
      Then the frame's row for "brisk-copper-moth" shows the state "idle"
      And a later frame's log section ends with "turn failed: rate_limit"

    Scenario: A session working when the screen opens is shown working, with the time since its prompt
      # new: DRAFT.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" whose hooks delivered the prompt "build it"
      And the clock is moved on by "3h"
      When I start "ctxloom deck --format text" in a terminal and read its frames
      Then the frame's row for "brisk-copper-moth" shows the state "working 3h"

    Scenario: An ask waiting wins over working
      # new: owner ruling 2026-11-24 still holds; DRAFT.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" whose hooks delivered the prompt "build it"
      When I start "ctxloom deck --format text" in a terminal and read its frames
      Then the frame's row for "brisk-copper-moth" shows the state "working"
      When the engine of "brisk-copper-moth" asks to run "Bash" with "rm -rf build/"
      Then the frame's row for "brisk-copper-moth" shows the state "! ASK"

    Scenario: The ask state carries its timer too
      # new: DRAFT.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" whose engine has asked to run "Bash" with "rm -rf build/"
      And the clock is moved on by "3h"
      When I start "ctxloom deck --format text" in a terminal and read its frames
      Then the frame's row for "brisk-copper-moth" shows the state "! ASK 3h"

    Scenario: A row with an ask waiting is highlighted, and the frame says which in words
      # new: the screen's first colour; DRAFT glyph and wording. A terminal paints the
      # row yellow and bold; the text frame names the rows so a test can read it.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" whose engine has asked to run "Bash" with "rm -rf build/"
      When I start "ctxloom deck --format text" in a terminal and read its frames
      Then a frame has the line "highlighted: brisk-copper-moth"

