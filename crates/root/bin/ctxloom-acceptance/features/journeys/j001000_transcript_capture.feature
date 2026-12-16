# world: base
# Ported from journeys/j001000_transcript_capture.feature (rev f36e8dfb2)
# NOT ported: the @live scenario (it needs a real engine); the scenarios that
#   follow it are new, and prove the same capture with stub engines: a claude
#   that fires the hooks the session registered, and an opencode that runs the
#   plugin its session home holds (under node).

@doc
Feature: Cross-engine transcript capture — every engine's conversation becomes one record you own

  Alice drives whichever engine she likes, through its own native screen, and
  still keeps a lasting memory of what happened. Each engine keeps its
  conversations in its own private store, in its own format, and that store
  changes or disappears when the engine does.

  ctxloom keeps its own record instead. Whatever engine Alice ran, its
  conversation is in ctxloom's record of the session, in one form, so reading
  it back, searching it or resuming it later never depends on which engine she
  happened to use that day.

  Nobody runs an import, and no file is written for it: each thing the engine
  reports is recorded as it happens, so the record can be read while the
  session is still running, from another terminal, as well as after it ends.

  Background:
    Given an initialized ctxloom project

  # Only a real engine, driven through its own screen, can show this end to
  # end.
  @live @pending
  Scenario Outline: An interactive engine run's own log is captured when it exits
    # substitution: Alice reads the session back through ctxloom, as she would, instead of the record's lines being inspected.
    Given a real <agent> agent is available
    When Alice runs her <agent> agent interactively to completion:
      """
      ctxloom run --agent <agent> "leave a mark"
      """
    Then ctxloom's record of that session holds the conversation she just had
    And the record names "<engine>" as the engine she had it with

    Examples:
      | agent       | engine      |
      | claude      | claude-code |

  # opencode has no hook commands: it is heard through the plugin ctxloom
  # writes into its session home, which forwards opencode's own bus events, one
  # at a time and in order, to `ctxloom hook opencode execute <Event>`. The
  # stub opencode loads that plugin (under node, as opencode loads it under
  # Bun) and feeds it the events a real opencode emits for a prompt, a tool
  # call and a reply; its turn also idles, which ends the turn a second time.
  # opencode says nothing of a session's end, and ctxloom records none: a
  # session's end is its run's end, which its listing says.
  Scenario: The events an interactive opencode session emits become the session's transcript
    # new: ruling 58, with a stub opencode on PATH running the real plugin.
    Given Alice has a project that has never used ctxloom
    And Alice has set ctxloom up in her project
    When Alice runs her assistant on opencode interactively, and its plugin forwards the session's events:
      """
      ctxloom run --engine opencode
      """
    Then opencode ran in its session home, with what its plugin's hooks need to reach ctxloom and without OPENCODE_PURE
    And every hook the plugin ran left nothing unrecorded
    And the session's transcript holds her prompt, the tool call with its status, the assistant's words and the turn's end, each once

  # R-terminal-client: an opencode terminal is fed by the run's client, which
  # posts each fed message to the TUI's own HTTP server. The launch gives the
  # TUI port 0 and a password that only its environment holds (never its
  # arguments), and the plugin, inside the TUI, writes into the rendezvous the
  # client waits for the URL its server really serves on and its session.
  Scenario: An interactive opencode session is launched where the run client can feed it
    # new: R-terminal-client (D1 option a), with a stub opencode on PATH running the real plugin.
    Given Alice has a project that has never used ctxloom
    And Alice has set ctxloom up in her project
    When Alice runs her assistant on opencode interactively, and its plugin forwards the session's events:
      """
      ctxloom run --engine opencode
      """
    Then opencode was launched on port 0 under a password only its environment held, and its plugin told the rendezvous the run client waits for where it serves

  # The interactive engine reports what happens through the hooks its session
  # home registers; the stub engine fires them as separate processes, with the
  # environment a real engine gives its hooks, and each one twice.
  Scenario: The hooks an interactive engine fires become the session's transcript
    # new: the end-to-end proof of hook capture, with a stub engine on PATH.
    # The project is hers, never used before: the scenario starts from setup.
    Given Alice has a project that has never used ctxloom
    And Alice has set ctxloom up in her project
    When Alice runs her assistant interactively, and it fires its session's hooks twice each:
      """
      ctxloom run
      """
    Then the assistant's environment held what its hooks need to reach ctxloom
    And every hook it fired answered, said nothing was left unrecorded, and exited 0
    And the session's transcript holds her prompt, the assistant's words in order, the tool call with its input and a digest of its result and the turn's end, each once
    And while the engine ran, its session's transcript already held what its hooks had delivered
    And the session's directory holds its session home and nothing projected from its events
    # A late hook reaches the user's daemon, and what it repeats adds nothing;
    # a late hook with something new is recorded (the scenario below).
    And a hook fired again after the run has ended is answered without failing, and adds nothing a second time

  # A hook is a separate process: one can still be delivering after its
  # engine has exited and the run has ended. What it observed is recorded in
  # its session like anything else; only a repeat of what is already there
  # adds nothing (owner, 2026-11-15: a session records until it is destroyed).
  Scenario: A hook that reports something new after its run has ended is recorded
    # new: owner 2026-11-15 (no session end gates capture).
    Given Alice has a project that has never used ctxloom
    And Alice has set ctxloom up in her project
    When Alice runs her assistant interactively, and it fires its session's hooks twice each:
      """
      ctxloom run
      """
    And after the run has ended, a hook of her session reports a turn's end it had not reported
    Then that hook answered, said nothing was left unrecorded, and exited 0
    And the session's transcript ends with that turn's end, once
    And the session is listed as ended under its own name

  # claude's /clear starts a new conversation in the same session: its
  # SessionStart hook says `clear` and names the new conversation. The
  # session's record keeps the clear as its own line, binds the new
  # conversation, and keeps the old one in its lineage, so the next turn on
  # the session resumes the conversation after the clear.
  Scenario: A clear in an interactive session is recorded, and the session resumes after it
    # new: owner 2026-11-15 (clears captured, typed).
    Given Alice has a project that has never used ctxloom
    And Alice has set ctxloom up in her project
    When Alice runs her assistant interactively, and clears its conversation between two prompts:
      """
      ctxloom run
      """
    Then every hook it fired answered, said nothing was left unrecorded, and exited 0
    And the session's transcript holds her first prompt, its turn's end, the clear, her second prompt and its turn's end, each once
    And the session's record keeps the conversation before the clear in its lineage
    When Alice takes another turn on that session with "and then?"
    Then the assistant was resumed on the conversation after the clear

  # The engine names its own conversation when the session starts (claude's
  # SessionStart); that is what `run --session` resumes. Nothing waits for
  # the session's end to learn it. The SessionStart hook delivers that bind
  # to the user's daemon like any capture fact, and holds it like one.
  Scenario: A terminal session is resumed on the conversation its start named
    # new: owner 2026-11-15 (no session end); ruling 115; H-Q9 folded in.
    Given Alice has a project that has never used ctxloom
    And Alice has set ctxloom up in her project
    And Alice has run her assistant interactively, and its engine named its conversation "00000000-0000-4000-8000-0000000000bb" when it started
    When Alice takes another turn on that session with "and then?"
    Then the command succeeds
    And the assistant was resumed on its own session "00000000-0000-4000-8000-0000000000bb"

  # A compaction is in the session's record, typed: before and after, with
  # what set it off, and of the summary the engine wrote only its size and
  # digest, never its text.
  Scenario: A compaction in an interactive session is recorded as its size and digest
    # new: owner 2026-11-15 (compaction in the log, typed).
    Given Alice has a project that has never used ctxloom
    And Alice has set ctxloom up in her project
    When Alice runs her assistant interactively, and it compacts its context once by hand:
      """
      ctxloom run
      """
    Then every hook it fired answered, said nothing was left unrecorded, and exited 0
    And the session's transcript holds the compaction before and after it, with its trigger "manual" and the summary's size and digest, and not its text

  # A session opened with a prompt on its command line: the engine submits it
  # as its first prompt, and its UserPromptSubmit hook records it. Hooks are
  # the only source of the conversation (ruling 26's principle), so the
  # launcher does not record it a second time.
  Scenario: An interactive session opened with a prompt records that prompt once
    # new: the opening prompt was recorded twice, by the launcher and the hook.
    Given Alice has a project that has never used ctxloom
    And Alice has set ctxloom up in her project
    When Alice runs her assistant interactively on an opening prompt, and it fires its session's hooks twice each:
      """
      ctxloom run "Run the shell command: echo hi"
      """
    Then the assistant's environment held what its hooks need to reach ctxloom
    And every hook it fired answered, said nothing was left unrecorded, and exited 0
    And the session's transcript holds her prompt, the assistant's words in order, the tool call with its input and a digest of its result and the turn's end, each once

  # A one-shot's assistant is a child turn (`claude -p`), heard through the
  # same hooks (owner ruling 51): its session home registers the per-turn
  # events, which call back to Alice's daemon, as every hook does. The stub
  # engine fires them as the interactive one does, each twice.
  Scenario: The hooks a one-shot's assistant fires become the session's transcript
    # new: hook capture of a child turn, with a stub engine on PATH.
    Given Alice has a project that has never used ctxloom
    And Alice has exported her assistant's token
    And Alice has set ctxloom up in her project
    When Alice asks her assistant one thing, and it fires its turn's hooks twice each:
      """
      ctxloom run --one-shot "Run the shell command: echo hi"
      """
    Then the assistant's reply is printed
    And the assistant's turn held what its hooks need to reach ctxloom, and not the primary's token
    And the assistant's turn registered the hooks of a turn and not those of a session
    And every hook it fired answered, said nothing was left unrecorded, and exited 0
    And the session's transcript holds her prompt, the assistant's words in order, the tool call with its input and a digest of its result and the turn's end, each once
    And the session's directory holds its session home and nothing projected from its events

  # Hooks are the only source of a one-shot's conversation: one whose hooks
  # never fire keeps none (the accepted cost), and still answers.
  Scenario: A one-shot whose hooks never fire still answers, and keeps no conversation
    # new: the cost of ruling 26, stated.
    Given Alice has a project that has never used ctxloom
    And Alice has exported her assistant's token
    And Alice has set ctxloom up in her project
    When Alice asks her assistant one thing, and it fires no hooks:
      """
      ctxloom run --one-shot "Run the shell command: echo hi"
      """
    Then the assistant's reply is printed
    And the session's transcript holds no prompt and no words of the assistant's

  # Ruling 114: a ctxloom asked to stop while its assistant works (a SIGTERM,
  # a SIGHUP, or a SIGINT for a one-shot) passes the stop on to the assistant,
  # gives it a bounded grace to exit, records its run's end and exits as
  # a shell reports the signal, instead of dying and leaving the assistant
  # working with no one listening.
  Scenario: A one-shot asked to stop stops its assistant first and ends its session
    # new: signal forwarding, with a stub engine on PATH.
    Given Alice has a project that has never used ctxloom
    And Alice has exported her assistant's token
    And Alice has set ctxloom up in her project
    When Alice asks her assistant one thing, and stops ctxloom with a SIGTERM while the assistant works:
      """
      ctxloom run --one-shot "Run the shell command: sleep 30"
      """
    Then the assistant was asked to stop, and was gone before ctxloom exited
    And ctxloom exited 143, saying the run was stopped by SIGTERM
    And after it ended, its session is listed as ended under its own name
