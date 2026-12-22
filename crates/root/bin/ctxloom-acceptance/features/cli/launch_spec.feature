# world: base
# NOT ported: nothing; new (P3, owner rulings 2026-11-25).

@doc
Feature: launch spec — what a plan decided is on the event that records it, so no launch reads another component's memory

  RECORD THE DECISION'S OUTPUTS (owner, 2026-11-25: "the events are what was
  actually decided by the aggregate; we don't even persist commands and
  facts"). A run's plan decides its model and effort, its session home, how
  long an ask of it waits, the command that runs its engine, the credential
  sources it names, the environment it gives the engine, the context it hands
  it, its opening prompt, its surfaces (hooks, statusline, denied tools,
  commands, skills, MCP servers), the git identity of its session home and
  the client's program. All of it is the `spec` of its `RunEnqueued`, and a
  launch acts on the record: nothing is handed to the launcher through the
  daemon's memory, a file, or a callback, so a process on another machine can
  launch what was enqueued.

  WHAT AN EARLIER EVENT SAID IS NOT SAID AGAIN. The engine and the workspace
  axis are the session's mint's, the agent the loadout's, the harp, the native
  session id, the project root and the output folder the session's.

  A SECRET RIDES A MESSAGE ONLY SEALED (angzarr-sealed): the environment's
  variable NAMES are on the event and each VALUE sealed to the daemon's key;
  an MCP server's headers and environment likewise. No event of any stream
  holds a credential in the clear.

  The record is read with the test build's `ctxloom test record` (every
  stream, each event's fields as JSON) and `ctxloom test library-events`.

  Rule: A run's enqueue records what its plan decided

    Scenario: A one-shot's enqueue records its context, its prompt, its settings and its environment by name
      # new: P3 item 1.
      Given an initialized ctxloom project
      And a bundle "demo" exists
      And a fragment "testing" in bundle "demo" exists
      And a profile "dev" with bundle "demo"
      And Alice has exported her assistant's token
      And the mock LLM responds "MOCK-REPLY"
      When Alice asks a question with her project's context attached:
        """
        ctxloom run --one-shot --profile dev unicorn-prompt
        """
      Then the command succeeds
      And the record's RunEnqueued event says "spec.prompt" is "unicorn-prompt"
      And the record's RunEnqueued event says "spec.context" contains "FRAGMENT-BODY-testing"
      And the record's RunEnqueued event says "spec.session_home" is "session"
      And the record's RunEnqueued event names the environment variable "CLAUDE_CODE_OAUTH_TOKEN"
      And the record holds "acceptance-fixture-not-real" in no event, in the clear

    Scenario: A run with a profile records its grant and the context its profile loads
      # new: P3 items 1 and 4: the grant was left unset for the human's own session; the terminal session's own enqueue is the run-application unit test `a_terminal_sessions_enqueue_carries_its_plan_and_its_opening_prompt`.
      Given an initialized ctxloom project
      And a bundle "demo" exists
      And a fragment "testing" in bundle "demo" exists
      And a profile "dev" with bundle "demo"
      And Alice has exported her assistant's token
      And the mock LLM responds "MOCK-REPLY"
      When Alice asks a question with her project's context attached:
        """
        ctxloom run --one-shot --profile dev "what does this project expect of me?"
        """
      Then the command succeeds
      And the record's RunEnqueued event says "grant.mcp_servers.0" is "ctxloom"
      And the record's RunEnqueued event says "spec.session_home" is "session"
      And the record's RunEnqueued event says "spec.context" contains "FRAGMENT-BODY-testing"

    Scenario: A server reading a variable opencode cannot read is withheld, said by its notice and left out of the grant
      # new: Captain, 2026-12-15 ("check and refuse"): opencode pastes {env:NAME} as raw text into its JSON config, so a value holding a double quote, a backslash or a line break breaks it; the notice names the server, the variable and the character, never the value.
      Given an initialized ctxloom project
      And a bundle "demo" exists
      And the bundle "demo" ships the MCP server "docs" reading the variable "WORK_KEY"
      And a profile "dev" with bundle "demo"
      And a stand-in opencode that ends its turn at once
      And the environment variable "WORK_KEY" is set to "C:\work"
      When Alice runs a one-shot on opencode:
        """
        ctxloom run --engine opencode --one-shot --profile dev "hello"
        """
      Then the output contains "engine-opencode-value-unreadable"
      And the output contains "WORK_KEY"
      And the output does not contain "C:\work"
      And the record's RunEnqueued event says "grant.withheld_servers.0.server" is "docs"
      And the record's RunEnqueued event says "grant.withheld_servers.0.variable" is "WORK_KEY"
      And the record's RunEnqueued event says "grant.mcp_servers" does not contain "docs"

    Scenario: A hosted child's enqueue records its plan, and no hand-off file holds its launch inputs
      # new: P3 item 2: the hand-off file, the daemon's environment cache and its client programs are gone.
      Given an initialized ctxloom project
      And a child "brisk-copper-moth" that is open and idle
      Then the record's RunEnqueued event of "brisk-copper-moth" says "spec.session_home" is "session"
      And the record's RunEnqueued event of "brisk-copper-moth" names the environment variable "PATH"
      And no hand-off file is kept for "brisk-copper-moth"

  Rule: A turn's answer is a fact of its run's stream

    Scenario: A one-shot's reply is on its run's stream, where a caller that is gone can read it
      # new: P3 item 3: the answer rode in memory from the launcher to its caller.
      Given an initialized ctxloom project
      And the mock LLM responds "MOCK-REPLY"
      When I run "ctxloom run --one-shot unicorn-prompt"
      Then the command succeeds
      And the record's TurnConcluded event says "answer" is "MOCK-REPLY"

  Rule: The library's files are in its stream by content id, once, and never by their bytes

    Scenario: A file's content id is recorded when its content is first seen, and not again by a read that sees nothing new
      # new: D-ids-only (owner, 2026-12-12), reversing "the files' bytes are in the stream" (2026-11-25).
      Given an initialized ctxloom project
      And a bundle "demo" exists
      And a fragment "testing" in bundle "demo" exists
      When I run "ctxloom bundle list"
      And I run "ctxloom bundle list"
      Then the library's record names "fragments/testing.md" by one content id
      And the library's record names "fragments/testing.md" once

    Scenario: A change is recorded as the new content id, beside the old
      # new: D-ids-only.
      Given an initialized ctxloom project
      And a bundle "demo" exists
      And a fragment "testing" in bundle "demo" exists
      When I run "ctxloom bundle list"
      And the file ".ctxloom/content/bundles/v2/demo/fragments/testing.md" is changed by hand to:
        """
        EDITED-BY-HAND
        """
      And I run "ctxloom bundle list"
      Then the library's record names "fragments/testing.md" by 2 different content ids
      And the library's record holds no byte of "EDITED-BY-HAND"

    Scenario: An MCP server's secret is in no event of the record
      # new: D-ids-only: a secret in a library file is never in the stream, sealed or otherwise.
      Given an initialized ctxloom project
      And a bundle "demo" exists
      When the file ".ctxloom/content/bundles/v2/demo/mcp/docs.yaml" is changed by hand to:
        """
        url: https://docs.example/mcp
        headers:
          Authorization: Bearer SECRET-HEADER-VALUE
        """
      And I run "ctxloom bundle list"
      Then the library's record names "mcp/docs.yaml" by one content id
      And the library's record holds no byte of "SECRET-HEADER-VALUE"

  Rule: The user's own engine settings are a stream of their own: the audit stamp of what a launch had, never their content

    Scenario: Her claude settings are recorded by content id when they change, none of their content kept, and a launch names the sequence it saw
      # new: P3 item 7.
      Given an initialized ctxloom project
      And Alice has exported her assistant's token
      And Alice's claude settings, in her own home, say:
        """
        {"model": "opus", "env": {"MY_TOKEN": "SECRET-SETTINGS-VALUE"}}
        """
      And the mock LLM responds "MOCK-REPLY"
      When I run "ctxloom run --one-shot unicorn-prompt"
      Then the command succeeds
      And the record holds a "user-settings" stream whose event says "kind" is "CLAUDE_SETTINGS"
      And the record's RunEnqueued event names the user settings it read
      And the record holds "SECRET-SETTINGS-VALUE" in no event, in the clear

  Rule: A project's secrets are sealed with that project's own key, which ctxloom generates and keeps; no project file is a key source

    Background:
      # new: owner ruling 2026-11-27 (task threefold-canyon, reworked): ctxloom GENERATES
      # each project's one key when it is first needed and keeps it itself,
      # `$CTXLOOM_DATA_DIR/keys/<id>/seal.key` (random, 256 bits, file 0600 in a 0700 directory, never in the repository).
      Given an initialized ctxloom project
      And Alice has exported her assistant's token
      And the mock LLM responds "MOCK-REPLY"

    Scenario: A project with no .env is sealed with the key ctxloom generated and keeps
      # new: owner ruling 2026-11-29 (generated seal key).
      When I run "ctxloom run --one-shot unicorn-prompt"
      Then the command succeeds
      And the record holds "acceptance-fixture-not-real" in no event, in the clear
      And ctxloom keeps a generated seal key for the project, private to its owner

    Scenario: A project's .env is not a key source
      # new: owner ruling 2026-12-02 (one key, nothing reads .env for keys): the launch is sealed with the generated key and says nothing of the file.
      Given the project already has the file ".env":
        """
        KEY_OF_THE_PROJECT=not-a-key-at-all
        """
      And I run "ctxloom project trust --yes"
      When I run "ctxloom run --one-shot unicorn-prompt"
      Then the command succeeds
      And the output does not contain "not-a-key-at-all"
      And the record holds "acceptance-fixture-not-real" in no event, in the clear
      And ctxloom keeps a generated seal key for the project, private to its owner
