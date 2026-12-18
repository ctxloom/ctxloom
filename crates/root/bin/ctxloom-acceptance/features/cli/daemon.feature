# world: base
# NOT ported: nothing; the noun is new, and Go had no daemon.

@doc
Feature: daemon — the one per-user process every ctxloom command is a client of

  Every `ctxloom` execution is a client of the user's daemon: it finds the
  daemon, or starts one, and lets it do the work. The daemon alone opens the
  ONE store that holds every project's sessions (`~/.ctxloom/ctxloom.db`;
  taskloom's `state.db` stays taskloom's); it plans runs,
  assembles context, applies policy, hosts one-shots and children, takes
  every hook's facts and answers every read from its warm read models. The
  one thing it never does is put an engine on a terminal: the `ctxloom run`
  the user typed starts the interactive TUI, from the launch the daemon
  computed.

  THE API IS THE COMMAND LINE. A command parses its own command line (so
  `-h`, a usage error and `daemon status|stop` need no daemon). The CLI's
  nouns are the daemon's resources and its verbs their methods: a session
  is got, listed, searched and deleted; a bundle is got, listed, created,
  updated, deleted, exported and imported. A domain write (a message sent,
  a session closed, kept or renamed, a child launched, a trust given, an
  ask answered) is the domain's own command, sent through the daemon's
  command coordinator, which waits for the read models the output is
  rendered from and returns them. The command renders what comes back, as
  text or as JSON; the work is the daemon's. Every write carries an id the
  command chose, so a command whose daemon died under it starts another and
  sends the write once more, and a write that had already applied is not
  applied twice.

  QUESTIONS ARE PART OF THE PREVIEW. A write is previewed first: the
  preview says what it would do, what a person must answer first (a
  confirmation, a choice, a value, an edited document) and a tag of what it
  was planned against. The client presents the questions (the CLI at the
  terminal, an MCP client as elicitations to its engine) and then applies,
  sending the answers and the tag; if what the preview was planned against
  has changed, the apply is refused as stale and the person previews again.
  `--yes` is one call that plans and applies. Off a terminal without
  `--yes`, the preview is printed and nothing is applied: it exits 0, or,
  with `--detailed-exitcode`, 17 when the change would do something (16 when
  it would not). Nothing
  pauses a call.

  EXIT CODES. 0 succeeded (an apply, or a preview; 16 with
  `--detailed-exitcode`); 17 a preview that would change something, only
  with `--detailed-exitcode`; 32 failed (something broke: the store, an
  engine, the daemon could not be started); 48 refused (the request or the
  state forbids it, a usage error included); 49 fatal findings; 128 plus n, stopped by signal n.

  HARPS ARE PERMANENT. A session is named by its project's harp and its
  own, `projects/{project}/sessions/{session}`, both minted once and never
  changed; `session title <harp> <title>` sets the free-text title shown
  beside it.

  JSON. `--format json` prints the resource the daemon answered, as its
  standard proto3 JSON, with snake_case field names. The existing features
  whose JSON assertions change with that when the daemon lands: running,
  cli/agent, auth, command, container, doctor, engine, fragment, init,
  manage, mcp, profile, run and skill; pending, cli/bundle, companion,
  config, deps, fragment_draft_premise, remote, search, session and version.

  Surfaces covered here:

    ctxloom daemon status            (whether one serves, where, and what it hosts)
    ctxloom daemon stop [--even-if-live | --drain]

  `ctxloom daemon serve` is what a client starts; it is hidden, as the hook
  commands are, because nobody types it.

  FINDING IT. A client reads the discovery file,
  `~/.ctxloom/daemon/daemon.discovery` under her ACCOUNT's home (one daemon
  per OS user, whatever ctxloom home a command has): the daemon's
  endpoint (`https://127.0.0.1:<port>`), its public certificate, the user
  bearer and its pid, written when it serves (0600, in the 0700 daemon
  directory). Whoever holds `~/.ctxloom/daemon/daemon.lock` serves, and a
  serving daemon answers the standard gRPC health check: LIVENESS is the
  empty service name, READINESS the `ctxloom.v1.Ctxloom` service's. A file
  whose lock is free, or whose daemon does not answer, is stale. With none
  serving, the client starts
  `ctxloom daemon supervise` detached, in a session of its own (the supervisor
  runs `ctxloom daemon serve` and starts it again after a crash), its output in
  `~/.ctxloom/daemon/daemon.log`, waits for the discovery file, then calls.

  WAITING. A client tells three states apart: no daemon answering, a daemon
  alive and still warming (liveness serving, readiness not), and a daemon
  ready. It waits for the daemon to be ready, looking again after a delay
  that starts at a six-thousandth of the most it waits, doubles and stops at
  a hundred-and-fiftieth of it. That most is CTXLOOM_DAEMON_WAIT, in whole
  seconds above zero (anything else is refused by name), five minutes (300)
  when it is unset, which makes the delays 50 ms to 2 s; a daemon that is
  warming is waited for, never called hung, however long it takes within
  that. After a three-hundredth of it (1 s of five minutes) it says on stderr
  what it waits for (to start, or to warm up). Giving up is exit 32 naming
  the last state seen (not started, warming or stalled). A hook never waits
  past its own ten-second bound, or CTXLOOM_DAEMON_WAIT if that is less: it
  holds its facts instead, and says nothing on stderr.

  ONE PRINCIPAL, THE USER. Every caller (a command, a hook, the MCP server)
  presents the user bearer and pins the certificate. Each daemon start mints
  a new certificate and a new bearer; the daemon keeps only the bearer's
  digest, and nothing but the discovery file holds the bearer. The bearer
  and the pinned certificate keep NON-USER callers off the socket: no other
  user, web page, container or machine can speak to the daemon. Nothing
  separates the user's own processes: an assistant running as her can read
  the discovery file, and with it do anything she can. A command names its
  target session once, as its Cover's root, and its requester in a field of
  its own, taken as sent: an address and never an identity. The daemon
  checks no session against a run.

  KILLED AT ANY INSTANT. Everything the daemon knows is in the stores, the
  locks and the files it owns, and every write it makes is keyed, so a
  redelivery is a duplicate. A daemon killed outright (SIGKILL) at any step
  comes back on the next call, and that call finds the record whole.

  THE LIBRARY IS READ HERE (step 10). Every read of the library (bundles,
  items, profiles, agents, engines, companions, remotes, dependencies, the
  config, search, context assemble, the premise index, the loadout, a dry
  run, and a hook's read) is the daemon's. It first observes the tree
  (its scanner hashes each file; DRAFT, the library is git-free, owner
  2026-11-18: no git is asked) and records what changed
  (cli/library_changes.feature), then
  answers from the files, holding back what an untrusted project may not
  say (cli/trust.feature). No command reads a library tree itself.

  SET UP HERE TOO (step 10c). init, doctor, manage, materialize, auth,
  remotes and dependencies are the daemon's as well, and git runs in the
  environment of the command that asked (its PATH, its credentials), never
  the daemon's own.

  AND WRITTEN HERE (step 10b). Every write of the library (a create, an
  edit, a remove, an import, an export, a move, a distill, `config set`,
  `clean`) is the daemon's too: a command of the library's own domain under
  the request id the command chose, intended, applied as one atomic
  operation and recorded (cli/atomic_writes.feature). No command writes a
  library tree itself, and an editor round trip is the preview's Edit need,
  opened by the CLI at her terminal.

  IDLE. The daemon exits by itself once it has had no live run, no hosted
  child and no open client stream for ten minutes.

  Rule: A command finds the daemon, or starts one, and fails when it can do neither

    Scenario: A command with no daemon serving starts one, and waits for it to serve
      # new: spawn on demand.
      Given an initialized ctxloom project
      And no ctxloom daemon is serving for this home
      When I run "ctxloom session list --ended --format json"
      Then the command succeeds
      And a ctxloom daemon serves for this home, started detached in a session of its own
      And the daemon's output goes to "~/.ctxloom/daemon/daemon.log"

    Scenario: A command waits for a daemon that is slow to start, and starts no second one
      # new: a slow start. The daemon is held after it binds and before it publishes its discovery file.
      Given an initialized ctxloom project
      And no ctxloom daemon is serving for this home
      And the daemon will be held before it publishes its discovery file
      When I run "ctxloom session list --ended --format json" without waiting for it
      Then the daemon is held with no discovery file, and the command is still waiting
      When the daemon is let go
      Then the command succeeds
      And exactly one daemon served it

    Scenario: Two commands started at once start one daemon between them
      # new: the single-instance lock.
      Given an initialized ctxloom project
      And no ctxloom daemon is serving for this home
      When two commands are run at once, "ctxloom session list --ended" and "ctxloom bundle list"
      Then both commands succeed
      And exactly one daemon served them both

    Scenario: A discovery file whose daemon is gone is replaced by the next command's daemon
      # new: a stale discovery file.
      Given an initialized ctxloom project
      And the discovery file names a daemon that no longer runs
      When I run "ctxloom session list --ended"
      Then the command succeeds
      And a new daemon serves, and the discovery file names it

    Scenario Outline: A command that cannot start a daemon fails, and reads or writes nothing
      # new: no fallback to the store.
      Given an initialized ctxloom project
      And no ctxloom daemon can be started for this home
      When I run '<command>'
      Then the command exits with code 32
      And the output contains "no ctxloom daemon could be started"
      And the output contains "~/.ctxloom/daemon/daemon.log"
      And no project store was opened, and no engine was started

      Examples:
        | command                             |
        | ctxloom session list                |
        | ctxloom session show amber-swift-owl |
        | ctxloom session transcript list     |
        | ctxloom session transcript list --session amber-swift-owl |
        | ctxloom bundle list                 |
        | ctxloom bundle fragment list               |
        | ctxloom context assemble            |
        | ctxloom deps list                   |
        | ctxloom engine show claude-code     |
        | ctxloom run --one-shot "hi"         |
        | ctxloom run                         |
        | ctxloom run --dry-run               |

    Scenario Outline: Help, a usage error and the daemon's own commands start no daemon
      # new: what needs no daemon.
      Given an initialized ctxloom project
      And no ctxloom daemon is serving for this home
      When I run '<command>'
      Then the command exits with code <code>
      And no ctxloom daemon was started

      Examples:
        | command                       | code |
        | ctxloom --help                | 0    |
        | ctxloom session --frobnicate  | 48   |
        | ctxloom daemon status         | 0    |
        | ctxloom daemon stop           | 0    |

    Scenario Outline: A write that cannot start a daemon fails, and changes no file
      # new: step 10 D17, the cannot-start rows per noun: no write falls back to the files.
      Given an initialized ctxloom project
      And a bundle "demo" exists
      And a finished session "amber-swift-owl" whose transcript retention has passed
      And the project's changes are committed
      And no ctxloom daemon can be started for this home
      When I run '<write>'
      Then the command exits with code 32
      And the output contains "no ctxloom daemon could be started"
      And git sees nothing changed in the project
      And no project store was opened, and no engine was started

      Examples:
        | write                                                          |
        | ctxloom bundle create notes --description "my notes"           |
        | ctxloom bundle remove demo --yes                               |
        | ctxloom bundle fragment create demo#fragments/rules --body "be kind"  |
        | ctxloom bundle command create demo#commands/review                    |
        | ctxloom bundle skill create demo#skills/review                        |
        | ctxloom bundle mcp-server edit demo#mcp/tools --command echo           |
        | ctxloom profile create dev --add-bundle demo                      |
        | ctxloom agent create reviewer --profile dev                   |
        | ctxloom config set engines.claude-code.command claude-beta     |
        | ctxloom bundle export demo --to exported                            |
        | ctxloom project clean --yes                                            |
        | ctxloom session keep amber-swift-owl                           |
        | ctxloom session keep amber-swift-owl --undo                    |
        | ctxloom session title amber-swift-owl "the auth refactor"     |
        | ctxloom remote create origin file:///tmp/acceptance-remote.git --forge git |
        | ctxloom deps pull                                              |

    @purge
    Scenario Outline: A destroy that cannot start a daemon fails, and changes no file
      # new: step 10 D17, the cannot-start rows per noun: no write falls back to the files. `session remove` is the one row whose verb only a purge build has.
      Given an initialized ctxloom project
      And a bundle "demo" exists
      And a finished session "amber-swift-owl" whose transcript retention has passed
      And the project's changes are committed
      And no ctxloom daemon can be started for this home
      When I run '<write>'
      Then the command exits with code 32
      And the output contains "no ctxloom daemon could be started"
      And git sees nothing changed in the project
      And no project store was opened, and no engine was started

      Examples:
        | write                                                          |
        | ctxloom session remove --session amber-swift-owl --yes                   |
        | ctxloom deps upgrade --yes                                     |
        | ctxloom init --bare                                                   |
        | ctxloom project materialize --to out --yes                         |

    Scenario Outline: A setup read that cannot start a daemon fails, and diagnoses nothing in process
      # new: step 10 U5 and D17, the cannot-start rows of the setup nouns' reads.
      Given an initialized ctxloom project
      And no ctxloom daemon can be started for this home
      When I run '<command>'
      Then the command exits with code 32
      And the output contains "no ctxloom daemon could be started"
      And no project store was opened, and no engine was started

      Examples:
        | command                      |
        | ctxloom doctor               |
        | ctxloom doctor --check engine-wiring |
        | ctxloom remote list          |
        | ctxloom deps check           |
        | ctxloom init prompt          |

  Rule: Only the user can find the daemon, or speak to it as her

    Scenario: The discovery file is hers alone, and holds what a client needs
      # new: the discovery file.
      Given an initialized ctxloom project
      When I run "ctxloom session list --ended"
      Then the command succeeds
      And the discovery file is readable by its owner alone, in a directory only its owner can enter
      And the discovery file names the daemon's endpoint, its certificate, a user bearer and its pid

    Scenario: The user bearer is never shown, logged or recorded
      # new: the bearer stays in the discovery file.
      Given an initialized ctxloom project
      And a ctxloom daemon is serving for this home
      When I run "ctxloom daemon status --format json"
      Then the command succeeds
      And the output reports "daemons[0].pid" as the daemon's pid
      And the output reports "daemons[0].endpoint" as the discovery file's endpoint
      And neither the output, the daemon's log nor the project's store holds the user bearer

    Scenario: A call presenting a bearer the daemon did not mint is refused, saying nothing of why
      # new: the user credential.
      Given an initialized ctxloom project
      And a ctxloom daemon is serving for this home
      When a client calls the daemon with a bearer it did not mint
      Then the call is refused as unauthenticated, and the refusal names no reason

    Scenario: Each start of the daemon mints a new bearer and keeps its certificate
      # new: the bearer is never reused across starts; the daemon's TLS identity is
      # kept in the data directory, so a client that outlives a daemon re-attaches.
      Given an initialized ctxloom project
      And a ctxloom daemon is serving for this home
      When the daemon is stopped and the next command starts another
      Then the new discovery file holds the same certificate and another bearer
      And a client still holding the old bearer is refused

  Rule: daemon status and daemon stop are for when something seems wrong

    Scenario: Status with no daemon serving says so, and starts none
      # new: daemon status.
      Given an initialized ctxloom project
      And no ctxloom daemon is serving for this home
      When I run "ctxloom daemon status --format text"
      Then the command succeeds
      And the output contains "no ctxloom daemon is serving"
      And no ctxloom daemon was started

    Scenario: Status and stop with no daemon serving answer a list of none, and succeed
      # new: DRAFT (dogfood fix 3, owner 2026-11-21): one json schema, `daemons`.
      Given an initialized ctxloom project
      And no ctxloom daemon is serving for this home
      When I run "ctxloom daemon status --format json"
      Then the command succeeds
      And the output contains "daemons"
      When I run "ctxloom daemon stop --format text"
      Then the command succeeds
      And the output contains "nothing to stop"
      And no ctxloom daemon was started

    Scenario: Ensure starts a daemon when none serves and says where a client connects
      # new: daemon ensure, for a non-CLI client (docs/clients.md). DRAFT.
      Given an initialized ctxloom project
      And no ctxloom daemon is serving for this home
      When I run "ctxloom daemon ensure --format json"
      Then the command succeeds
      And the output reports "endpoint" as the discovery file's endpoint
      And the output reports "pid" as the daemon's pid
      And the output names the discovery file, and neither the output nor the daemon's log holds the user bearer

    Scenario: Ensure with a daemon already serving starts no second one
      # new: daemon ensure.
      Given an initialized ctxloom project
      And a ctxloom daemon is serving for this home
      When I run "ctxloom daemon ensure --format text"
      Then the command succeeds
      And the output contains "serving at https://127.0.0.1:"
      And the output reports the daemon's pid in the text

    Scenario: Status names what the daemon hosts and how long it has been idle
      # new: daemon status.
      Given an initialized ctxloom project
      And a ctxloom daemon is serving for this home, hosting a child "brisk-copper-moth"
      When I run "ctxloom daemon status --format json"
      Then the command succeeds
      And the output reports "daemons[0].runs[0].harp" as "brisk-copper-moth"
      And the output reports "daemons[0].runs[0].kind" as "CHILD"
      And the output reports "daemons[0].idle_limit_seconds" as "600"

    Scenario: Stopping a daemon that hosts nothing ends it, and the next command starts another
      # new: daemon stop.
      Given an initialized ctxloom project
      And a ctxloom daemon is serving for this home
      When I run "ctxloom daemon stop"
      Then the command succeeds
      And the daemon has exited, and nothing says it serves

    Scenario: Stopping a daemon that hosts a live run is refused, naming it, unless --even-if-live
      # new: daemon stop.
      Given an initialized ctxloom project
      And a ctxloom daemon is serving for this home, hosting a child "brisk-copper-moth"
      When I run "ctxloom daemon stop"
      Then the command exits with code 48
      And the output contains "brisk-copper-moth"
      When I run "ctxloom daemon stop --even-if-live"
      Then the command succeeds
      And the hosted engines were ended cleanly before the daemon exited
      And the daemon has exited, and nothing says it serves

    Scenario: A daemon whose start-up catch-up fails still serves, and says so until a catch-up succeeds
      # new: OD-52 (2026-11-15)
      Given an initialized ctxloom project
      And the daemon's start-up catch-up will fail with "the store is made to fail"
      When I run "ctxloom session list --ended"
      Then the command succeeds
      And the output contains "the daemon's start-up catch-up failed: the store is made to fail"
      And the output contains "may be missing events"
      And "ctxloom daemon status --format json" has a warning with code "daemon-api-start-up-incomplete"
      When the cause of the failure is gone
      Then within a few seconds "ctxloom daemon status" has no warning
      And "ctxloom session list" says nothing of the start-up

  Rule: A daemon asked to drain hands what it hosts over, and the next daemon resumes it

    Scenario: Stopping with --drain hands what the daemon hosts over, and the next daemon resumes it
      # new: U8b (OD-54 (1), (3)): `daemon stop --drain`, a busy child steered.
      Given an initialized ctxloom project
      And a ctxloom daemon is serving for this home, hosting a child "brisk-copper-moth" with a turn in flight
      When I run "ctxloom daemon stop --drain"
      Then the command succeeds
      And it warns "daemon-api-handing-over", naming "brisk-copper-moth"
      And the child was steered with "ctxloom is being upgraded: finish the step you are on and end your turn; you will be resumed in this conversation."
      And once its turn ended the daemon has exited, and nothing says it serves
      When I run "ctxloom session show brisk-copper-moth"
      Then the child is hosted again, resuming its own conversation

    Scenario: A child still busy after the hand-over period is handed over anyway, its turn cut
      # new: U8b (OD-54 (2)): the hand-over's five minutes.
      Given a ctxloom daemon is serving for this home, hosting a child "brisk-copper-moth" that does not end its turn
      When I run "ctxloom daemon stop --drain"
      Then after five minutes the child's turn in flight was cut and the daemon has exited
      And the next daemon hosts the child again, resuming its own conversation

    Scenario: Stopping with both --drain and --even-if-live is refused
      # new: U8b (OD-54 (3)): two ways of stopping, not both.
      When I run "ctxloom daemon stop --drain --even-if-live"
      Then the command exits with code 48

  Rule: An idle daemon exits by itself

    Scenario: A daemon with nothing to do exits after its idle time
      # new: the idle exit.
      Given an initialized ctxloom project
      And a ctxloom daemon is serving for this home, and has nothing running, hosted or open
      When the daemon's idle time passes
      Then the daemon has exited, and nothing says it serves

    Scenario Outline: A daemon with something to do stays
      # new: what keeps a daemon from idling.
      Given an initialized ctxloom project
      And a ctxloom daemon is serving for this home, with <busy>
      When the daemon's idle time passes
      Then the daemon still serves

      Examples:
        | busy                                  |
        | an interactive session running        |
        | a child it hosts                      |
        | a one-shot it hosts                   |
        | a session's frontend subscribed       |

  Rule: A hook delivers to the daemon, never starts one, and never fails the engine

    Scenario: A hook run in a session with no daemon serving starts none, answers the engine, and holds its fact
      # new: the owner's ruling (2026-12-05): hooks, MCP servers and hosted runners never start a daemon.
      Given an initialized ctxloom project
      And a session "brisk-copper-moth" that is still running
      And no ctxloom daemon is serving for this home
      When the session's assistant fires its UserPromptSubmit hook
      Then the hook exits 0, and its answer to the engine is unchanged
      And the hook warns "hook-cli-held" for the prompt, within its bound
      And no daemon was started
      And the prompt is held for "brisk-copper-moth", in a file only its owner can read

    Scenario: A hook that can neither reach nor start a daemon answers the engine, and holds its fact
      # new: changed for s4-Q14 (H-Q2): the hook holds what it could not deliver.
      Given an initialized ctxloom project
      And a session "brisk-copper-moth" that is still running
      And no ctxloom daemon can be started for this home
      When the session's assistant fires its UserPromptSubmit hook
      Then the hook exits 0, and its answer to the engine is unchanged
      And the hook warns "hook-cli-held" for the prompt, within its bound
      And the prompt is held for "brisk-copper-moth", in a file only its owner can read
      And once a ctxloom daemon can be started and serves, the next command records the prompt in the session's transcript, once

    Scenario: A hook's read of the library is the daemon's, and observes the tree as any read does
      # new: step 10 O3, hooks read the library through the daemon.
      Given an initialized ctxloom project
      And a bundle "demo" exists
      And a session "brisk-copper-moth" that is still running
      And a ctxloom daemon is serving for this home
      When the session's assistant fires its SessionStart hook
      Then the hook exits 0, and says nothing was left unrecorded
      When I run "ctxloom test library-events --format json"
      Then the command succeeds
      And the output reports "events" having "1" entries
      And the output reports "events[0].baseline" as "true"

    Scenario Outline: A hook whose library read no daemon answers within its bound answers the engine with nothing from the library
      # new: step 10 O3, silence and the fact held, never an in-process read.
      Given an initialized ctxloom project
      And a session "brisk-copper-moth" that is still running
      And no ctxloom daemon can be started for this home
      When the session's assistant fires its <hook> hook
      Then the hook exits 0, within its bound
      And the hook's answer to the engine is well formed, and carries no <library part>

      Examples:
        | hook                                  | library part                   |
        | SessionStart                          | session-start notice           |
        | PostToolUse, after the skill "admit"  | linked skills not yet invoked  |

  Rule: A hook holds its facts until a daemon that is up to date serves, and its session's next hook delivers them first, in the order held

    The facts a hook observes are never delivered to a daemon of an older
    version, and never dropped for want of one: the hook keeps them, in
    order, in its session's hold under ~/.ctxloom/held (0600, the user's
    alone), and answers its engine as usual. A daemon is up to date for a
    hook when its version is not older than the hook's. The session's next
    hook that finds such a daemon serving delivers what the session holds,
    each fact once, in the order held, before its own; while anything it
    can deliver is left held, the session's later facts wait behind it. A
    fact held by a newer hook than the daemon is kept, and skipped.

    Scenario: A hook whose daemon is of an older version holds its fact, and answers the engine as usual
      # new: s4-Q14.
      Given an initialized ctxloom project
      And a session "brisk-copper-moth" that is still running
      And a ctxloom daemon of an older version is serving for this home
      When the session's assistant fires its UserPromptSubmit hook
      Then the hook exits 0, and its answer to the engine is unchanged
      And the hook warns "hook-cli-held" for the prompt
      And the prompt is held for "brisk-copper-moth", in a file only its owner can read
      And nothing was recorded for "brisk-copper-moth"

    Scenario: A hook of an older version delivers to a newer daemon
      # new: s4-Q14 (up to date is "not older").
      Given an initialized ctxloom project
      And a session "brisk-copper-moth" that is still running
      And a ctxloom daemon of a newer version is serving for this home
      When the session's assistant fires its UserPromptSubmit hook
      Then the hook exits 0, and says nothing was left unrecorded
      And nothing is held for "brisk-copper-moth"
      And the session's transcript holds the prompt, once

    Scenario: A hook of the daemon's version delivers what its session holds first, then its own fact
      # new: s4-Q14 (H-Q5 revised: the client side delivers a hold).
      Given an initialized ctxloom project
      And a session "brisk-copper-moth" that is still running
      And the session holds a prompt its hook held while an older daemon served
      And a ctxloom daemon of this version is serving for this home
      When the session's assistant fires its Stop hook
      Then the hook exits 0, and says nothing was left unrecorded
      And nothing is held for "brisk-copper-moth"
      And the session's transcript holds the prompt, then the turn's end, each once

    Scenario: A hold past its bound keeps what it holds and says what it dropped
      # new: s4-Q14 (H-Q4).
      Given an initialized ctxloom project
      And a session "brisk-copper-moth" that is still running
      And a ctxloom daemon of an older version is serving for this home
      And the holds of this home are at their bound
      When the session's assistant fires its UserPromptSubmit hook
      Then the hook exits 0, and its answer to the engine is unchanged
      And the hook warns "hook-cli-not-recorded" for the prompt, saying the hold is at its bound

  Rule: A command of an up-to-date version delivers what this home's sessions hold on its way in, and a fact a hold dropped is a gap in its place

    A hold is not left to its session's next hook alone: any ctxloom
    command that reaches a daemon not older than itself first delivers what
    every session of this home holds, each fact once, in the order held. It
    never stalls for it: it spends at most a moment, skips a hold another
    command is delivering, and leaves what it could not deliver held for
    the next. The daemon never reads a hold. A fact a hold could not keep
    (past its bound) is delivered as a gap in its place, so the session's
    record says for good that a fact is missing there, which, and when it
    was dropped.

    Scenario: The next command delivers what a session held, each fact once, in the order held
      # new: s4-Q14 (unit H3; H-Q5 revised: a command delivers a hold on its way in).
      Given an initialized ctxloom project
      And a session "brisk-copper-moth" that is still running
      And the session's hooks held its prompt and its turn's end while an older daemon served
      When I run "ctxloom session list --ended --format json"
      Then the command succeeds
      And nothing is held for "brisk-copper-moth"
      And the session's transcript holds the prompt, then the turn's end, each once

    Scenario: Hooks firing at once all hold, and the next command records each fact once
      # new: s4-Q14 (unit H3).
      Given an initialized ctxloom project
      And a session "brisk-copper-moth" that is still running
      And a ctxloom daemon of an older version is serving for this home
      When the session's assistant fires ten MessageDisplay hooks at once
      And I run "ctxloom session list --ended --format json"
      Then nothing is held for "brisk-copper-moth"
      And the session's transcript holds each of the ten pieces, once

    Scenario: A fact a hook dropped past the hold's bound is recorded as a gap, in its place
      # new: s4-Q14 (unit H3; the owner: a gap is delivered into the transcript).
      Given an initialized ctxloom project
      And a session "brisk-copper-moth" that is still running
      And the session's hooks held its prompt, then dropped its turn's end past the hold's bound, while an older daemon served
      When I run "ctxloom session list --ended --format json"
      Then the command succeeds
      And the session's transcript holds the prompt, then a gap where the turn's end was dropped, each once
      And the gap says when the turn's end was dropped, and that the hold was at its bound
      And nothing is held for "brisk-copper-moth"

  Rule: A daemon killed at any instant comes back on the next call, and the record is whole

    Scenario Outline: A daemon killed outright at a step comes back, and the next command finds the record whole
      # new: the crash tolerance, one step at a time. A restart ends no run (Captain ruling 2026-12-17): a run whose
      # runner survives is kept by that runner re-attaching to the next daemon; one whose holder never calls back
      # is ended once, by its lease, when the lease's time has passed (the daemon's clock is moved on to say it has).
      Given an initialized ctxloom project
      And the daemon will be killed outright <when>
      When Alice asks her assistant one thing, which the killed daemon leaves unfinished
      And I run "ctxloom session list --ended --format json"
      Then the command succeeds
      And no run is left owed a runner, no incarnation is left open and no fact is recorded twice

      Examples:
        | when                                          |
        | after the run is enqueued                     |
        | after the session is minted                   |
        | after the engine is started                   |
        | while a turn is in flight                     |
        | after a hook's fact is recorded, before it is answered |
        | while the discovery file is written           |

    Scenario: A child its killed daemon hosted keeps its run: its runner re-attaches to the next daemon, and nothing ends
      # rewritten: a daemon restart ends no run, so the run is not ended, and the child is not started again.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" that is in the middle of a turn
      And the daemon will be killed outright while a turn is in flight
      When I run "ctxloom session list --ended"
      Then the command succeeds
      And the next daemon hosts the run the killed daemon hosted, and it has not ended
      And "brisk-copper-moth" was not started again, and was owed no next incarnation

    Scenario: A child whose runner is gone with its killed daemon is lost when its lease's time has passed, and started again as the next incarnation of its session
      # rewritten: a re-host after a loss. The lost runner calls back to no daemon, so the run is judged by its lease, once.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" that is in the middle of a turn
      And the daemon will be killed outright while a turn is in flight
      And the child's runner is gone with the daemon
      When I run "ctxloom session list --ended"
      And the daemon's clock passes the lease's time of the child's run
      Then the run the killed daemon hosted ended lost, and its turn in flight ended failed, with its owner told
      And "brisk-copper-moth" runs again as its session's next incarnation, in its own conversation
      And its incarnation was recorded with the cause "rehost"

    Scenario: A terminal session's engine outlives its killed daemon, and a message sent to it under the next daemon wakes it once
      # new: owner ruling 2026-12-05: the engine's hooks and its server's watch reach the next daemon, and nothing is delivered twice.
      Given an initialized ctxloom project
      And Alice's session "amber-quiet-heron" is running
      And Alice's session "amber-quiet-heron" is idle in her terminal, the ctxloom MCP server its engine started
      When the daemon is killed outright, and her engine's next hook starts another
      Then "amber-quiet-heron" is watched again by the next daemon, and its run was not ended lost
      When "amber-quiet-heron" is sent the wake "adopted-token-7f3a"
      Then "amber-quiet-heron" was woken, and its next turn began with "adopted-token-7f3a"
      And the wake was posted on her engine's socket once, and the message is recorded once

    Scenario: A child whose runner is gone with its killed daemon is not re-hosted past its budget, and ends lost, and its owner is told
      # new: re-hosting is budgeted, 60 per child per hour.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" that has been re-hosted 60 times in the last hour
      And the daemon will be killed outright while a turn is in flight
      And the child's runner is gone with the daemon
      When I run "ctxloom session list --ended"
      And the daemon's clock passes the lease's time of the child's run
      Then the command succeeds
      And "brisk-copper-moth" was not re-hosted again, and ended runner-lost
      And "amber-quiet-heron" was told that its child ended

    Scenario: Every launch and re-host writes the session's settings again from the user's config
      # new: an agent's edit to its own settings never survives.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" whose session settings its agent has edited
      And the daemon will be killed outright while a turn is in flight
      And the child's runner is gone with the daemon
      When I run "ctxloom session list --ended"
      And the daemon's clock passes the lease's time of the child's run
      Then the command succeeds
      And the re-hosted child's session settings are the ones the user's config makes, and its agent's edit is gone

  Rule: A write is sent once more to a new daemon, and is applied once

    Scenario: Each write whose daemon is killed under it is retried once on a new daemon, and applied once
      # new: every write carries the id its command chose. One child serves every write, each killed in turn, so the
      # daemon and the child are set up once; `session close` goes last, as it ends the child the others write to.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" that is open and idle
      Given the daemon will be killed outright after the write is applied, before it is answered
      When I run 'ctxloom session send --session brisk-copper-moth wake "check the tests"'
      Then the command succeeds
      And the command started a new daemon and sent the write once more, under the same id
      And the write was applied once, and its second delivery was a duplicate
      Given the daemon will be killed outright after the write is applied, before it is answered
      When I run 'ctxloom session keep brisk-copper-moth'
      Then the command succeeds
      And the command started a new daemon and sent the write once more, under the same id
      And the write was applied once, and its second delivery was a duplicate
      Given the daemon will be killed outright after the write is applied, before it is answered
      When I run 'ctxloom session title brisk-copper-moth "the auth refactor"'
      Then the command succeeds
      And the command started a new daemon and sent the write once more, under the same id
      And the write was applied once, and its second delivery was a duplicate
      Given the daemon will be killed outright after the write is applied, before it is answered
      When I run 'ctxloom bundle create notes --description "my notes"'
      Then the command succeeds
      And the command started a new daemon and sent the write once more, under the same id
      And the write was applied once, and its second delivery was a duplicate
      Given the daemon will be killed outright after the write is applied, before it is answered
      When I run 'ctxloom config set engines.claude-code.command claude-beta'
      Then the command succeeds
      And the command started a new daemon and sent the write once more, under the same id
      And the write was applied once, and its second delivery was a duplicate
      Given the daemon will be killed outright after the write is applied, before it is answered
      When I run 'ctxloom session close brisk-copper-moth'
      Then the command succeeds
      And the command started a new daemon and sent the write once more, under the same id
      And the write was applied once, and its second delivery was a duplicate

    Scenario: A bundle export whose daemon is killed under it is answered on a new daemon with what it made, made once
      # new: AIP-155 (owner ruling 2026-11-18, night: a retried export is answered with its original result). Draft spec text, for the owner's review before release.
      Given an initialized ctxloom project
      And a bundle "notes" exists
      And the daemon will be killed outright after the write is applied, before it is answered
      When I run 'ctxloom bundle export notes --to exported'
      Then the command succeeds
      And the command started a new daemon and sent the write once more, under the same id
      And the write was applied once, and its second delivery was a duplicate
      And the file "exported/notes/bundle.yaml" exists

  Rule: Every write to the store is a command sent to the daemon, and no command opens the store

    ONE WRITER (owner ruling 2026-11-25). The daemon is the only process that
    writes the user's store, and the only one that opens it. `session keep`,
    `session title` and the naming of a project are its
    clients as `session launch` and `session close` are: the command reaches
    the daemon (started if none serves), sends the session domain's command
    through the coordinator as the user, under an id it minted for the call
    (so a retry on a new daemon is a DUPLICATE, "A write is sent once more",
    above), and prints what the daemon answers. A refusal is the domain's own
    words, exit 48. With no daemon to reach or start the command fails (32)
    and opens nothing: there is no fallback to a store of its own. A
    `session transcript list` is a read of the daemon's warm session index
    (`ListSessions`, `has_transcript`), as `session list` is.

    Under test-support the daemon's log says each command it takes through its
    coordinator, `handled <CommandType>` (the message's name as its domain
    declares it), as it says each service call, `served <path>`.

    Scenario Outline: A session write with no daemon serving starts one, and the daemon handles the command
      # new: ONE WRITER; replaces the CLI's own kernel on the one store.
      Given an initialized ctxloom project
      And a finished session "amber-swift-owl" with a transcript
      And no ctxloom daemon is serving for this home
      When I run '<write>'
      Then the command succeeds
      And a ctxloom daemon serves for this home, started detached in a session of its own
      And the daemon's log says it handled the command "<command>" once

      Examples:
        | write                                                      | command         |
        | ctxloom session keep amber-swift-owl                       | SetKept         |
        | ctxloom session title amber-swift-owl "the auth refactor" | SetSessionTitle |

    Scenario: A refusal of the session domain is said in its own words, as the daemon answered it
      # new: ONE WRITER; the refusal crosses as its type, never as the CLI's own check.
      Given an initialized ctxloom project
      When I run 'ctxloom session title no-such-harp "a title"'
      Then the command exits with code 48
      And the output contains "there is no session named no-such-harp"
      And the daemon's log says it handled the command "SetSessionTitle" once

    Scenario: The same write run twice is two commands, each under an id of its own, and the second changes nothing
      # new: ONE WRITER; an id is minted once per call, never one per write, so a second call is not a duplicate of the first.
      Given an initialized ctxloom project
      And a finished session "amber-swift-owl" with a transcript
      When I run "ctxloom session keep amber-swift-owl"
      And I run "ctxloom session keep amber-swift-owl"
      Then the command succeeds
      And the daemon's log says it handled the command "SetKept" 2 times
      And the session "amber-swift-owl" recorded 1 "KeptChanged" events

    Scenario: The transcript listing is the daemon's warm index, and starts a daemon when none serves
      # new: ONE WRITER; `transcript list` folded its own index from the store file.
      Given an initialized ctxloom project
      And a recorded session "amber-swift-owl" for backend "claude-code"
      And no ctxloom daemon is serving for this home
      When I run "ctxloom session transcript list --format json"
      Then the command succeeds
      And a ctxloom daemon serves for this home, started detached in a session of its own
      And the daemon's log says it served "ListSessions"
      And the output contains "amber-swift-owl"

    Scenario: A hosted one-shot's commands are the daemon's, handled once through its own edge
      # new: ONE WRITER; a project nothing has named is named by the daemon's edge (never a second connection to the store).
      Given Alice has a project that has never used ctxloom
      And Alice has exported her assistant's token
      And Alice has set ctxloom up in her project
      And no ctxloom daemon is serving for Alice
      When Alice asks her assistant one thing, which her daemon runs:
        """
        ctxloom run --one-shot "Run the shell command: echo hi"
        """
      Then the command succeeds
      And the daemon's log says it handled the command "EnqueueRun" once

  Rule: The preview carries the questions, and the apply answers them

    Scenario Outline: Off a terminal, a preview applies nothing, and says with --detailed-exitcode whether it would change something
      # new: the preview's exit codes. The finished session is there for the step's check that nothing of hers was touched.
      Given an initialized ctxloom project
      And a finished session "amber-swift-owl" whose transcript retention has passed
      And a bundle "notes" exists
      When I run '<command>'
      Then the command exits with code <code>
      And nothing was applied, and the daemon answered the preview

      Examples:
        | command                                                 | code |
        | ctxloom bundle remove notes --detailed-exitcode         | 17   |

    @purge
    Scenario Outline: Off a terminal, a session removal's preview applies nothing, and says with --detailed-exitcode whether it would change something
      # new: the preview's exit codes; `session remove` is a purge build's verb.
      Given an initialized ctxloom project
      And a finished session "amber-swift-owl" whose transcript retention has passed
      And a bundle "notes" exists
      When I run '<command>'
      Then the command exits with code <code>
      And nothing was applied, and the daemon answered the preview

      Examples:
        | command                                                 | code |
        | ctxloom session remove --session amber-swift-owl                  | 0    |
        | ctxloom session remove --session amber-swift-owl --detailed-exitcode | 17 |
        | ctxloom session remove --session nobody-ever-ran --detailed-exitcode | 48 |

    @purge
    Scenario: At her terminal, the CLI asks Alice the preview's confirmation, and applies her answer
      # new: a client with no elicitation presents the needs itself.
      Given an initialized ctxloom project
      And a finished session "amber-swift-owl" whose transcript retention has passed
      When Alice removes it at her terminal, and answers yes when asked:
        """
        ctxloom session remove --session amber-swift-owl
        """
      Then the daemon's confirmation was asked at her terminal, and the session is gone
      And the removal was previewed first, and applied with her answer and the preview's tag

    @purge
    Scenario: A client that supports elicitation passes the preview's questions through to its engine
      # new: an MCP client turns needs into elicitations.
      Given an initialized ctxloom project
      And a session "amber-quiet-heron" that is still running
      When its orchestrator calls a ctxloom tool whose daemon call asks for confirmation
      Then the question reached its engine as an MCP elicitation, and the engine's answer reached the daemon

    Scenario: A change between the preview and the answer is refused as stale, and previewed again
      # new: what was shown is what is applied.
      Given an initialized ctxloom project
      And a bundle "notes" exists
      And the bundle "notes" changes after its removal is previewed and before Alice answers
      When Alice removes it at her terminal, and answers yes when asked:
        """
        ctxloom bundle remove notes
        """
      Then the apply was refused as stale, and the CLI previewed the removal again

  Rule: A harp is permanent; a title is what changes

    Scenario: A rename sets the session's title, and leaves its harp and its name as they were
      # new: harps never change.
      Given an initialized ctxloom project
      And a finished session "amber-swift-owl" with a transcript
      When I run 'ctxloom session title amber-swift-owl "the auth refactor"'
      Then the command succeeds
      When I run "ctxloom session show amber-swift-owl --format json"
      Then the command succeeds
      And the output reports "session.title" as "the auth refactor"
      And the output reports "session.name" containing "/sessions/amber-swift-owl"
      And the session's directory, lock and output folder were not moved

    Scenario: A session's name is its project's harp and its own
      # new: six words.
      Given an initialized ctxloom project with a recorded session "amber-swift-owl"
      When I run "ctxloom session list --ended --format json"
      Then the command succeeds
      And the output reports "sessions[0].name" as the project's harp and the session's, "projects/<project harp>/sessions/amber-swift-owl"

  Rule: One store holds every project's sessions

    Scenario: Two projects' sessions are kept in the one store, each listed under its own project
      # new: one per-user store.
      Given an initialized ctxloom project with a recorded session "amber-swift-owl"
      And a second initialized project with a recorded session "brisk-copper-moth"
      When I run "ctxloom session list --ended --format json"
      Then the command succeeds
      And the output reports "sessions[0].name" containing "/sessions/amber-swift-owl"
      And the output does not contain "brisk-copper-moth"
      And both sessions are in the one store under ctxloom's home, and no project has a store of its own
