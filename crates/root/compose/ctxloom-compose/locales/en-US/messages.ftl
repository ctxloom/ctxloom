# Messages for the crate's errors. Each id is an error's code, which begins
# with the crate's name; the variables are its args.

ctxloom-compose-real-home-in-test = a test build refuses the real account's ctxloom home { $home }: a test must name a temporary home
ctxloom-compose-real-home-in-test-fix = point CTXLOOM_DATA_DIR (or HOME) at a temporary directory
ctxloom-compose-temp-root-on-real-store = this project root, { $root }, is in a temporary location, but the data directory, { $home }, is the account's real ctxloom store: a throwaway project would be registered there
ctxloom-compose-temp-root-on-real-store-fix = point CTXLOOM_DATA_DIR (or --data-dir) at a sandbox directory, or set CTXLOOM_ALLOW_TEMP_ROOT_ON_REAL_STORE=1 to use the real store on purpose
ctxloom-compose-test-ended = the test that started this command has ended (its lifeline { $lifeline } is cut): nothing is made or started for it
ctxloom-compose-test-ended-fix = none: a test build ends with its test
ctxloom-compose-no-home = there is no home directory: { $variable } is not set, nor is CTXLOOM_DATA_DIR
ctxloom-compose-bare-root = { $flag } names the project's directory: a bare { $flag } names none
ctxloom-compose-bare-root-fix = pass --root=<dir>, or set CTXLOOM_ROOT; the account's home is a project root only when named
ctxloom-compose-bad-session = { $session } is not a session id: { $ext_err_txt }
ctxloom-compose-output = the answer could not be written: { $ext_err_txt }
ctxloom-compose-no-runtime = cannot start a runtime to open the store: { $ext_err_txt }
ctxloom-compose-daemon-other-home = the user's daemon serves the ctxloom home { $daemon_home }, not this command's { $home }: there is one daemon per OS user
ctxloom-compose-daemon-newer = the user's ctxloom daemon is newer than this ctxloom: its discovery file is format { $found }, and this one reads up to { $current }
ctxloom-compose-daemon-newer-fix = run the newer ctxloom (the one that started the daemon), or stop the daemon (`ctxloom daemon stop`) so this one can start its own
ctxloom-compose-project-unnamed = the project at { $root } has no project id yet, and a dry run never makes one
ctxloom-compose-project-unnamed-fix = run `ctxloom init` in { $root } to give the project its id
ctxloom-compose-project-not-made = no ctxloom project at { $root }: it has no .ctxloom directory, and a run makes none
ctxloom-compose-project-not-made-fix = run `ctxloom init` in { $root } to make the project, then run again
# A DRAFT: no project root outside git (the user's home is never taken for one).
ctxloom-compose-project-root-needed = no project root: { $cwd } has no .ctxloom of its own, is not in a git repository, and no root was named
ctxloom-compose-project-root-needed-fix = name the project root with `--root=<dir>` (or CTXLOOM_ROOT), `--root` alone for your home directory, or run `ctxloom init` in { $cwd } to make it one
# Step 10a U0: not drafted in the red spec (a failure of the machine, exit 32).
ctxloom-compose-checkout = the library checkout's name at { $path } could not be read or written: { $ext_err_txt }
# Step 10c U13 rework (a DRAFT): the scanner could not walk a library tree.
ctxloom-compose-scan = the library at { $path } could not be read: { $ext_err_txt }
ctxloom-compose-daemon-other-home-fix = run the command with the ctxloom home { $daemon_home }, or stop that daemon from it (`ctxloom daemon stop`) before using { $home }
# The daemon cluster's cap (owner ruling 2026-11-18). DRAFT wording, the
# owner's to approve: `daemon serve` that lost the single-instance lock.
ctxloom-compose-daemon-instance-held = another ctxloom daemon holds this account's single-instance lock { $lock }, so this one does not serve
# DRAFT wording, the owner's to approve: a client run inside a session (its
# CTXLOOM_SESSION is set) only connects to the daemon, so one that is not
# serving is not started for it.
ctxloom-compose-child-daemon-unreachable = no ctxloom daemon serves, and a client run with { $variable } set only connects to one: it never starts or replaces one
ctxloom-compose-child-daemon-unreachable-fix = start the daemon from your own terminal (`ctxloom daemon start`; `ctxloom daemon status` shows its state), then run the command again
# DRAFT wording, the owner's to approve: a client run inside a session was
# asked to start the daemon, which it never does.
ctxloom-compose-child-daemon-start-refused = a client run with { $variable } set never starts a ctxloom daemon, so this command cannot
ctxloom-compose-child-daemon-start-refused-fix = start the daemon from your own terminal (`ctxloom daemon start`), then run the command again
# DRAFT wording, the owner's to approve: a client gave up waiting for the
# daemon, naming the last state it saw it in.
ctxloom-compose-daemon-wait-expired = gave up waiting for the ctxloom daemon after { $seconds } seconds: { $phase ->
    [warming] it was still warming up
    [stalled] it was alive but stalled
   *[not-started] no daemon ever answered
}
ctxloom-compose-daemon-wait-expired-fix = look at the daemon's log (`ctxloom daemon status` names it), or stop the daemon with `ctxloom daemon stop`, then run the command again
# DRAFT wording, the owner's to approve: a client that would start the daemon
# finds the record its supervisor left on giving up on this build.
ctxloom-compose-daemon-gave-up = no ctxloom daemon was started: its supervisor gave up on this build at { $at } ({ $why })
ctxloom-compose-daemon-gave-up-fix = look at the daemon's log (`ctxloom daemon status` names it), then run `ctxloom daemon start` to try again; a newly installed ctxloom tries on its own
# DRAFT wording, the owner's to approve: the variable that sets how long a
# client waits for the daemon holds something other than whole seconds.
ctxloom-compose-daemon-wait-invalid = { $variable } is "{ $value }", which is not a whole number of seconds above zero
ctxloom-compose-daemon-wait-invalid-fix = set { $variable } to the most seconds a command may wait for the daemon (for example 300), or unset it for the default of five minutes
# DRAFT wording, the owner's to approve: said on stderr when a client has
# waited a while for the daemon.
ctxloom-compose-daemon-waiting = waiting for the ctxloom daemon { $phase ->
    [warming] to warm up
    [stalled] to answer again
   *[not-started] to start
}
ctxloom-compose-seed = the test seed could not plant the session: { $ext_err_txt }
ctxloom-compose-test-output = a test command's answer could not be written: { $ext_err_txt }
ctxloom-compose-test-refused = the test command { $verb } refused, as it always does
ctxloom-compose-test-refused-fix = nothing to fix: ask for the other test command
ctxloom-compose-test-findings = { $count } fatal findings
# s4-Q14 (H3): DRAFT wording, the owner's to approve. A command's flush of
# the home's holds could never deliver these (said once a session).
ctxloom-compose-held-set-aside = set aside { $count } held facts of { $session }, which will never be recorded: { $why }; they are kept beside the session's hold under ~/.ctxloom/held, and not delivered again
# Q-N4: the outbox signal's three states, said by the command whose flush
# touched the session's hold. DRAFT wording, the owner's to approve (Q-N9).
ctxloom-compose-held-queued = { $remaining } held facts of { $session } are queued: they wait in its hold for a later command or hook to deliver them
ctxloom-compose-held-draining = draining the hold of { $session }: { $delivered } facts delivered, { $remaining } still held, and the daemon stopped answering
ctxloom-compose-held-clear = the hold of { $session } is clear: { $delivered } facts delivered, { $duplicate } already recorded, { $set_aside } set aside
ctxloom-compose-devcontainer-ambiguous = more than one devcontainer is found, and none is the project's own: { $paths }
ctxloom-compose-devcontainer-ambiguous-fix = keep one, or put the project's at .devcontainer/devcontainer.json or .devcontainer.json
ctxloom-compose-devcontainer-unreadable = the devcontainer at { $path } could not be read: { $ext_err_txt }
ctxloom-compose-daemon-config-unreadable = the daemon did not start: the home config at { $path } does not read: { $cause }
ctxloom-compose-daemon-config-unreadable-fix = fix or remove the home config, then run the command again; `ctxloom doctor` names what is wrong with it
ctxloom-compose-hook-input-too-large = a hook's input is longer than { $limit } bytes and was refused
ctxloom-compose-container-guest-unusable = the container child has no ctxloom it can run: the guest binary { $path } is absent or is not a static executable, so the child's MCP server and hooks could not start
ctxloom-compose-container-guest-unusable-fix = install ctxloom with `just install`, which builds the static guest binary from the same tree as the daemon and installs it beside the daemon's own
ctxloom-compose-container-daemon-unreachable = the container child's endpoint for the daemon, { $endpoint }, is the host's loopback, which inside the container is the container's own: the child's MCP server and hooks could never reach the daemon
ctxloom-compose-container-daemon-unreachable-fix = give the child a daemon endpoint it can reach from a container (a mounted run socket) before launching it in one
ctxloom-compose-library-migrate = the home library could not be moved ({ $step }): { $detail }
ctxloom-compose-library-migrate-fix = { $placed ->
    [1] the library is in place and the originals are partly moved into library-pre-migrate (until the move is finished ctxloom refuses this home); fix what it names, then run `ctxloom library migrate` again to finish
   *[other] nothing of yours was changed; fix what it names, then run `ctxloom library migrate` again
  }
