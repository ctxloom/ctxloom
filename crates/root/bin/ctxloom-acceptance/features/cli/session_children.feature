# world: base
# NOT ported: nothing; the verbs are new, and Go had an inbox instead.

@doc
Feature: session launch, send, clear and close — a child of a session, run by the user's daemon

  A child is a session of its own, launched for an owner session, run by the
  user's daemon (never on a terminal), and kept open between tasks until it
  is closed. The owner agent orchestrates its own children through ctxloom's
  MCP server; the user does the same from any terminal with these verbs, as
  herself.

  Surfaces covered here:

    ctxloom session launch <owner> --runtime <runtime> --workspace <workspace> [--name <harp>] [--project <dir>] [--agent <agent>] [--engine <engine>] ["<task>"]
    ctxloom session send --session <harp> {wake|steer|urgent|interrupt} "<text>" [--id <id>]
    ctxloom session clear <harp>
    ctxloom session close <harp>

  WHAT A CHILD IS LAUNCHED WITH. The launching command sends its own
  environment with the launch; the daemon plans what the child may be given
  of it (the engine's allowlist, the engine block's `env`, the credential
  source's variables, the variables its env entries read, the credentials a session carried) and answers it SEALED to the project's key;
  the command puts it on the owner's `LaunchChild`, so it rides the events
  that record the launch. Nothing is kept in a file: each start of the child
  reads the record, including a start after a daemon restart, which resumes
  the child's own conversation. The child sees only its environment.

  IN ANOTHER PROJECT. `--project <dir>` launches the child to work in the
  ctxloom project at that directory (by default, the owner's own): its
  session is that project's, it runs in that project's root on that
  project's config (its agents and engines), and its owner holds it as a
  child all the same (`session show <owner>`). A child works in a project other than its owner's
  only once the user has trusted that project (cli/trust.feature). The
  owner agent does the same through the `child_launch` tool's `project`.

  A CHILD'S NAME is any harp but one beginning `ask-`, which names an
  approval ask (cli/session_approvals.feature).

  DELIVERY, always said, as the word after the harp: `wake` starts a turn
  when the child is idle, else waits for its turn to end; `steer` joins the
  turn in flight, read once its running tools finish; `urgent` ends the turn
  in flight at its next point and starts a turn on the message (not every
  engine has it); `interrupt` cuts the turn in flight now and starts a turn
  on the message. A message waiting for a turn is listed by `session show`.

  HOW THEY ARE SENT. A send, a clear, a close and a launch are the session's
  own commands, sent through the daemon's command coordinator under an id
  the command chose (a message's id is `--id`, or one the command mints),
  and rendered from the read models the coordinator waited for. A launch
  first hands the daemon the environment the child is launched with. Every
  refusal exits 48.

  Rule: A launch starts a child of the owner, with its task

    Scenario: A launch names the child, runs its task as its first turn, and lists it under its owner
      # new: session launch.
      Given an initialized ctxloom project
      And Alice has exported her assistant's token
      And a session "amber-quiet-heron" that is still running
      When I run 'ctxloom session launch amber-quiet-heron --runtime host --workspace none --name brisk-copper-moth --format json "review the change"'
      Then the command succeeds
      And the output reports "session.name" containing "/sessions/brisk-copper-moth"
      And the child "brisk-copper-moth" of "amber-quiet-heron" ran its first turn on "review the change"
      And no hand-off file is kept for "brisk-copper-moth"

    Scenario: A launch with --project runs the child in that project, under its owner
      # new: a child in another project (step 8: the cross-repository surface).
      Given an initialized ctxloom project
      And Alice has exported her assistant's token
      And a session "amber-quiet-heron" that is still running
      And a second project "api" beside this one, initialized with ctxloom
      And I run "ctxloom project trust --yes" in the project "api"
      When I run 'ctxloom session launch amber-quiet-heron --runtime host --workspace none --name brisk-copper-moth --project ../api --format json "review the change"'
      Then the command succeeds
      And the child "brisk-copper-moth" of "amber-quiet-heron" ran its first turn on "review the change", in the root of "api"
      When I run "ctxloom session show brisk-copper-moth --format json" in the project "api"
      Then the command succeeds
      And the output reports "session.name" containing "/sessions/brisk-copper-moth"
      When I run "ctxloom session show amber-quiet-heron --format json"
      Then the command succeeds
      And the output reports "session.children[0]" containing "/sessions/brisk-copper-moth"

    Scenario: A launch with --project naming no ctxloom project is refused, and leaves nothing
      # new: a child in another project (step 8: the cross-repository surface).
      Given an initialized ctxloom project
      And Alice has exported her assistant's token
      And a session "amber-quiet-heron" that is still running
      And an empty directory "nowhere" beside this project
      When I run 'ctxloom session launch amber-quiet-heron --runtime host --workspace none --name brisk-copper-moth --project ../nowhere "review"'
      Then the command exits with code 48
      And the output contains "is in no ctxloom project"
      And no hand-off file was left behind

    Scenario: A child's name may not begin "ask-", which names an approval ask
      # new: an ask's name is a form no session can have (step 8, ask names).
      Given an initialized ctxloom project
      And Alice has exported her assistant's token
      And a session "amber-quiet-heron" that is still running
      When I run 'ctxloom session launch amber-quiet-heron --runtime host --workspace none --name ask-tidy-wren "review"'
      Then the command exits with code 48
      And the refusal is "sessions-harp-invalid"
      And the output contains "ask-"
      And no hand-off file was left behind

    Scenario: A launch for an owner nobody recorded is refused
      # new: session launch.
      Given an initialized ctxloom project
      When I run 'ctxloom session launch nobody-ever-ran --runtime host --workspace none "review"'
      Then the command exits with code 48
      And the output contains "no session is named nobody-ever-ran"
      And no hand-off file was left behind

    Scenario: A launch with no credential for the child is refused, and leaves nothing
      # new: a child needs a credential in its environment. The launch is ONE call the daemon seals and judges at the child's start; the call waits for that judgement and reports the refusal (the daemon's start ended the incarnation launch-failed and told the owner).
      Given an initialized ctxloom project
      And a session "amber-quiet-heron" that is still running
      When I run 'ctxloom session launch amber-quiet-heron --runtime host --workspace none --name brisk-copper-moth "review"'
      Then the command exits with code 48
      And the refusal is "runs-no-credential"
      And the output contains "needs a credential in the environment"
      And the launch of "brisk-copper-moth" was refused with "runs-no-credential"
      And no hand-off file was left behind

    Scenario: A launch naming an agent the project does not define is refused in the library's words
      # new: the refusal is the library's own, never "configuration does not read"; the start's, which the call waits for and reports.
      Given an initialized ctxloom project
      And Alice has exported her assistant's token
      And a session "amber-quiet-heron" that is still running
      When I run 'ctxloom session launch amber-quiet-heron --runtime host --workspace none --agent developer "review"'
      Then the command exits with code 48
      And the refusal is "library-application-launch-no-agent"
      And the output contains "developer"
      And the output contains "agents defined:"
      And the output contains "ctxloom agent create"
      And the output does not contain "does not read"
      And the launch of the child was refused with "library-application-launch-no-agent"
      And no hand-off file was left behind

    Scenario: A child its orchestrator launches gets its credential from the owner's engine environment alone
      # new: an orchestrator's child is handed the owner's curated environment.
      Given an initialized ctxloom project
      And a session "amber-quiet-heron" whose engine environment names ANTHROPIC_API_KEY through its engine block
      And the daemon was started from a shell holding CLAUDE_CODE_OAUTH_TOKEN
      When its orchestrator launches a child "brisk-copper-moth"
      Then the child "brisk-copper-moth" was given ANTHROPIC_API_KEY, and not CLAUDE_CODE_OAUTH_TOKEN

  Rule: A launch past the delegation limit is refused with the real counts

    Scenario: A launch from an owner holding its limit of open children is refused, saying how many it holds and what the limit is
      # new: the refusal crosses the coordinator with its fields; it once read "0 open children, and its limit is 0".
      Given an initialized ctxloom project
      And Alice has exported her assistant's token
      And a session "amber-quiet-heron" that is still running
      And "amber-quiet-heron" holds 16 open children
      When I run 'ctxloom session launch amber-quiet-heron --runtime host --workspace none --name one-too-many "review"'
      Then the command exits with code 48
      And the refusal is "sessions-delegation-limit"
      And the output contains "this session holds 16 open children, and its limit is 16"
      And no hand-off file was left behind

  Rule: A child in another project is whole there

    Scenario: A child in another project keeps its outputs in that project's output folder
      # new: step 8 U2b.
      Given an initialized ctxloom project
      And Alice has exported her assistant's token
      And a session "amber-quiet-heron" that is still running
      And a second project "api" beside this one, initialized with ctxloom, whose config says "output.dir: notes"
      And I run "ctxloom project trust --yes" in the project "api"
      When I run 'ctxloom session launch amber-quiet-heron --runtime host --workspace none --name brisk-copper-moth --project ../api "review the change"'
      And I run "ctxloom session show brisk-copper-moth --format json" in the project "api"
      Then the output reports "session.output_dir" as "notes/brisk-copper-moth" in the project "api"

    Scenario: Each turn a child in another project ends is told to its owner
      # new: step 8 U2b.
      Given a child "brisk-copper-moth" of "amber-quiet-heron" in the project "api" that is open and idle
      When I run 'ctxloom session send --session projects/<api>/sessions/brisk-copper-moth wake "check the tests"'
      Then "amber-quiet-heron" lists "child brisk-copper-moth finished its turn" as waiting for a turn

    Scenario: Closing an owner closes the child it holds in another project
      # new: step 8 U2b.
      Given a child "brisk-copper-moth" of "amber-quiet-heron" in the project "api" that is open and idle
      When I run "ctxloom session close amber-quiet-heron"
      Then the command succeeds
      And the child "brisk-copper-moth" of the project "api" is listed as closed, its engine has exited and its hand-off file is gone

  Rule: A message reaches the child by its delivery, once

    Scenario: A send with no delivery is a usage error, and starts no daemon
      # new: the delivery is a required word.
      Given an initialized ctxloom project
      And no ctxloom daemon is serving for this home
      When I run 'ctxloom session send --session brisk-copper-moth "check the tests"'
      Then the command exits with code 48
      And the output contains "wake, steer, urgent, interrupt"
      And no ctxloom daemon was started


    Scenario Outline: A message to an idle child runs a turn whatever its delivery
      # new: session send.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" that is open and idle
      When I run 'ctxloom session send --session brisk-copper-moth <delivery> "check the tests"'
      Then the command succeeds
      And the child <outcome>

      Examples:
        | delivery  | outcome                         |
        | wake      | ran a turn on "check the tests" |
        | steer     | ran a turn on "check the tests" |
        | interrupt | ran a turn on "check the tests" |

    Scenario: An interrupt cuts the child's turn in flight and runs next
      # new: session send interrupt.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" that is in the middle of a turn
      When I run 'ctxloom session send --session brisk-copper-moth interrupt "stop and look at main.rs"'
      Then the command succeeds
      And the child's turn in flight was interrupted, and its next turn was "stop and look at main.rs"

    Scenario: The same message id sent twice is one message
      # new: a send is keyed by its id.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" that is open and idle
      When I run 'ctxloom session send --session brisk-copper-moth wake "check the tests" --id m1'
      And I run 'ctxloom session send --session brisk-copper-moth wake "check the tests" --id m1'
      Then the command succeeds
      And the child ran one turn on "check the tests"

    Scenario: A message to a closed child is refused
      # new: a closed session takes no message.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" that has been closed
      When I run 'ctxloom session send --session brisk-copper-moth wake "one more thing"'
      Then the command exits with code 48
      And the output contains "session brisk-copper-moth is closed"

  Rule: A clear starts the child's conversation again, in the same session

    Scenario: A clear rotates the child's conversation and keeps its session
      # new: session clear.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" that is open and idle
      When I run "ctxloom session clear brisk-copper-moth"
      Then the command succeeds
      And the child's next turn runs in a new conversation of the same session

  Rule: A close ends the child for good

    Scenario: A close ends the child's engine, deletes its hand-off, and is said once
      # new: session close.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" that is open and idle
      When I run "ctxloom session close brisk-copper-moth"
      Then the command succeeds
      And the child "brisk-copper-moth" is listed as closed, its engine has exited and its hand-off file is gone
      When I run "ctxloom session close brisk-copper-moth"
      Then the command succeeds
      And the output contains "already closed"

    Scenario: Closing an owner closes the children it still holds
      # new: the cascade.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" of "amber-quiet-heron" that is open and idle
      When I run "ctxloom session close amber-quiet-heron"
      Then the command succeeds
      And the child "brisk-copper-moth" is listed as closed, its engine has exited and its hand-off file is gone

    Scenario: Closing a running interactive session stops its assistant on its terminal
      # new: a close reaches the terminal the session runs on.
      Given an initialized ctxloom project
      And an interactive session "amber-quiet-heron" whose assistant is running on its terminal
      When I run "ctxloom session close amber-quiet-heron"
      Then the command succeeds
      And the assistant on its terminal was asked to stop, then killed once its grace had passed
      And "amber-quiet-heron" is listed as closed
