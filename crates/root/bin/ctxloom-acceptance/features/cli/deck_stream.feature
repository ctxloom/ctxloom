# world: base
# NOT ported: nothing; the noun is new, and Go had no daemon.

Feature: deck — the JSON stream: a snapshot first, then what changes, in one scope or a whole list

  # DRAFT: this whole file, and every name, code and text in it, is a draft
  # for the owner's review. Its steps are new and undefined, so each scenario
  # is red until `ctxloom deck` is built. The two proto drafts it implies
  # (`TopEvent`, `WatchTop`, `WatchSessionLog`, and `Session`'s new fields)
  # are named below and in the report that came with it; no proto exists yet.

  `ctxloom deck` is the management view of what the user's daemon hosts. It is
  a client of the daemon's `ctxloom.v1` service like every other verb. The
  JSON stream only READS: it writes the watch's events and sends nothing to
  the daemon. The full-screen form also acts as the user: it ANSWERS
  permission asks, as `ctxloom session answer` does, and its hotkeys send a
  message to the selected session (`m`, as `session send` does), close it
  after asking (`c`) and stop its run after asking (`x`), as described in
  deck_screen_asks.feature. Neither form restarts a session.

    ctxloom deck [<harp>|<session name> [--tree]] [--here] [--format json|text]
                [--ended] [--state <state>]... [--agent <agent>]... [--profile <profile>]...
                [--tag <tag>]... [--engine <engine>]... [--owner <harp>]...
                [--sort <column>[:asc|desc]] [--log <harp>]

  THE MODEL (the owner's): an email client whose messages are the sessions.
  The top part is the INBOX: a list, one row per session, sortable and
  filterable like a mail list, the selected row highlighted and moved with
  the keys. The bottom part is the READING PANE of the selected session: its
  waiting permission asks, each answerable there, and its log.

  SCOPE. One API serves three watches; the CLI names the scope, the daemon
  applies it (`WatchTopRequest.scope`, DRAFT):

    ctxloom deck                     the whole list: every session of every
                                    project (`--here`: of the project the
                                    command runs in; `--all` is accepted and
                                    says nothing more)
    ctxloom deck <harp>              ONE session: its row, its asks, its log
    ctxloom deck <harp> --tree       a SUBTREE: that session and every
                                    descendant, with their asks

  A one-session watch carries that session's log without `--log` (it is the
  point of watching one); the other scopes carry a log only for the session
  `--log` names, which must be in scope. Filters and sort apply within the
  scope. FILTERS NARROW THE SESSION TABLE, NEVER THE ASKS: every ask waiting
  in the scope reaches the watch whether or not its session passes the
  filters (a one-shot's ask, an ask of another agent), so no waiting ask is
  unseen; only a scope bounds the asks. `<harp>` is a session of this project; `--all` or `--here` with a
  `<harp>` is a usage error (a session names its own project). A scoped watch is the same `WatchTop` call as the whole list:
  nothing but the scope in its request differs, so a client such as an
  editor's plugin follows one session without the whole list.

  TWO FORMS, ONE NEWS. At a terminal it is a full-screen UI (below). With
  `--format json`, which is also the default off a terminal, it writes a
  STREAM: one proto3 JSON message per line, until it is stopped, for an
  editor's plugin to follow. `--format text` off a terminal is refused: a
  full screen needs a terminal.

  THE STREAM'S MESSAGE is `ctxloom.v2.WatchTopResponse`'s `top_event` (DRAFT), exactly ONE of its
  fields set per line, printed as the message's generated proto3 JSON (proto
  field names, a default left out, an enum by its name, a Timestamp RFC 3339):

    waiting           (only when no daemon is serving) said once, then again
                      whenever the connection is lost: `reason`; no daemon
                      has been reached, so no snapshot is possible
    snapshot          the first line once a daemon is reached: every session
                      that matches, and every ask waiting in the scope (the
                      filters do not narrow the asks)
    session_changed   a session now matching, whole (new, or any field changed)
    session_removed   a session no longer in view: `name`, `reason`
                      (`REASON_LEFT_FILTER`, `REASON_DESTROYED`)
    approval_asked    an ask now waiting: the `Approval`, with its options
    approval_settled  an ask no longer waiting: the `Approval` with its
                      `state` (`answered`, `expired`, `withdrawn`) and `option`
    log               one entry of the log asked for with `--log`: `session`,
                      `time` and `entry`, a typed `LogEntry`: its `time`, its
                      `seq` and ONE arm of `prompt`, `words`, `tool`,
                      `turn_end`, `compaction`, `clear`, `gap`, `lifecycle` or
                      `ask`, with the arm's own fields. Nothing in it names
                      the session, its harp or its engine (the log is the
                      selected session's), and an engine's own data that no
                      arm holds is `entry.extra`, a map keyed `<engine>.<name>`

  A connection to a daemon always begins with a snapshot; there is no resuming. A client
  that reconnects takes a new snapshot as the truth.

  WHERE EACH THING IS DECIDED (DRAFT; the owner's to rule):
  FILTERING is the daemon's, a field of the request (`WatchTopRequest`):
  a session list is unbounded (the store only grows, ended sessions pile
  up), a client filtering would be sent every session and ask of every
  project, and with the daemon deciding, a session that stops matching or
  starts matching is one well-defined event (`session_removed` with
  `REASON_LEFT_FILTER`, `session_changed`) rather than every client re-deriving it.
  The screen's filter keys narrow the rows the watch already gave it (the
  watch's own filters are the command line's, fixed for its life). SORTING is the client's: the stream is a set of
  changes keyed by name, whose order is a matter of presentation. `--sort`
  sets the order of the snapshot's sessions and of the screen's table.

  FILTERS. Flags of different kinds AND; a flag given more than once is an OR
  among its values. `--state` takes `live`, `ended` or `unknown` (as `session
  list`) and, unless given, is every state but `ended` (owner ruling
  2026-12-02: one rule with `session list`; only ENDED is hidden by default).
  `--ended` adds the ended sessions to that default (`WatchTopRequest.ended`,
  as `session list --ended` and the MCP `session_list`'s `ended` do), and `e`
  on the screen turns it on and off, opening the watch again, as the key help
  says; with `--state` given, the states named are the filter and `--ended`
  adds nothing. `--owner <harp>` keeps the
  session's direct children (a subtree is a SCOPE, not a filter, above). SORT COLUMNS: `name`, `state`, `agent`, `profile`, `engine`,
  `owner`, `started` (default `started:desc`).

  SCOPE is every project's (owner ruling 2026-11-30), from any directory,
  a directory in no ctxloom project included; `--here` narrows it to the
  project the command runs in. `<harp>` may also be spelled as the
  session's full name, `projects/{p}/sessions/{s}`, which names its project.
  An ask is answered through its own project, so `deck` answers from any
  directory.

  NO DAEMON, NO PROJECT (owner rulings, DRAFT texts). `deck` never starts a
  daemon, and does not refuse when none is serving: it WAITS for one. While
  it waits, the JSON stream says it once, as a `waiting` line, and prints
  nothing more; the screen shows an empty inbox and a status line `waiting
  for a ctxloom daemon`. When a daemon is reached it streams as usual: the
  snapshot, then changes. A daemon lost under the stream puts it back to
  waiting; the next daemon's snapshot is the truth. Outside a project `deck`
  lists nothing, as `session list` does, and stays open: it is a watch on the
  project of its directory, and receives what is pushed as that project's
  sessions are added, change or are removed.

  PUSHED, NEVER POLLED (the general flow, CLAUDE.md). The rows and asks are
  served from the read models the daemon already keeps, `session-index` and
  `pending-approvals`, with no projector of `deck`'s own (owner ruling
  2026-11-23): each watch registers a wake with them (`Held::watch_into`),
  is woken by the fold itself when either changes, reads them and says what
  differs from what it last said. The log is served from one more read
  model, a per-session TIMELINE projector (`session-timeline`) that folds the
  session stream's lifecycle and capture events and the approvals' events
  into one time-ordered list per session, and wakes the same way; nothing
  new is persisted. A watch whose scope names no project yet (a directory
  outside any) is woken when the project it resolves to is named. The only
  thing that is looked for on a timer is a daemon to wait for, since nothing
  can push before one exists.

  WHAT THE SESSION MESSAGE NEEDS (DRAFT): `Session` has no `agent`,
  `profiles` or `tags` today, and the table, the filters and the sort need
  them. This spec requires `Session.agent`, `Session.profiles` (the profile
  names the launch planned with) and `Session.tags` (owner ruling: the NAMES
  OF THE BUNDLES ITS PROFILES' LOADOUT LOADED; neither the launch's `--tag`s
  nor a profile's `select_tags`), recorded at its mint and carried on every
  read of it. `--tag <bundle>` filters on those names.

  WHAT THE LOG IS (owner ruling 2026-11-23): `WatchTop` carries it, as `log`
  events: the entries of the session a one-session scope names or `--log`
  names, or (`all_logs`, additive) of every session in view, from a
  per-session timeline projector (`session-timeline`) that merges the
  session's lifecycle events, its asks and its transcript entries in the order
  they happened, all one `LogEntry` type. No separate `WatchSessionLog` RPC is served.

  Rule: The JSON stream begins with a snapshot, then says what changes

    Scenario: The first line is a snapshot of this project's live sessions, with their agent, profiles, tags, engine and owner
      # new: `ctxloom deck --format json`, the snapshot; DRAFT.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" launched on agent "reviewer" with profile "review", whose loadout loaded the bundle "team-rules"
      When I start "ctxloom deck --format json" and read its output as it streams
      Then its first line has "snapshot" set, and no other field
      And the first line reports "snapshot.sessions[name$=/sessions/brisk-copper-moth].state" as "STATE_LIVE"
      And the first line reports "snapshot.sessions[name$=/sessions/brisk-copper-moth].owner" containing "/sessions/amber-quiet-heron"
      And the first line reports "snapshot.sessions[name$=/sessions/brisk-copper-moth].agent" as "reviewer"
      And the first line reports "snapshot.sessions[name$=/sessions/brisk-copper-moth].profiles[0]" as "review"
      And the first line reports "snapshot.sessions[name$=/sessions/brisk-copper-moth].tags[0]" as "team-rules"
      And the first line reports "snapshot.sessions[name$=/sessions/brisk-copper-moth].engine" as "claude-code"
      And its first line reports "snapshot.sessions[name$=/sessions/brisk-copper-moth].project_root" as present
      And the first line reports "snapshot.sessions[name$=/sessions/brisk-copper-moth].state_change_time" containing "Z"

    Scenario: With nothing hosted the snapshot is empty, and the stream stays open
      # new: an empty snapshot is `{"snapshot":{}}`, a default left out; DRAFT.
      Given an initialized ctxloom project
      And a ctxloom daemon is serving for this home, hosting nothing
      When I start "ctxloom deck --format json" and read its output as it streams
      Then its first line is exactly '{"snapshot":{}}'
      And the command is still running a second later

    Scenario: Each line is one whole message, and a line with one field set
      # new: the stream is line-delimited JSON, never pretty-printed; DRAFT.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" that is open and idle
      When I start "ctxloom deck --format json" and read its output as it streams
      And a child "quiet-silver-fern" of "amber-quiet-heron" is launched
      Then every line read is one JSON object on one line
      And each line has exactly one of "snapshot", "session_changed", "session_removed", "approval_asked", "approval_settled", "log", "waiting" set
      And no line read holds an escape character, whatever colour the terminal has

    Scenario: Each line is an envelope, whose value is the message
      # new: every invocation's output is the one envelope shape; a stream's line is one.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" that is open and idle
      When I start "ctxloom deck --format json" and read its output as it streams
      Then every line read is an envelope of "ctxloom.v2.WatchTopResponse"

    Scenario: Off a terminal the format is json without being asked
      # new: the default format rule of the vocabulary (§4, `--format`); DRAFT.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" that is open and idle
      When I start "ctxloom deck" with its output not a terminal and read it as it streams
      Then its first line has "snapshot" set, and no other field

    Scenario: A session that starts arrives as session_changed
      # new: a change after the snapshot; DRAFT.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" that is open and idle
      And I start "ctxloom deck --format json" and read its output as it streams
      When a child "quiet-silver-fern" of "amber-quiet-heron" is launched
      Then within 10 seconds a line has "session_changed.session.name" containing "/sessions/quiet-silver-fern"
      And that line reports "session_changed.session.state" as "STATE_LIVE"

    Scenario: A session that ends leaves a live view, and stays in a view that asked for ended ones
      # new: state changes against the default and an explicit --state; DRAFT.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" that is open and idle
      And I start "ctxloom deck --format json" and read its output as it streams
      And I start "ctxloom deck --format json --state live --state ended" and read its output as it streams, calling it "the wide one"
      When "brisk-copper-moth"'s run ends
      Then within 10 seconds a line has "session_removed.name" containing "/sessions/brisk-copper-moth"
      And that line reports "session_removed.reason" as "REASON_LEFT_FILTER"
      And within 10 seconds a line of "the wide one" has "session_changed.session.name" containing "/sessions/brisk-copper-moth"
      And that line reports "session_changed.session.state" as "STATE_ENDED"

    @purge
    Scenario: A destroyed session is removed from every view, with the reason
      # new: DESTROYED against LEFT_FILTER; DRAFT.
      Given an initialized ctxloom project
      And an ended session "calm-dusty-wren" that nothing keeps
      And I start "ctxloom deck --format json --state ended" and read its output as it streams
      When I run "ctxloom session remove --session calm-dusty-wren --yes"
      Then within 10 seconds a line has "session_removed.name" containing "/sessions/calm-dusty-wren"
      And that line reports "session_removed.reason" as "REASON_DESTROYED"

  Rule: A watch is scoped: the whole list, one session, or a session's subtree, all one API

    Scenario: A one-session watch holds that session's row, its asks and its log, and nothing else
      # new: DRAFT; `ctxloom deck <harp>`.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" whose engine has asked to run "Bash" with "rm -rf build/"
      And a child "quiet-silver-fern" of "amber-quiet-heron" whose engine has asked to run "Bash" with "make release"
      When I start "ctxloom deck brisk-copper-moth --format json" and read its output as it streams
      Then its first line has "snapshot.sessions" holding 1 entry
      And its first line reports "snapshot.sessions[0].name" containing "/sessions/brisk-copper-moth"
      And its first line has "snapshot.approvals" holding 1 entry
      And its first line reports "snapshot.approvals[0].child" containing "/sessions/brisk-copper-moth"
      And a later line reports "log.session" containing "/sessions/brisk-copper-moth"

    Scenario: A one-session watch hears only that session's changes, asks and log
      # new: DRAFT.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" that is open and idle
      And a child "quiet-silver-fern" of "amber-quiet-heron" that is open and idle
      And I start "ctxloom deck brisk-copper-moth --format json" and read its output as it streams
      When the engine of "quiet-silver-fern" asks to run "Bash" with "make release"
      And "quiet-silver-fern" says "hello"
      And the engine of "brisk-copper-moth" asks to run "Bash" with "rm -rf build/"
      Then within 10 seconds a line has "approval_asked.approval.child" containing "/sessions/brisk-copper-moth"
      And no line read names "/sessions/quiet-silver-fern"

    Scenario: A subtree watch holds the session and every descendant, with their asks, and no sibling
      # new: DRAFT; `ctxloom deck <harp> --tree`.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron"
      And a child "quiet-silver-fern" of "brisk-copper-moth" whose engine has asked to run "Bash" with "rm -rf build/"
      And a child "steady-lunar-pike" of "amber-quiet-heron"
      When I start "ctxloom deck brisk-copper-moth --tree --format json" and read its output as it streams
      Then its first line has "snapshot.sessions" holding 2 entries
      And its first line reports "snapshot.approvals[0].child" containing "/sessions/quiet-silver-fern"
      And its first line reports no "snapshot.sessions[name$=/sessions/steady-lunar-pike]"
      And its first line reports no "snapshot.sessions[name$=/sessions/amber-quiet-heron]"
      When a child "calm-dusty-wren" of "quiet-silver-fern" is launched
      Then within 10 seconds a line has "session_changed.session.name" containing "/sessions/calm-dusty-wren"

    Scenario: Filters apply within a scope
      # new: DRAFT.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" launched on agent "reviewer"
      And a child "quiet-silver-fern" of "brisk-copper-moth" launched on agent "fixer"
      When I start "ctxloom deck amber-quiet-heron --tree --agent fixer --format json" and read its output as it streams
      Then its first line has "snapshot.sessions" holding 1 entry
      And its first line reports "snapshot.sessions[0].name" containing "/sessions/quiet-silver-fern"

    Scenario: The whole list, one session and a subtree are three calls of one RPC
      # new: DRAFT; the daemon's test-support log says `served <path>` for each service call.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" that is open and idle
      When I start "ctxloom deck --format json", "ctxloom deck brisk-copper-moth --format json" and "ctxloom deck amber-quiet-heron --tree --format json", and read their first lines
      Then the daemon's log says it served "WatchTop" three times
      And it served no other watch RPC for them but "WatchSessionLog" for the one-session watch

    Scenario: A scope naming a session this project does not have is refused
      # new: DRAFT code `session-cli-deck-session-unknown`.
      Given an initialized ctxloom project
      And a ctxloom daemon is serving for this home, hosting nothing
      When I run "ctxloom deck nobody-here-today --format json"
      Then the command exits with code 48
      And the refusal is "session-cli-deck-session-unknown"

    Scenario Outline: --all or --here with a session to watch is a usage error
      # new: DRAFT code `session-cli-deck-all-with-session`; a harp names one project's session.
      Given an initialized ctxloom project
      When I run "ctxloom deck brisk-copper-moth <flag> --format json"
      Then the command exits with code 48
      And the refusal is "session-cli-deck-all-with-session"

      Examples:
        | flag   |
        | --all  |
        | --here |

    Scenario: --tree without a session to root it is a usage error
      # new: DRAFT code `session-cli-deck-tree-without-session`.
      Given an initialized ctxloom project
      When I run "ctxloom deck --tree --format json"
      Then the command exits with code 48
      And the refusal is "session-cli-deck-tree-without-session"

    @purge
    Scenario: A one-session watch ends when its session is destroyed
      # new: DRAFT; the scope is gone, so the stream says so and ends, exit 0.
      Given an initialized ctxloom project
      And an ended session "calm-dusty-wren" that nothing keeps
      And I start "ctxloom deck calm-dusty-wren --format json --state ended" and read its output as it streams
      When I run "ctxloom session remove --session calm-dusty-wren --yes"
      Then within 10 seconds a line has "session_removed.reason" as "REASON_DESTROYED"
      And the stream then ends and the command exits with code 0

    @purge
    Scenario: A subtree watch whose root is destroyed ends the same way
      # new: DRAFT.
      Given an initialized ctxloom project
      And an ended session "calm-dusty-wren" that nothing keeps
      And I start "ctxloom deck calm-dusty-wren --tree --format json --state ended" and read its output as it streams
      When I run "ctxloom session remove --session calm-dusty-wren --yes"
      Then within 10 seconds a line has "session_removed.reason" as "REASON_DESTROYED"
      And the stream then ends and the command exits with code 0

