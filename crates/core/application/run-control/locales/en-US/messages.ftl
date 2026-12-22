# Messages for the crate's errors. Each id is an error's code, which begins with
# the crate's name; the variables are its args.

run-control-session = the session could not be made: { $reason }
run-control-lock = the lock of the run or of its session could not be taken: { $reason }
run-control-not-started = the engine was not started: { $detail }
run-control-empty-answer = the engine answered nothing
run-control-stopped = the run was stopped by { $signal }: its engine was stopped and the run's end recorded
run-control-engine-killed = the run's engine was killed by signal { $signal }
run-control-undiagnosed = the run failed (status { $status }); { $cause ->
    [stopped] it was stopped
    [runner-loss] the process that hosted it was lost
    [launch-failed] its launch failed
    [idle-reaped] it was idle too long and was closed
    [drained] the daemon was stopping and it was asked to end
    [drain-interrupted] the daemon stopped before it ended
    [launch-orphaned] its launcher died before it started the engine
   *[none] ctxloom has no further explanation
}
