# world: base
# NOT ported: nothing; new (the Captain, 2026-12-15: clients reconnect on API compatibility, not on the exact build; it supersedes OD-61/OD-62, "one version runs at a time", for admission).

@doc
Feature: daemon compatibility — a client uses a daemon of another build when the daemon accepts what the client offers

  Every ctxloom client says which proto packages it offers (the `ctxloom-api`
  header); a daemon accepts a range of each family's versions, whatever its
  build. A command, a terminal session's frontend and a hosted runner use a
  serving daemon of another build when it accepts their offer, and are refused
  LOUDLY, naming the package, when it does not. Build stamps decide one thing
  only: a command of another build replaces a daemon that hosts nothing, so the
  installed build takes over; a daemon that hosts live runs is never stopped for
  its build.

  Rule: A command uses a busy daemon of another build that accepts its offer

    Scenario: A command of this build uses a daemon of another build that hosts a child
      # new: the Captain's 2026-12-15 ruling; Go had one build at a time and no daemon.
      Given an initialized ctxloom project
      And a ctxloom daemon of another build is serving for this home, hosting a child "brisk-copper-moth"
      When I run "ctxloom session list"
      Then the command succeeds
      And the daemon of the other build still serves, and nothing replaced it

    Scenario: A command whose offer the daemon does not accept is refused naming the package, and the daemon is left
      # new: the refusal on a declined offer is the ruling's, and Go had no daemon.
      Given an initialized ctxloom project
      And a ctxloom daemon of another build is serving for this home, hosting a child "brisk-copper-moth"
      And the commands of this scenario offer the package "ctxloom.sessions.v99"
      When I run "ctxloom session list"
      Then the command exits with code 48
      And the error names "daemon-api-client-version-skew"
      And the error names "ctxloom.sessions.v99"
      And the daemon of the other build still serves, and nothing replaced it

  Rule: A command of another build replaces a daemon that hosts nothing

    Scenario: A command of this build replaces an idle daemon of another build
      # new: the idle replacement by build stamp is the ruling's remaining use of the stamp.
      Given an initialized ctxloom project
      And a ctxloom daemon of a newer version is serving for this home
      When I run "ctxloom session list"
      Then the command succeeds
      And the daemon of the other build was replaced by this build's

  Rule: A terminal session's frontend follows a daemon of another build that accepts its offer

    Scenario: A frontend whose daemon was replaced by one of another build is still stopped through it
      # new: a frontend following a daemon of another build is the ruling's, and Go had no daemon.
      Given an interactive session "amber-swift-owl" is running in a terminal
      And its daemon was replaced by a daemon of another build
      When I run "ctxloom daemon stop 2s"
      Then the command succeeds
      And the session's human was told at once "ctxloom is shutting down: this session will be stopped in 2s; finish and exit"
      And the session's engine was stopped and its end recorded

    Scenario: A frontend whose new daemon does not accept its offer says so loudly instead of going quiet
      # new: the loud refusal of a frontend is the ruling's, and Go had no daemon.
      Given the frontends of this scenario read their offer from a file
      And an interactive session "amber-swift-owl" is running in a terminal
      And the session's frontend comes to offer the package "ctxloom.sessions.v99"
      And its daemon was replaced by a daemon of another build
      When the session's engine exits with code 0
      Then the session's terminal said "library-application-notice-follow-refused"
      And the session's terminal said "daemon-api-contract-client-revision-newer"

  Rule: A hosted runner is judged by its offer at the runner service

    Scenario: A runner that offers a package the daemon does not accept is refused, and says so in its log
      # new: the runner service's judgement of an offer is the ruling's, and Go had no daemon.
      Given the runners of this daemon offer the package "ctxloom.runner.v99"
      And a ctxloom daemon is serving for this home
      When a child is launched that will be hosted by a runner
      Then the runner's log says the daemon does not accept its offer, naming "ctxloom.runner.v99"
