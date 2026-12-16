# world: base
# NOT ported: nothing; the noun is new, and Go had no daemon.

Feature: deck — whose projects are watched, the daemon a watch waits for, and a real pseudo-terminal

  Scope across projects, waiting for the daemon, and the pty smoke test.
  The usage, the stream's message and the model are described in deck_stream.feature; the contract is split across deck_*.feature.

  Rule: Scope is every project's, or with --here the one the command runs in

    Scenario: By default deck reaches past the current project
      # new: DRAFT; the owner's ruling 2026-11-30.
      Given an initialized ctxloom project
      And a second project "api" with a session "steady-lunar-pike" running
      And a child "brisk-copper-moth" of "amber-quiet-heron" that is open and idle
      When I start "ctxloom deck --format json" and read its output as it streams
      Then its first line reports "snapshot.sessions[name$=/sessions/steady-lunar-pike]" as present
      And its first line reports "snapshot.sessions[name$=/sessions/brisk-copper-moth]" as present

    Scenario: --all is still accepted and means the same
      # new: DRAFT.
      Given an initialized ctxloom project
      And a second project "api" with a session "steady-lunar-pike" running
      And a child "brisk-copper-moth" of "amber-quiet-heron" that is open and idle
      When I start "ctxloom deck --format json --all" and read its output as it streams
      Then its first line reports "snapshot.sessions[name$=/sessions/steady-lunar-pike]" as present
      And its first line reports "snapshot.sessions[name$=/sessions/brisk-copper-moth]" as present

    Scenario: With --here another project's sessions are not seen
      # new: DRAFT.
      Given an initialized ctxloom project
      And a second project "api" with a session "steady-lunar-pike" running
      When I start "ctxloom deck --format json --here" and read its output as it streams
      Then its first line reports no "snapshot.sessions[name$=/sessions/steady-lunar-pike]"

    Scenario: Outside a ctxloom project, --here lists nothing and stays open, and what is pushed afterwards arrives
      # new: DRAFT; as `session list` lists nothing there, and the watch is pushed from the projection.
      Given a directory that is in no ctxloom project
      And a ctxloom daemon is serving for this home, hosting nothing
      When I start "ctxloom deck --format json --here" and read its output as it streams
      Then its first line is exactly '{"snapshot":{}}'
      And the command is still running a second later
      When Alice sets ctxloom up in that directory and a session "amber-quiet-heron" starts there
      Then within 10 seconds a line has "session_changed.session.name" containing "/sessions/amber-quiet-heron"

    Scenario: Outside a ctxloom project deck shows every project's sessions
      # new: DRAFT; the owner's ruling 2026-11-30, deck refuses nothing for want of a project.
      Given a directory that is in no ctxloom project
      And a second project "api" with a session "steady-lunar-pike" running
      When I start "ctxloom deck --format json" and read its output as it streams
      Then its first line reports "snapshot.sessions[name$=/sessions/steady-lunar-pike]" as present

    Scenario: Outside a ctxloom project a session named by its harp alone is refused, as `session show` refuses it
      # new: DRAFT.
      Given a directory that is in no ctxloom project
      When I run "ctxloom deck brisk-copper-moth --format json"
      Then the command exits with code 48
      And the refusal is "daemon-api-contract-project-unknown"

    Scenario: Outside a ctxloom project a log named by its harp alone is refused, as a session is
      # new: DRAFT.
      Given a directory that is in no ctxloom project
      When I run "ctxloom deck --log brisk-copper-moth --format json"
      Then the command exits with code 48
      And the refusal is "daemon-api-contract-project-unknown"

    Scenario: A session of another project is watched by its full name
      # new: DRAFT; `projects/{p}/sessions/{s}` is a spelling of the scope.
      Given an initialized ctxloom project
      And a second project "api" with a session "steady-lunar-pike" running
      When I start "ctxloom deck projects/{api}/sessions/steady-lunar-pike --format json" and read its output as it streams
      Then its first line has "snapshot.sessions" holding 1 entry
      And its first line reports "snapshot.sessions[0].name" containing "/sessions/steady-lunar-pike"

  Rule: The daemon is the user's; deck waits for one, never starts one, and is pushed from its projection

    Scenario: With no daemon serving, deck waits and starts none, saying so once
      # new: DRAFT; owner ruling: it waits.
      Given an initialized ctxloom project
      And no ctxloom daemon is serving for this home
      When I start "ctxloom deck --format json" and read its output as it streams
      Then its first line has "waiting" set, and no other field
      And that line reports "waiting.reason" as "no ctxloom daemon is serving"
      And no ctxloom daemon was started
      And the command is still running two seconds later, and has printed no other line

    Scenario: When a daemon is reached, the stream goes on as usual with its snapshot
      # new: DRAFT.
      Given an initialized ctxloom project
      And no ctxloom daemon is serving for this home
      And I start "ctxloom deck --format json" and read its output as it streams
      When a ctxloom daemon starts serving for this home, hosting a child "brisk-copper-moth" of "amber-quiet-heron"
      Then within 10 seconds a line has "snapshot" set
      # The daemon may snapshot before the child registers: then the session is a change.
      And within 10 seconds a line reports the session "brisk-copper-moth" as "STATE_LIVE", in a snapshot or a change

    Scenario: On the screen, waiting is an empty inbox and a status line, then the inbox
      # new: DRAFT texts.
      Given an initialized ctxloom project
      And no ctxloom daemon is serving for this home
      When I start "ctxloom deck --format text" in a terminal and read its frames
      Then the first frame has no row, and a line "waiting for a ctxloom daemon"
      When a ctxloom daemon starts serving for this home, hosting a child "brisk-copper-moth" of "amber-quiet-heron"
      Then a later frame has a row for "brisk-copper-moth" and no line "waiting for a ctxloom daemon"

    Scenario: A draining daemon is not deck's to use: it waits for the next one
      # new: DRAFT; a draining daemon refuses every new call, so deck waits as if none served.
      Given a ctxloom daemon is serving for this home, draining, and hosting a child "brisk-copper-moth" that does not end its turn
      When I start "ctxloom deck --format json" and read its output as it streams
      Then its first line has "waiting" set, and no other field

    Scenario: A daemon that dies under the stream puts it back to waiting, and the next daemon's snapshot is the truth
      # new: DRAFT; replaces the stream's failure, exit 10.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" that is open and idle
      And I start "ctxloom deck --format json" and read its output as it streams
      When the daemon is killed outright
      Then within 10 seconds a line has "waiting" set
      And every line it printed is one whole JSON object
      When a ctxloom daemon starts serving for this home
      Then within 10 seconds a line has "snapshot" set

    Scenario: A change is pushed to the stream, not found by a round
      # new: DRAFT; the watch is woken by the projector's fold. Under test-support the daemon's round period is set to an hour (DRAFT step), so only a push can deliver it.
      Given an initialized ctxloom project
      And the daemon's round period is an hour
      And a child "brisk-copper-moth" of "amber-quiet-heron" that is open and idle
      And I start "ctxloom deck --format json" and read its output as it streams
      When a child "quiet-silver-fern" of "amber-quiet-heron" is launched
      Then within 5 seconds a line has "session_changed.session.name" containing "/sessions/quiet-silver-fern"

    Scenario: An ask, its answer and a session's removal are pushed the same way
      # new: DRAFT.
      Given an initialized ctxloom project
      And the daemon's round period is an hour
      And a child "brisk-copper-moth" of "amber-quiet-heron" that is open and idle
      And I start "ctxloom deck --format json" and read its output as it streams
      When the engine of "brisk-copper-moth" asks to run "Bash" with "rm -rf build/"
      Then within 5 seconds a line has "approval_asked.approval.child" containing "/sessions/brisk-copper-moth"
      When I run "ctxloom session answer --session brisk-copper-moth allow-once"
      Then within 5 seconds a line has "approval_settled.approval.state" as "answered"

    Scenario: Stopping the stream with SIGINT ends it, exit 128 plus the signal
      # new: DRAFT; ruling 114's signal exit.
      Given an initialized ctxloom project
      And I start "ctxloom deck --format json" and read its output as it streams
      When I send it SIGINT
      Then the command exits with code 130
      And the daemon is still serving

  Rule: One test of the real binary under a pseudo-terminal

    The text-frame scenarios above stand a terminal in; this one does not.
    It runs the real binary on a pty (unix only; DRAFT: ruled by the owner as
    a smoke test beside the seam).

    Scenario: On a real pseudo-terminal, deck opens, draws, quits on q, and leaves the terminal as it found it
      # new: DRAFT; the pty smoke test.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" that is open and idle
      And a unix host with a pseudo-terminal
      When I start "ctxloom deck" on a pseudo-terminal of 100 columns and 30 rows
      Then within 10 seconds the terminal shows the row "brisk-copper-moth" and the line "log of"
      And the terminal is on its alternate screen
      When I type "q" on it
      Then the command exits with code 0
      And the terminal is back on its main screen, its modes as they were before

    Scenario: On a real pseudo-terminal, answering an allow-always ask leaves no stray text on the screen
      # new: DRAFT; after the owner saw text at the top of the screen. The screen
      # paints cells at cursor positions only, so no line break may reach the
      # terminal while the screen is up.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" whose engine has asked to run "Bash" with "rm -rf build/"
      And a unix host with a pseudo-terminal
      When I start "ctxloom deck" on a pseudo-terminal of 100 columns and 30 rows
      Then within 10 seconds the terminal shows the row "brisk-copper-moth" and the line "ASK"
      When I type the keys "down" on it
      Then within 10 seconds the terminal shows the row "brisk-copper-moth" and the line "asks of"
      When I type the keys "tab 3" on it
      Then within 10 seconds the terminal shows the row "answered" and the line "allow-always"
      And the terminal drew nothing but by cursor addressing while the screen was up
      When I type "q" on it
      Then the command exits with code 0
