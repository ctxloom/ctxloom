# Messages for the program's own errors. Each id is an error's code, which begins with
# the program's name; the variables are its args.

ctxloom-next-working-directory = the working directory cannot be read: { $ext_err_txt }
ctxloom-next-this-program = this program's own place cannot be found: { $ext_err_txt }
ctxloom-next-supervisor-failed = the supervisor could not keep the home: { $why }
ctxloom-next-stop-failed = the daemon could not be stopped: { $why }
ctxloom-next-daemon-failed = the daemon could not serve: { $why }
ctxloom-next-cannot-start-supervisor = the supervisor could not be started from { $program }: { $ext_err_txt }; its log is { $log }
ctxloom-next-supervisor-ended = the supervisor ended with { $status } before the daemon served; read its log, { $log }
ctxloom-next-daemon-not-serving = the daemon did not serve within { $seconds } seconds; read the log of the supervisor, { $log }, and of the daemon beside it
ctxloom-next-watch-failed = the wait for the daemon could not be set up: { $ext_err_txt }
ctxloom-next-hook-failed = the hook could not be run: { $why }
ctxloom-next-hook-input-cut = the hook's input was cut short ({ $why }); what was read of it is passed on
ctxloom-next-test-home = the test home { $path } cannot be used: { $ext_err_txt }
ctxloom-next-runner-failed = the runner could not go on: { $why }
ctxloom-next-run-record-damaged = the run record of { $worker } cannot be opened ({ $problem }): { $file } is left as it is, and nothing starts until it is set aside with: ctxloom worker set-aside-record { $worker }
ctxloom-next-set-aside-failed = the run record of { $worker } could not be set aside: { $why }
ctxloom-next-set-aside-in-use = the run record of { $worker } is not set aside while its agent runs; stop the worker first
ctxloom-next-nothing-damaged = { $worker } has no run record that cannot be opened
ctxloom-next-run-ended-for-upgrade = { $worker } was ended because ctxloom was upgraded while it ran, and the new version cannot talk to this one; it goes on in the same conversation with: ctxloom worker resume { $worker }
ctxloom-next-old-agent-runs = an agent of an earlier run of { $worker } still runs where ctxloom cannot end it ({ $place }: { $why }); nothing is started beside it, and { $worker } goes on when it has exited
ctxloom-next-daemon-not-asked = the daemon runs, but it could not be asked how many agents run ({ $why }); agents may run still: see "ctxloom daemon status"
ctxloom-next-agents-not-stopped = the daemon runs but did not serve within { $seconds } seconds, so no agent was ended and nothing was stopped; wait until it serves (ctxloom daemon status), then run ctxloom daemon stop --with-agents again
ctxloom-next-no-daemon-to-end-agents = no daemon runs, so no agent was ended, and agents can outlive a daemon; run ctxloom daemon start, then ctxloom daemon stop --with-agents again
ctxloom-next-trust-by-agent = only the person agrees to a project: this is the environment of an agent of ctxloom's ({ $variable } is set), so nothing was asked and nothing was changed; run ctxloom-next project trust yourself, in your own terminal
ctxloom-next-trust-needs-terminal = ctxloom-next project trust asks you, so it needs your terminal for its input and its output; run it in a terminal, not in a pipe or a script
ctxloom-next-no-project-here = { $folder } is in no project with a .ctxloom folder, so there is nothing to trust
ctxloom-next-not-trusted = { $project } is not trusted; nothing was changed
ctxloom-next-trust-terminal = what project trust shows could not be written to the terminal: { $ext_err_txt }
ctxloom-next-project-unreadable = the library of the project cannot be read, so there is nothing to show: { $why }
ctxloom-next-change-stale = { $path } has changed since it was read, so nothing was written; look at it as it is now, and make the change again if it is still wanted
ctxloom-next-change-exists = { $path } is there already, so nothing was written
ctxloom-next-change-missing = { $path } is gone, so nothing was written
ctxloom-next-change-more-than-one = this would change more than one thing ({ $paths }), which no command of ctxloom-next does; nothing was written
ctxloom-next-change-failed = { $path } could not be written: { $why }; nothing is half written, and what was cut short is made good at the next use
ctxloom-next-change-no-library = { $folder } has no library to change
ctxloom-next-change-refused = { $why }
