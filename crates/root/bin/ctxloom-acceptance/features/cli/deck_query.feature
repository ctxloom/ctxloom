# world: base
# NOT ported: nothing; the noun is new, and Go had no daemon.

Feature: deck — what the daemon filters, the client sorts, an ask settles, and the log follows

  Filtering, sorting, asks and the log, over the JSON stream.
  The usage, the stream's message and the model are described in deck_stream.feature; the contract is split across deck_*.feature.

  Rule: Filtering is the daemon's, so the snapshot and the changes agree on what is in view

    Scenario Outline: A filter keeps only the sessions that match it
      # new: one filter per field, as the daemon decides it; DRAFT.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" launched on agent "reviewer" with profile "review", whose loadout loaded the bundle "team-rules", on engine "claude-code"
      And a child "quiet-silver-fern" of "amber-quiet-heron" launched on agent "fixer" with profile "fix", whose loadout loaded the bundle "fix-kit", on engine "opencode"
      When I start "ctxloom deck --format json <flag>" and read its output as it streams
      Then its first line reports "snapshot.sessions[name$=/sessions/<kept>]" as present
      And its first line reports no "snapshot.sessions[name$=/sessions/<dropped>]"

      Examples:
        | flag                        | kept              | dropped           |
        | --agent reviewer            | brisk-copper-moth | quiet-silver-fern |
        | --profile fix               | quiet-silver-fern | brisk-copper-moth |
        | --tag team-rules            | brisk-copper-moth | quiet-silver-fern |
        | --engine opencode           | quiet-silver-fern | brisk-copper-moth |
        | --owner amber-quiet-heron   | quiet-silver-fern | amber-quiet-heron |

    Scenario: Flags of different kinds are an AND, and a flag given twice is an OR
      # new: the combination rule; DRAFT.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" launched on agent "reviewer" with profile "review", whose loadout loaded the bundle "team-rules", on engine "claude-code"
      And a child "quiet-silver-fern" of "amber-quiet-heron" launched on agent "fixer" with profile "fix", whose loadout loaded the bundle "fix-kit", on engine "opencode"
      When I start "ctxloom deck --format json --agent reviewer --agent fixer --engine opencode" and read its output as it streams
      Then its first line has "snapshot.sessions" holding 1 entry
      And its first line reports "snapshot.sessions[0].name" containing "/sessions/quiet-silver-fern"

    Scenario: --owner keeps a session's children, the subtree scope its whole tree
      # new: the owner tree; DRAFT.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron"
      And a child "quiet-silver-fern" of "brisk-copper-moth"
      When I start "ctxloom deck brisk-copper-moth --tree --format json" and read its output as it streams
      Then its first line has "snapshot.sessions" holding 2 entries
      And its first line reports "snapshot.sessions[name$=/sessions/brisk-copper-moth]" as present
      And its first line reports "snapshot.sessions[name$=/sessions/quiet-silver-fern]" as present
      When I start "ctxloom deck --format json --owner brisk-copper-moth" and read its output as it streams
      Then its first line has "snapshot.sessions" holding 1 entry
      And its first line reports "snapshot.sessions[0].name" containing "/sessions/quiet-silver-fern"

    Scenario: The filter applies to changes too: a grandchild never arrives under --owner, a child does
      # new: DRAFT.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" that is open and idle
      And I start "ctxloom deck --format json --owner amber-quiet-heron" and read its output as it streams
      When a child "quiet-silver-fern" of "brisk-copper-moth" is launched
      Then within 10 seconds no line names "/sessions/quiet-silver-fern"
      When a child "steady-lunar-pike" of "amber-quiet-heron" is launched
      Then within 10 seconds a line has "session_changed.session.name" containing "/sessions/steady-lunar-pike"

    Scenario: An ask outside the filter is sent all the same
      # new: Captain's ruling 2026-12-15: filters narrow the session table, never the asks, so a
      # waiting ask is never unseen. Replaces "An ask outside the filter is not sent".
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" launched on agent "reviewer"
      And a child "quiet-silver-fern" of "amber-quiet-heron" launched on agent "fixer"
      And I start "ctxloom deck --format json --agent reviewer" and read its output as it streams
      When the engine of "quiet-silver-fern" asks to run "Bash" with "make release"
      Then within 10 seconds a line has "approval_asked.approval.child" containing "/sessions/quiet-silver-fern"
      When the engine of "brisk-copper-moth" asks to run "Bash" with "rm -rf build/"
      Then within 10 seconds a line has "approval_asked.approval.child" containing "/sessions/brisk-copper-moth"
      And no line read has "session_changed.session.name" containing "/sessions/quiet-silver-fern"

    Scenario: --state refuses a word that is not a state, before any daemon is reached
      # new: as `session list --state`; DRAFT code.
      Given an initialized ctxloom project
      And no ctxloom daemon is serving for this home
      When I run "ctxloom deck --format json --state running"
      Then the command exits with code 48
      And the output contains "live, ended, unknown"
      And no ctxloom daemon was started

    Scenario: --owner names a session this project has, or is refused
      # new: DRAFT code `session-cli-deck-session-unknown`.
      Given an initialized ctxloom project
      And a ctxloom daemon is serving for this home, hosting nothing
      When I run "ctxloom deck --format json --owner nobody-here-today"
      Then the command exits with code 48
      And the refusal is "session-cli-deck-session-unknown"
      And the output contains "nobody-here-today"

  Rule: Sorting is the client's, and orders the snapshot

    Scenario Outline: --sort orders the snapshot's sessions by a column
      # new: DRAFT.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" launched on agent "reviewer" on engine "claude-code", started first
      And a child "quiet-silver-fern" of "amber-quiet-heron" launched on agent "fixer" on engine "opencode", started second
      When I start "ctxloom deck --format json --owner amber-quiet-heron --sort <sort>" and read its output as it streams
      Then its first line reports "snapshot.sessions[0].name" containing "<first>"

      Examples:
        | sort          | first             |
        | started       | quiet-silver-fern |
        | started:asc   | brisk-copper-moth |
        | name          | brisk-copper-moth |
        | name:desc     | quiet-silver-fern |
        | agent         | quiet-silver-fern |
        | engine:desc   | quiet-silver-fern |

    Scenario: With no --sort the snapshot is the most recently started first
      # new: DRAFT; the listing's own order (`ListSessions`).
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron", started first
      And a child "quiet-silver-fern" of "amber-quiet-heron", started second
      When I start "ctxloom deck --format json --owner amber-quiet-heron" and read its output as it streams
      Then its first line reports "snapshot.sessions[0].name" containing "/sessions/quiet-silver-fern"

    Scenario: A sort column that is not one is refused, naming the columns
      # new: DRAFT code `session-cli-deck-unknown-sort-column`.
      Given an initialized ctxloom project
      When I run "ctxloom deck --format json --sort mood"
      Then the command exits with code 48
      And the refusal is "session-cli-deck-unknown-sort-column"
      And the output contains "name, state, agent, profile, engine, owner, started"

  Rule: Asks arrive, settle and expire in the stream, and are answered as the user

    Scenario: The snapshot holds the asks already waiting, each with its options
      # new: DRAFT.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" whose engine has asked to run "Bash" with "rm -rf build/"
      When I start "ctxloom deck --format json" and read its output as it streams
      Then its first line has "snapshot.approvals" holding 1 entry
      And its first line reports "snapshot.approvals[0].name" containing "/approvals/ask-"
      And its first line reports "snapshot.approvals[0].child" containing "/sessions/brisk-copper-moth"
      And its first line reports "snapshot.approvals[0].tool_name" as "Bash"
      And its first line reports "snapshot.approvals[0].options" holding 4 entries

    Scenario: An ask made while it streams arrives as approval_asked
      # new: DRAFT.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" that is open and idle
      And I start "ctxloom deck --format json" and read its output as it streams
      When the engine of "brisk-copper-moth" asks to run "Bash" with "rm -rf build/"
      Then within 10 seconds a line has "approval_asked.approval.name" containing "/approvals/ask-"
      And that line reports "approval_asked.approval.input_excerpt" containing "rm -rf build/"
      And that line reports "approval_asked.approval.options[0].id" as "allow-once"
      And that line reports "approval_asked.approval.options[3].id" as "deny"

    Scenario: An answer made elsewhere arrives as approval_settled, naming the option
      # new: DRAFT; the answer is `session answer`'s, unchanged.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" whose engine has asked to run "Bash" with "rm -rf build/"
      And I start "ctxloom deck --format json" and read its output as it streams
      And I note the ask named by the first line's "snapshot.approvals[0].name" as "the ask"
      When I run "ctxloom session answer {the ask} allow-once"
      Then within 10 seconds a line has "approval_settled.approval.name" as "{the ask}"
      And that line reports "approval_settled.approval.state" as "answered"
      And that line reports "approval_settled.approval.option" as "allow-once"

    Scenario: An ask nobody answers arrives as approval_settled, expired
      # new: DRAFT; the time is the engine's `approval_timeout`.
      Given an initialized ctxloom project whose project config says "engines.claude-code.approval_timeout: 2s"
      And a child "brisk-copper-moth" of "amber-quiet-heron" whose engine has asked to run "Bash" with "rm -rf build/"
      And I start "ctxloom deck --format json" and read its output as it streams
      When the ask's time runs out
      Then within 10 seconds a line has "approval_settled.approval.state" as "expired"

    Scenario: An ask withdrawn by an interrupt arrives as approval_settled, withdrawn
      # new: DRAFT.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" whose engine has asked to run "Bash" with "rm -rf build/"
      And I start "ctxloom deck --format json" and read its output as it streams
      When I run 'ctxloom session send --session brisk-copper-moth interrupt "stop and look at main.rs"'
      Then the child's engine cancelled its approval prompt call
      And within 10 seconds a line has "approval_settled.approval.state" as "withdrawn"

    Scenario: The stream is read-only: it has no way to answer, and an answer is the session verb's
      # new: DRAFT; the plugin answers by running the verb, which any process of the user can.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" whose engine has asked to run "Bash" with "rm -rf build/"
      And I start "ctxloom deck --format json" and read its output as it streams
      When I write "allow-once" to its input
      Then the ask is still waiting under "amber-quiet-heron"

  Rule: --log follows one session's log: its transcript lines and its daemon's events, in the order they happened

    Scenario: The log starts with what is already there, then follows
      # new: DRAFT; needs `WatchSessionLog`, which nothing serves today.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" whose hooks delivered the prompt "review the migration"
      When I start "ctxloom deck --format json --log brisk-copper-moth" and read its output as it streams
      Then its first line has "snapshot" set
      And the next line reports "log.session" containing "/sessions/brisk-copper-moth"
      And that line reports "log.entry.lifecycle.kind" as "KIND_STARTED"
      And a later line reports "log.entry.prompt.text" as "review the migration"
      And that line has no "log.entry.harp", "log.entry.engine" or "log.entry.session_id"
      When "brisk-copper-moth" says "the migration is reversible"
      Then within 10 seconds a line reports "log.entry.words.text" as "the migration is reversible"

    Scenario: Each log entry moves the session's change time
      # new: owner 2026-11-27: the age is the time since the last activity, so every entry
      # (prompt, words, tool call, turn end) resets it. The change time is the time of the
      # newest entry, said in the json.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" that is open and idle
      And I start "ctxloom deck --format json --log brisk-copper-moth" and read its output as it streams
      When "brisk-copper-moth" is given the prompt "build it"
      Then within 10 seconds a line reports "session_changed.session.activity" as "ACTIVITY_WORKING"
      And the change time of "brisk-copper-moth" in that line is the time of the log line holding "build it"
      When "brisk-copper-moth" says "all built"
      Then within 10 seconds a line reports "session_changed.session.activity" as "ACTIVITY_WORKING"
      And the change time of "brisk-copper-moth" in that line is the time of the log line holding "all built"
      When the turn of "brisk-copper-moth" ends
      Then within 10 seconds a line reports "session_changed.session.activity" as "ACTIVITY_IDLE"

    Scenario Outline: The daemon's events for a session are in its log
      # new: DRAFT; the events the owner named: started, exited, re-hosted, an ask arriving or settling.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" that is open and idle
      And I start "ctxloom deck --format json --log brisk-copper-moth" and read its output as it streams
      When <cause>
      Then within 10 seconds a line reports "<path>" as "<value>"

      Examples:
        | cause                                                                  | path                       | value    |
        | "brisk-copper-moth"'s run ends                                         | log.entry.lifecycle.kind   | KIND_EXITED   |
        | the daemon is stopped and the next daemon re-hosts "brisk-copper-moth" | log.entry.lifecycle.kind   | KIND_REHOSTED |
        | the engine of "brisk-copper-moth" asks to run "Bash" with "make test"  | log.entry.ask.state        | STATE_ASKED    |
        | the ask is answered "allow-once"                                       | log.entry.ask.state        | STATE_ANSWERED |

    Scenario: Entries are in the order they happened, whichever kind they are
      # new: DRAFT; one timeline, not two lists.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" that is open and idle
      And I start "ctxloom deck --format json --log brisk-copper-moth" and read its output as it streams
      When "brisk-copper-moth" says "done" and its run then ends
      Then within 10 seconds the log lines read are, in order, a transcript line holding "done", then a daemon entry "exited"
      And the log lines' "time" never go back

    Scenario: A log asked for a session nobody has is refused
      # new: DRAFT code `session-cli-deck-session-unknown`.
      Given an initialized ctxloom project
      And a ctxloom daemon is serving for this home, hosting nothing
      When I run "ctxloom deck --format json --log nobody-here-today"
      Then the command exits with code 48
      And the refusal is "session-cli-deck-session-unknown"

    Scenario: Without --log the stream carries no log entries
      # new: the log is for the one session looked at, not every session's, DRAFT.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" that is open and idle
      And I start "ctxloom deck --format json" and read its output as it streams
      When "brisk-copper-moth" says "hello"
      Then within 3 seconds no line has "log" set

