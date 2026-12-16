# world: base
# Ported from cli/session.feature (rev f36e8dfb2)
# NOT ported: the Rule tagged @pending (control): not turned on yet.
#   The reading Rule is on, its listings in the daemon's shape (owner,
#   2026-11-13).
#   The rest of Go's file is in the files that say `Ported from cli/session.feature`.
#   Left out: the `session remove` Rule (retired: `session remove`
#   is the one destroyer, cli/session_purge.feature) and the `session adopt`
#   Rule (dropped: it repaired transcripts a Go defect orphaned).
#   Left out: the `session asks` Rule (Go's coordinator's, readable
#   only): the contract is cli/session_approvals.feature.
# Ported from journeys/j001200_recall.feature (its empty search, the last scenario of the reading Rule)

@doc
Feature: session — the record of what your assistant did, and the tools to prune it

  Every `ctxloom run` mints a harp-named session and writes down what
  happened. The `session` noun is how you read that record back and how you
  throw parts of it away. Reading is free; every destroyer reports first and
  changes nothing until you say `--yes`.

  This is the comprehensive per-noun spec: what the noun DOES, leaf by leaf,
  hermetically against seeded sessions in the session index, which is
  folded from the session events in the project's store: listing, searching
  and showing a session, and its transcript and the listing of which
  sessions have one, are queries of the user's
  daemon, which alone opens the store and keeps those read models warm
  (cli/daemon.feature), never a file in the session's directory. Its writes
  (`keep`, `rename`, `import`) are commands sent to the same daemon, the
  store's one writer (cli/daemon.feature, "Every write to the store is a
  command sent to the daemon"). The
  narrative versions — Alice
  recalling a conversation from March, Alice closing a shipped workstream out
  — are journeys/j001200_recall.feature and j001300_closeout.feature, which
  assert what a PERSON sees.

  Surfaces covered here:

    ctxloom session                     (bare: lists)
    ctxloom session list [--state live|ended|unknown] [--ended] [--oneshots]
    ctxloom session show <harp>
    ctxloom session title <harp> <title>
    ctxloom session keep <harp> [--undo]
    ctxloom session pause|resume|stop <harp>
    ctxloom session send --session <harp> {wake|steer|urgent|interrupt} "<text>"
    ctxloom session list <word>... [--state live|ended|unknown] [--ended] [--oneshots]
    ctxloom session transcript              (bare: lists)
    ctxloom session transcript list [--session <harp>]
    ctxloom session transcript show <harp>
    ctxloom session transcript watch <harp>
    ctxloom session worktrees               (bare: lists)
    ctxloom session worktrees list [--session <harp>]
    ctxloom session remove --session <harp> | --older-than <age> [--yes]

  Rule: Reading the record touches nothing

    Scenario: The bare noun lists the sessions that have not ended
      Given an initialized ctxloom project
      And a session "amber-swift-owl" with a transcript that is running again
      And a finished session "brisk-copper-moth" with a transcript
      When I run "ctxloom session"
      Then the command succeeds
      And the output contains "amber-swift-owl"
      And the output does not contain "brisk-copper-moth"

    Scenario: --all reaches past the current project
      Given an initialized ctxloom project
      And a recorded session "amber-swift-owl"
      When I run "ctxloom session list --ended --all"
      Then the command succeeds
      And the output contains "amber-swift-owl"

    # Tabled by format: `session list` is wired to emit(), so off a terminal
    # (which this harness always is) the no-flag row now gets the JSON rows
    # array (empty here), not the "(no sessions)" text line. Reuses the
    # branch's shared empty-collection step rather than a new spelling.
    # The daemon's listing shape (owner, 2026-11-13: rewritten from the
    # rows with `harp` that it answered before the merge): its proto3 JSON,
    # `{sessions: [{name, uid, state: STATE_LIVE|STATE_ENDED|STATE_UNKNOWN}]}`, `{"sessions": []}` when empty.
    Scenario Outline: A fresh project has recorded nothing
      Given an initialized ctxloom project
      When I run "ctxloom <flags> session list"
      Then the command succeeds
      And the output reports "sessions" as empty, saying "no sessions"

      @json-default
      Examples: no --format at all takes the derived default off a terminal; an explicit one wins in both directions
        | flags         |
        |               |
        | --format json |
        | --format text |

    # A session's title is the first thing its user asked, read from its
    # recorded transcript: the listing, the search and `show` all carry it.
    # The daemon's listing shape (owner, 2026-11-13: rewritten from the
    # rows with `harp` that it answered before the merge): its proto3 JSON,
    # `{sessions: [{name, uid, state: STATE_LIVE|STATE_ENDED|STATE_UNKNOWN}]}`, `{"sessions": []}` when empty.
    Scenario: Showing a session prints its record, titled by its first prompt
      Given an initialized ctxloom project
      And a recorded session "amber-swift-owl"
      When I run "ctxloom session show amber-swift-owl --format text"
      Then the command succeeds
      And the output contains "Seeded prompt for amber-swift-owl."
      And the output contains "engine:"
      When I run "ctxloom session list --ended --format json"
      Then the output reports "sessions[name=projects/{project}/sessions/amber-swift-owl].summary" as "Seeded prompt for amber-swift-owl."

    # D30: a message sent a session waits until a turn carries it (a wake to a
    # primary stays there until its next prompt, visibly), and `show` lists
    # what waits, each with its delivery and the first line of its text; none,
    # no line.
    Scenario: Showing a session lists the messages not fed to a run yet
      # new: the daemon's one message type (D12, D28) and its pending list (D30); Go had an inbox instead
      # changed: a message is pending until its run records it fed (a queued turn nothing has fed is still pending), not until a turn carries it
      Given an initialized ctxloom project
      And a recorded session "amber-swift-owl"
      And the session "amber-swift-owl" was sent a wake "m1" saying "when you are next on"
      When I run "ctxloom session show amber-swift-owl --format text"
      Then the command succeeds
      And the output contains "pending:  1 message not fed to a run yet"
      And the output contains "m1 (wake): when you are next on"

    # The index says ended; the run record says running. The record wins in the
    # listing too: ended_at is when the LAST run ended and a resume keeps it,
    # so it is no answer to "is this running now". The state is the run record's
    # verdict — an open run is live, an end on record is ended, neither is unknown — and a
    # live session's end is blank rather than a stamp from its previous run.
    # The daemon's listing shape (owner, 2026-11-13: rewritten from the
    # rows with `harp` that it answered before the merge): its proto3 JSON,
    # `{sessions: [{name, uid, state: STATE_LIVE|STATE_ENDED|STATE_UNKNOWN}]}`, `{"sessions": []}` when empty.
    Scenario: The listing takes each session's state from its run record, not its end stamp
      Given an initialized ctxloom project
      And a session "amber-swift-owl" with a transcript that is running again
      And a finished session "brisk-copper-moth" with a transcript
      And a session "calm-dusty-wren" with no run and no end on record
      When I run "ctxloom session list --ended --all --format json"
      Then the command succeeds
      And the output reports "sessions[name=projects/{project}/sessions/amber-swift-owl].state" as "STATE_LIVE"
      And the output reports no "sessions[name=projects/{project}/sessions/amber-swift-owl].end_time"
      And the output reports "sessions[name=projects/{project}/sessions/brisk-copper-moth].state" as "STATE_ENDED"
      And the output reports "sessions[name=projects/{project}/sessions/calm-dusty-wren].state" as "STATE_UNKNOWN"
      When I run "ctxloom session list --ended --all --format text"
      Then the command succeeds
      And the output contains "STATE"

    # The daemon's listing shape (owner, 2026-11-13: rewritten from the
    # rows with `harp` that it answered before the merge): its proto3 JSON,
    # `{sessions: [{name, uid, state: STATE_LIVE|STATE_ENDED|STATE_UNKNOWN}]}`, `{"sessions": []}` when empty.
    Scenario Outline: --state keeps only the sessions in that state
      Given an initialized ctxloom project
      And a session "amber-swift-owl" with a transcript that is running again
      And a finished session "brisk-copper-moth" with a transcript
      And a session "calm-dusty-wren" with no run and no end on record
      When I run "ctxloom session <leaf> --all --state <state> --format json"
      Then the command succeeds
      And the output reports "sessions[name=projects/{project}/sessions/<kept>].state" as "<shown>"
      And the output reports no "sessions[name=projects/{project}/sessions/<dropped1>]"
      And the output reports no "sessions[name=projects/{project}/sessions/<dropped2>]"

      Examples: both forms of the listing filter the same way
        | leaf           | state   | shown   | kept              | dropped1          | dropped2          |
        | list           | live    | STATE_LIVE    | amber-swift-owl   | brisk-copper-moth | calm-dusty-wren   |
        | list           | ended   | STATE_ENDED   | brisk-copper-moth | amber-swift-owl   | calm-dusty-wren   |
        | list           | unknown | STATE_UNKNOWN | calm-dusty-wren   | amber-swift-owl   | brisk-copper-moth |
        | list seeded    | live    | STATE_LIVE    | amber-swift-owl   | brisk-copper-moth | calm-dusty-wren   |
        | list seeded    | ended   | STATE_ENDED   | brisk-copper-moth | amber-swift-owl   | calm-dusty-wren   |

    # One rule across `session list` (with or without words), the MCP `session_list`
    # and `ctxloom deck` (cli/top.feature): a session whose record proves it
    # ended is left out unless `--ended` asks for it; `--state ended` names it
    # too. `--ended` and `--oneshots` are independent filters. `session
    # transcript list` is the transcript inventory and names them all.
    Scenario Outline: Ended sessions are left out unless --ended asks for them
      Given an initialized ctxloom project
      And a session "amber-swift-owl" with a transcript that is running again
      And a finished session "brisk-copper-moth" with a transcript
      And a session "calm-dusty-wren" with no run and no end on record
      When I run "ctxloom session <leaf> --all --format json"
      Then the command succeeds
      And the output reports "sessions[name=projects/{project}/sessions/amber-swift-owl].state" as "STATE_LIVE"
      And the output reports no "sessions[name=projects/{project}/sessions/brisk-copper-moth]"
      When I run "ctxloom session <leaf> --all --ended --format json"
      Then the command succeeds
      And the output reports "sessions[name=projects/{project}/sessions/brisk-copper-moth].state" as "STATE_ENDED"
      And the output reports "sessions[name=projects/{project}/sessions/amber-swift-owl].state" as "STATE_LIVE"

      Examples: both listings leave the ended out
        | leaf          |
        | list          |
        | list seeded   |

    # A word filters on a session's summary, which is its first prompt, and a session with no run
    # has none: it is found by the bare listing.
    Scenario: A session with no run and no end on record is listed among the sessions not ended
      Given an initialized ctxloom project
      And a session "amber-swift-owl" with a transcript that is running again
      And a finished session "brisk-copper-moth" with a transcript
      And a session "calm-dusty-wren" with no run and no end on record
      When I run "ctxloom session list --all --format json"
      Then the command succeeds
      And the output reports "sessions[name=projects/{project}/sessions/calm-dusty-wren].state" as "STATE_UNKNOWN"
      And the output reports no "sessions[name=projects/{project}/sessions/brisk-copper-moth]"

    Scenario: --state refuses a word that is not a state
      Given an initialized ctxloom project
      When I run "ctxloom session list --state running"
      Then the command fails
      And the output contains "live, ended, unknown"

    # "Nothing matched" and "the search did not run" must not look the same:
    # an empty result is said in so many words, never answered with no output.
    Scenario: A query that matches nothing says so rather than printing nothing
      # substitution: a recorded session the query does not match stands in for the journey's March fixture.
      Given an initialized ctxloom project
      And a recorded session "amber-swift-owl"
      When I run "ctxloom session list J001200-MATCHES-ABSOLUTELY-NOTHING --ended"
      Then the command succeeds
      And ctxloom says plainly that nothing matched

  Rule: A rename sets the title; the harp is permanent

    A session's harp is minted once and never changes (S42), so its name,
    `projects/{project}/sessions/{session}`, never does either (owner S55,
    2026-11-12). `session title <harp> <title>` sets the free-text title
    shown in its place of the first prompt; the harp, the session's
    directory, its lock and its output folder (`<project>/<output.dir>/<harp>`)
    stay where they were. The harp-changing `session edit --name` is gone.

    # The daemon's listing shape (owner, 2026-11-13: rewritten from the
    # rows with `harp` that it answered before the merge): its proto3 JSON,
    # `{sessions: [{name, uid, state: STATE_LIVE|STATE_ENDED|STATE_UNKNOWN}]}`, `{"sessions": []}` when empty.
    @json-default
    Scenario: A rename sets the title, and the harp, its directory and its output folder stay
      # new: S55, a harp is permanent; replaces "--name renames the harp and moves its output folder".
      Given an initialized ctxloom project
      And a finished session "amber-swift-owl" with a transcript and a summary an older ctxloom left
      When I run 'ctxloom session title amber-swift-owl "the auth refactor"'
      Then the command succeeds
      And the output contains "the auth refactor"
      And the output file "essence.md" of session "amber-swift-owl" exists
      When I run "ctxloom session list --ended --all"
      Then the output reports "sessions[name=projects/{project}/sessions/amber-swift-owl].name" as "projects/{project}/sessions/amber-swift-owl"

    Scenario: The harp-changing edit is gone, not hidden
      # new: S55; replaces "The old rename verb is gone, not hidden".
      Given an initialized ctxloom project
      And a recorded session "amber-swift-owl"
      When I run "ctxloom session edit amber-swift-owl --name bright-keen-hawk"
      Then the command fails
      And the output contains "unknown command"

    Scenario: Renaming a session nobody recorded fails
      # new: S55; replaces "Editing a session nobody recorded fails".
      Given an initialized ctxloom project
      When I run 'ctxloom session title no-such-harp "a title"'
      Then the command fails
      And the output contains "no-such-harp"

  Rule: The transcript is a population of its own

    A session's recorded conversation has its own listing, its own stream and
    its own destroyer, so it gets its own sub-noun. `session transcript`
    named alone lists — the same bare-noun answer `remote` gives.

    Scenario: The bare sub-noun lists which sessions have a transcript
      Given an initialized ctxloom project
      And a recorded session "amber-swift-owl"
      When I run "ctxloom session transcript"
      Then the command succeeds
      And the output contains "amber-swift-owl"

    # A session whose transcript was never captured is listed SAYING SO.
    # Omitting it would make "nothing was captured" read identically to
    # "there are no sessions".
    Scenario: A session with no captured transcript is still named
      Given an initialized ctxloom project
      And a recorded session "amber-swift-owl" for backend "claude-code"
      When I run "ctxloom session transcript list"
      Then the command succeeds
      And the output reports "sessions[0].name" containing "/sessions/amber-swift-owl"
      And the output reports no "sessions[0].transcript_captured"

    Scenario: The harp is a positional, and an unknown one fails
      Given an initialized ctxloom project
      When I run "ctxloom session transcript list --session no-such-harp"
      Then the command fails
      And the output contains "no-such-harp"

    # Off a terminal (which this harness always is) show's default is NDJSON:
    # the whole transcript, and nothing else, on stdout, then exit.
    Scenario: Show prints the whole transcript and exits, ready for a pipe
      Given an initialized ctxloom project
      And a recorded session "amber-swift-owl"
      When I run "ctxloom session transcript show amber-swift-owl"
      Then the command succeeds
      And every line of stdout is a JSON object
      And the output contains "Seeded prompt for amber-swift-owl."

    Scenario: Watching moved under the transcript it watches
      Given an initialized ctxloom project
      And a recorded session "amber-swift-owl"
      When I run "ctxloom session watch amber-swift-owl"
      Then the command fails
      And the output contains "unknown command"

  @pending
  Rule: Pending (not built): session pause/resume

    The daemon has no pause (OD-45 dropped holds; a run is stopped or it is
    not): `session pause` and `session resume` are no verb of the CLI yet.

    Scenario: Pausing a running session holds it until she resumes it
      # new: session pause.
      Given an initialized ctxloom project
      And a session "amber-swift-owl" that is running
      When Alice pauses it:
        """
        ctxloom session pause amber-swift-owl
        """
      Then the command succeeds
      And the session "amber-swift-owl" is shown paused by her

    Scenario: Resuming a paused session lets it go again
      # new: session resume.
      Given an initialized ctxloom project
      And a session "amber-swift-owl" that Alice has paused
      When Alice resumes it:
        """
        ctxloom session resume amber-swift-owl
        """
      Then the command succeeds
      And the session "amber-swift-owl" is shown running

  Rule: A running session is stopped by its harp

    An agent is a definition; a running session is the thing Alice steers.
    `session stop` names a running session by its harp, such as a child her
    orchestrator delegated to: its engine exits and its run ends, and
    nothing starts it again. `session send` is cli/session_children.feature's.

    # DRAFT (the Givens and the Then name the child the harness hosts, in the
    # words of cli/session_children.feature; the scenarios after this one are
    # new, owner decision 2026-11-20, `session stop` before main).
    Scenario: Stopping a running session ends it
      # new: session stop.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" that is in the middle of a turn
      When Alice stops it:
        """
        ctxloom session stop brisk-copper-moth
        """
      Then the command succeeds
      And "brisk-copper-moth"'s assistant was asked to stop, and has exited
      And the session "brisk-copper-moth" is shown ended

    Scenario: Stopping a session twice stops it once
      # new: a stop is keyed by the run it stops.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" that is in the middle of a turn
      When I run "ctxloom session stop brisk-copper-moth --format text"
      And I run "ctxloom session stop brisk-copper-moth --format text"
      Then the command succeeds
      And the output contains "no run of it to stop"

    Scenario: Stopping a session nobody recorded is refused
      # new: a name nobody has.
      Given an initialized ctxloom project
      When I run "ctxloom session stop brisk-copper-moth"
      Then the command exits with code 48
      And the output contains "no session is named brisk-copper-moth"

    Scenario Outline: A session nobody recorded is named as the user typed it, never by its resource name
      # new: the refusal's words and its args say the harp the user typed; the resource name stays the daemon's.
      Given an initialized ctxloom project
      When I run "ctxloom session <verb> brisk-copper-moth --format text"
      Then the command exits with code 48
      And the output contains "no session is named brisk-copper-moth"
      And the output does not contain "projects/"

      Examples:
        | verb |
        | show |
        | stop |

    Scenario: Stopping a session the daemon does not run is refused, and says what to do
      # new: a terminal session is stopped from its own terminal.
      Given an initialized ctxloom project
      And a session "amber-swift-owl" that is still running
      When I run "ctxloom session stop amber-swift-owl --format text"
      Then the command exits with code 48
      And the output contains "amber-swift-owl is a terminal session run by its own ctxloom process"
      And the output contains "note: end the session and resume it with `ctxloom run --session amber-swift-owl`"

  @pending
  Rule: Pending (not built): the answer to a send

    The daemon's `session send` is built and covered, with every delivery, by
    cli/session_children.feature. What is not built is the answer coming
    back as a message that quotes the question: a child's reply is in its
    transcript (what its hooks heard) and its owner is told only that its
    turn finished, never the reply's text.

    Scenario: Sending a running session a question returns at once, and its answer arrives later
      # new: session send.
      Given an initialized ctxloom project
      And a session "amber-swift-owl" that is running
      When Alice asks it a question:
        """
        ctxloom session send --session amber-swift-owl wake "which migration path?"
        """
      Then the command succeeds without waiting for the answer
      And the session's answer, when it comes, quotes "which migration path?"
