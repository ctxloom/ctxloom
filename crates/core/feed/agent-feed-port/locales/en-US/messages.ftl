# Messages for the crate's errors. Each id is an error's code, which begins with
# the crate's name; the variables are its args.

agent-feed-port-closed = the child has ended, or its engine has exited: it takes no more messages
agent-feed-port-delivery-unsupported = the child's engine cannot take a message delivered as { $delivery }
agent-feed-port-delivery-unsupported-fix = send it as one of the deliveries its engine takes
agent-feed-port-io = could not reach the child's engine: { $ext_err_txt }
agent-feed-port-runner-detached = the runner of run { $run } is not attached to this daemon: nothing was sent to its child
agent-feed-port-runner-backlogged = the runner of run { $run } has not read what it was sent: nothing more was sent to its child
