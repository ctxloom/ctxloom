# `ctxloom daemon stop`. DRAFT wording, the owner's to approve.
ctxloom-wiring-daemon-bad-duration = { $value } is not a time to drain within: { $ext_err_txt }
ctxloom-wiring-daemon-bad-duration-fix = give a duration such as 15m, 1h30m or 90s, or `now` to drain at once
ctxloom-wiring-daemon-stalled = a ctxloom daemon (pid { $pid }) holds the store at { $endpoint } but does not answer its health check, so it cannot be asked to stop
ctxloom-wiring-daemon-stalled-fix = stop it with `kill -TERM { $pid }`, then run `ctxloom daemon stop` again

ctxloom-wiring-root-overridden = the working directory is in another repository than CTXLOOM_ROOT ({ $ctxloom_root }); using { $cwd_repository }

# The supervisor's broker, a pinned nats-server beside the ctxloom executable.
ctxloom-wiring-broker-missing = the broker's nats-server is not installed at { $path }
ctxloom-wiring-broker-missing-fix = run `just install`, which places the pinned nats-server beside ctxloom, or set `daemon.broker: off`
ctxloom-wiring-broker-version = the nats-server at { $path } is { $found }, and this build is pinned to { $expected }
ctxloom-wiring-broker-version-fix = run `just install`, which places the pinned nats-server beside ctxloom, or set `daemon.broker: off`
ctxloom-wiring-broker-altered = the nats-server at { $path } has SHA-256 { $found }, and the pinned file's is { $expected }
ctxloom-wiring-broker-altered-fix = run `just install`, which places the pinned nats-server beside ctxloom, or set `daemon.broker: off`
ctxloom-wiring-broker-unready = the broker did not answer JetStream within { $seconds } seconds
ctxloom-wiring-broker-unready-fix = read broker.log in the daemon directory for why it did not come up
ctxloom-wiring-broker-gave-up = the supervisor stopped restarting the broker: { $why }
ctxloom-wiring-broker-gave-up-fix = the daemon serves without a live broker; read broker.log in the daemon directory, then `ctxloom daemon stop` and start it again
