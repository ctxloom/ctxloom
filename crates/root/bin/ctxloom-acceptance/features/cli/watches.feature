# world: base
# NOT ported: nothing; new (P4, owner rulings 2026-11-25, pattern 2).

@doc
Feature: watches — a watch follows its stream from a position, so a restart, a second daemon or a crowd of watchers changes nothing it reports

  WATCHES TAIL THE STREAM (the messages-only design, pattern 2). Every
  server-streaming read (`WatchRun`, `GetRun`, `WatchLibrary`, `WatchSession`,
  `WatchTop`) reports the events of a stream from a POSITION, the next
  sequence it owes, never from an in-memory list, a callback or a wake
  channel, and holds no thread of the daemon while it waits. So a run is
  watched from its stream by a daemon that did not host it (and one that has
  forgotten it), and a watch resumed at a position after a restart reports
  what follows, none twice and none lost.

  The test build's `ctxloom test watch-run <run> [--from <position>]` (hidden,
  test-support) opens `WatchRun` and prints one JSON line a event reported:
  `{"position": <sequence>, "event": <the RunEvent's JSON>}`, and ends when
  the run's end was reported. That a crowd of watches holds no thread is the
  unit test's (`tail.test.rs`: 256 watches, one blocking thread) and the
  structural test's (`watches_tail.test.rs`: no watch is pumped through the
  blocking pool); an acceptance scenario would only count threads.

  Rule: A run's watch is served from its stream

    Scenario: A one-shot's run is watched from its stream after the daemon that hosted it is gone
      # new: P4 (row 2: the one-shot table and its ended list).
      Given an initialized ctxloom project
      And Alice has exported her assistant's token
      And the mock LLM responds "MOCK-REPLY"
      When I run "ctxloom run --one-shot hello"
      Then the command succeeds
      When the daemon is stopped and the next command starts another
      And Alice watches the run her one-shot made
      Then the watch reports the reply "MOCK-REPLY", then the run's end, each once, in order

    Scenario: A watch resumed after the last complete page it was given reports nothing again, and one resumed at that page is told the whole page
      # new: P4 (row 2; a watch a restart cannot resume). Pages are discrete:
      # the reply and the end of a run are one page, told together.
      Given an initialized ctxloom project
      And Alice has exported her assistant's token
      And the mock LLM responds "MOCK-REPLY"
      When I run "ctxloom run --one-shot hello"
      Then the command succeeds
      When Alice watches the run her one-shot made
      Then the watch reports the reply "MOCK-REPLY", then the run's end, each once, in order
      When the daemon is stopped and the next command starts another
      And Alice resumes her watch of the run at the page of its last event
      Then the resumed watch reports the whole page again, the reply then the run's end
      When Alice resumes her watch of the run after the page of its last event
      Then the resumed watch reports nothing
