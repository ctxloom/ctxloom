# `ctxloom daemon stop`. DRAFT wording, the owner's to approve.
ctxloom-wiring-daemon-bad-duration = { $value } is not a time to drain within: { $ext_err_txt }
ctxloom-wiring-daemon-bad-duration-fix = give a duration such as 15m, 1h30m or 90s, or `now` to drain at once
ctxloom-wiring-daemon-stalled = a ctxloom daemon (pid { $pid }) holds the store at { $endpoint } but does not answer its health check, so it cannot be asked to stop
ctxloom-wiring-daemon-stalled-fix = stop it with `kill -TERM { $pid }`, then run `ctxloom daemon stop` again

ctxloom-wiring-root-overridden = the working directory is in another repository than CTXLOOM_ROOT ({ $ctxloom_root }); using { $cwd_repository }
