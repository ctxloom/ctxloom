# world: base
# NOT ported: nothing; the scenarios are new.

@doc
Feature: the primary's loop — it launches a child, messages it, hears back, is resumed and survives a restart, each message told once

  Alice's session runs on her terminal (`ctxloom run`, on the claude stand-in whose messaging
  socket records every post). Its engine launches a child and messages it through ctxloom's MCP
  server; the child reports by ending its turn, which the daemon tells to its owner as a message
  the run's own client posts on her engine's socket. A message is told to an engine at most once:
  across a daemon's restart, across a resume of an ended session, and after the engine refused a
  post and the turn ended.

  A scenario that says a message was told once makes a LATER message arrive first: the feed is in
  order, so an earlier message told twice would be on the record before the later one.

  Background:
    Given Alice has a project that has never used ctxloom
    And Alice has exported her assistant's token
    And Alice has set ctxloom up in her project
    And Alice's orchestrator can delegate to two agents, "librarian" and "cartographer", each carrying its own distinct guidance in its own profile
    And Alice's session "amber-quiet-heron" is running

  Rule: A primary launches a child, messages it, and hears back, each once

    Scenario: The primary's launch, its message and the child's two turn ends each reach their engine once
      # new: the primary's whole loop on a terminal run client, each message counted.
      Given Alice's session "amber-quiet-heron" is idle in her terminal, the ctxloom MCP server its engine started watching it
      When the engine of "amber-quiet-heron" calls "child_launch" for "brisk-copper-moth" with agent "librarian" and task "say what guidance you were given"
      Then her engine's socket was posted 1 wakes in all, the last holding "child brisk-copper-moth finished its turn"
      When the engine of "amber-quiet-heron" calls "message_send" for "brisk-copper-moth" with wake "look at main.rs"
      Then the child received "look at main.rs" exactly once
      And her engine's socket was posted 2 wakes in all, the last holding "child brisk-copper-moth finished its turn"

  Rule: A child's report reaches its terminal owner once, as message text

    Scenario: A report its child sends is posted to the primary's terminal once, after the turn's notice
      # new: the report reaches the owner's terminal through its run's client, never through a prompt hook.
      Given Alice's session "amber-quiet-heron" is idle in her terminal, the ctxloom MCP server its engine started watching it
      When the engine of "amber-quiet-heron" calls "child_launch" for "brisk-copper-moth" with agent "librarian" and task "say what guidance you were given"
      Then her engine's socket was posted 1 wakes in all, the last holding "child brisk-copper-moth finished its turn"
      When "brisk-copper-moth" reports "REPORT-FROM-CHILD" to "amber-quiet-heron"
      Then her engine's socket was posted 2 wakes in all, the last holding "REPORT-FROM-CHILD"
      And her engine's socket was posted "REPORT-FROM-CHILD" in exactly one of its posts

  Rule: A daemon killed mid-loop is replaced, and nothing told before it is told again

    Scenario: The next daemon tells the primary what comes after, and the child its message once
      # new: a daemon killed mid-loop, nothing told before it told again.
      Given Alice's session "amber-quiet-heron" is idle in her terminal, the ctxloom MCP server its engine started watching it
      When the engine of "amber-quiet-heron" calls "child_launch" for "brisk-copper-moth" with agent "librarian" and task "say what guidance you were given"
      Then her engine's socket was posted 1 wakes in all, the last holding "child brisk-copper-moth finished its turn"
      When the daemon is killed outright
      And a ctxloom daemon starts serving for this home
      Then "amber-quiet-heron" is watched again by the next daemon, and its run was not ended lost
      When the engine of "amber-quiet-heron" calls "message_send" for "brisk-copper-moth" with wake "look at main.rs"
      Then the child received "look at main.rs" exactly once
      And her engine's socket was posted 2 wakes in all, the last holding "child brisk-copper-moth finished its turn"

  Rule: A wake queued for a terminal and never fed is told once by the daemon that comes after

    Scenario: A wake nobody fed is posted once after the daemon is replaced, and not again after another
      # new: a turn queued and never recorded fed (no run client to take it) is owed, not lost, across a restart.
      Given Alice's session "amber-quiet-heron" is idle in her terminal, the ctxloom MCP server its engine started watching it
      And her run's client is held, so that nothing feeds her terminal
      When "amber-quiet-heron" is sent the wake "while no one was feeding"
      Then "amber-quiet-heron" lists "while no one was feeding" as pending
      And nothing was posted on her engine's socket
      When the daemon is killed outright
      And a ctxloom daemon starts serving for this home
      Then "amber-quiet-heron" is watched again by the next daemon, and its run was not ended lost
      When her run's client is let go
      Then her engine's socket was posted 1 wakes in all, the last holding "while no one was feeding"
      When the daemon is killed outright
      And a ctxloom daemon starts serving for this home
      Then "amber-quiet-heron" is watched again by the next daemon, and its run was not ended lost
      When "amber-quiet-heron" is sent the wake "and one after"
      Then her engine's socket was posted "while no one was feeding" once, and "and one after" once after it

  Rule: Wakes owed to a terminal when its client attaches are posted in the order they were sent

    Scenario: Three wakes nobody fed are posted in the order sent after the daemon is replaced
      # new: three turns owed at the attach are told in feed order, each once.
      Given Alice's session "amber-quiet-heron" is idle in her terminal, the ctxloom MCP server its engine started watching it
      And her run's client is held, so that nothing feeds her terminal
      When "amber-quiet-heron" is sent the wake "first one"
      And "amber-quiet-heron" is sent the wake "second one"
      And "amber-quiet-heron" is sent the wake "third one"
      Then "amber-quiet-heron" lists "third one" as pending
      And nothing was posted on her engine's socket
      When the daemon is killed outright
      And a ctxloom daemon starts serving for this home
      Then "amber-quiet-heron" is watched again by the next daemon, and its run was not ended lost
      When her run's client is let go
      Then her engine's socket was posted "first one", "second one" and "third one" in that order, and no more

  Rule: A message waiting for an ended primary is told to its resumed terminal once

    Scenario: A wake sent while her session was ended is posted when she resumes it, and not again
      # new: a wake waiting for an ended primary reaches its resumed terminal once.
      Given Alice's session "amber-quiet-heron" has ended, and was sent the wake "while you were out"
      When Alice resumes "amber-quiet-heron" on her terminal, the ctxloom MCP server its engine started watching it
      And "amber-quiet-heron" is sent the wake "and one after"
      Then her engine's socket was posted "while you were out" once, and "and one after" once after it

  Rule: A post the engine refused is told again once a turn ends

    Scenario: A refused wake is posted to the engine when its turn ends, and once
      # new: a post the engine refused is told again at the turn boundary.
      Given Alice's session "amber-quiet-heron" is idle in her terminal, whose engine's socket refuses every post
      When "amber-quiet-heron" is sent the wake "while you were busy"
      Then her engine refused the wake once, and "amber-quiet-heron" holds it
      And nothing was posted on her engine's socket
      When her engine's socket takes posts again
      And her engine ends its turn, as its Stop hook tells "amber-quiet-heron"
      Then her engine's socket was posted 1 wakes in all, the last holding "while you were busy"

    Scenario: A refused wake is posted once when the daemon is replaced before the turn ends
      # new: a refused post survives a daemon's replacement.
      Given Alice's session "amber-quiet-heron" is idle in her terminal, whose engine's socket refuses every post
      When "amber-quiet-heron" is sent the wake "while you were busy"
      Then her engine refused the wake once, and "amber-quiet-heron" holds it
      When the daemon is killed outright
      And a ctxloom daemon starts serving for this home
      Then "amber-quiet-heron" is watched again by the next daemon, and its run was not ended lost
      When her engine's socket takes posts again
      And her engine ends its turn, as its Stop hook tells "amber-quiet-heron"
      Then her engine's socket was posted 1 wakes in all, the last holding "while you were busy"

    Scenario: A wake refused twice is posted once, however many daemons attach after
      # new: a post refused twice is told once, across re-attaches.
      Given Alice's session "amber-quiet-heron" is idle in her terminal, whose engine's socket refuses every post
      When "amber-quiet-heron" is sent the wake "while you were busy"
      Then her engine refused the wake once, and "amber-quiet-heron" holds it
      When her engine ends its turn on the prompt "turn-1", as its Stop hook tells "amber-quiet-heron"
      Then her engine refused the wake 2 times, and "amber-quiet-heron" holds it
      When the daemon is killed outright
      And a ctxloom daemon starts serving for this home
      Then "amber-quiet-heron" is watched again by the next daemon, and its run was not ended lost
      When her engine's socket takes posts again
      And her engine ends its turn on the prompt "turn-2", as its Stop hook tells "amber-quiet-heron"
      Then her engine's socket was posted 1 wakes in all, the last holding "while you were busy"
      When the daemon is killed outright
      And a ctxloom daemon starts serving for this home
      Then "amber-quiet-heron" is watched again by the next daemon, and its run was not ended lost
      When "amber-quiet-heron" is sent the wake "and one after"
      Then her engine's socket was posted "while you were busy" once, and "and one after" once after it
