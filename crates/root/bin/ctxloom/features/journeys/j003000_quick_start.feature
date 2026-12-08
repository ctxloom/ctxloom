# world: base
# NOT ported: nothing; the journey is new (task clammy-shame, owner rulings of
#   2026-12-06): the Quick Start advert, recorded as a cast for the site.
#
# Both scenarios type `ctxloom init` at the prompt of a shell (`sh -i`, a
# plain `$ ` prompt, a clean environment) on a real pseudo-terminal (the pty
# port, read through vt100; a build without the `pty-unix` feature has none,
# and nextest lists this feature's test as ignored, never as passed), answer
# what the screen asks, close the shell with `exit`, and wait
# for a turn's end in ctxloom's own session transcript. The first runs a real
# Claude Code on Haiku, only when CTXLOOM_LIVE=1 asks for it, on the token
# CLAUDE_CODE_OAUTH_TOKEN holds, else the lanes' token file
# (CTXLOOM_LANE_CLAUDE_TOKEN_FILE, else ~/.config/secrets/claude-oauth-token).
# Not asked for, it is skipped, said `SKIP` on the run's output; asked for
# with no token, it FAILS, naming the token file it tried. The second runs
# the same terminal mechanics with a stand-in for Claude Code, and needs no
# token.

@doc
Feature: Quick Start: take ctxloom's defaults, then let a real agent work

  Why do I care? Because a first-time user gets a working, configured agent
  without choosing anything. `ctxloom init` asks a few questions, each with a
  default; pressing Enter at every one is a sound setup. Then the setup
  interview runs in Claude Code itself, and ctxloom restarts her into the
  session it configured, where the agent carries the guidance ctxloom set up
  for it.

  Background:
    Given a pseudo-terminal of 100 columns and 40 rows
    And Alice's project is an empty directory

  @cast @live
  Scenario: Alice takes every default, and her configured agent fixes a compiler warning
    # new: the Quick Start advert (clammy-shame).
    Alice has never used ctxloom. She runs `ctxloom init` and presses Enter at
    every question. Claude Code opens on ctxloom's setup interview, sizes up
    the project and asks its questions; she gives all her answers in one
    message instead, so nobody waits on her. ctxloom then
    restarts her into the session the interview configured. There she asks
    for a tiny Rust project with a compiler warning, an unused import, and
    for the warning to be fixed. The agent removes the import rather than
    hiding the warning (no `allow`, no `as _`), and a clean build shows it.
    Every command here ran as shown, against a real model.

    Given Alice has a Claude Code token, and has asked for the live run
    When Alice runs "ctxloom init" at the terminal
    And she presses Enter at each of init's questions
    Then Claude Code opens on ctxloom's setup interview
    When she approves each permission Claude Code asks for, until it asks her a question
    And she presses Esc, to answer in her own words
    And she sends Claude Code:
      """
      Take every default and do not ask me anything: no languages, no infrastructure calls, and the model claude-haiku-5-5 for every agent. Skip the model search. Run ctxloom doctor, then tell me you are done.
      """
    And she approves each permission Claude Code asks for, until its turn ends
    And she types "/exit" and presses Enter
    Then init asks "Restart into your configured session? [Y/n]"
    When she presses Enter
    Then Claude Code opens again, in her configured session
    When she sends Claude Code:
      """
      Create a hello-world Rust project in the directory hello whose src/main.rs has the line use std::collections::HashMap; and never uses it, so that cargo build prints a warning. Build it, then fix the warning and build it again.
      """
    And she approves each permission Claude Code asks for, until its turn ends
    And she types "/exit" and presses Enter
    Then init exits, and her shell's prompt is back
    When she types "exit" and presses Enter
    Then her shell exits with init's exit code, 0
    And "cd hello && cargo build" succeeds and prints no "warning"
    And "grep -rn 'use std::collections::HashMap' hello/src" prints nothing
    And "grep -rn allow hello/src" prints nothing
    And "ctxloom session list --ended --format text" lists the interview and her configured session

  Scenario: At a terminal, init asks its questions, opens the interview, and offers the restart
    # new: the advert's terminal mechanics, with a stand-in for Claude Code that exits at once; no token needed.
    Given Alice's assistant is a stand-in for Claude Code that exits at once
    And git reaches a local stand-in for ctxloom-default
    And Alice's ctxloom config gives Claude Code its token from a file
    When Alice runs "ctxloom init" at the terminal
    And she presses Enter at each of init's questions
    Then init asks "Restart into your configured session? [Y/n]"
    When she presses Enter
    Then init exits, and her shell's prompt is back
    When she types "exit" and presses Enter
    Then her shell exits with init's exit code, 0
    And the stand-in was started twice: for the interview, then for her configured session
    And each launch was given the token from that file
    And "ctxloom session list --ended --format text" lists the interview and her configured session
