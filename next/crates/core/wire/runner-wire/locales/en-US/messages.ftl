# Messages for the crate's errors. Each id is an error's code, which begins with
# the crate's name; the variables are its args.

runner-wire-refused-protocol-unequal = the runner speaks version { $runner } of the protocol and the daemon version { $daemon }
runner-wire-refused-no-such-worker = no worker is named { $worker }
runner-wire-refused-not-your-child = the worker { $worker } is not a child of yours, and only your own children can be stopped or closed
runner-wire-refused-no-such-role = no role is named { $role }
runner-wire-refused-no-container = the role { $role } needs a container, and none can be had
runner-wire-refused-prompts-off = the role { $role } has the program's own prompts off, and the setting that allows that on this machine, allow_prompts_off_on_host, is off
runner-wire-refused-no-orchestrator = the worker { $worker } is not known as an orchestrator
runner-wire-refused-no-worktree = the worktree of the worker { $worker } could not be made
runner-wire-refused-worker-closed = the worker { $worker } is closed
runner-wire-refused-has-open-children = the worker { $worker } has children that are not closed: { $children }. Nothing was closed
runner-wire-refused-unavailable = the daemon could not do it now: { $why }
runner-wire-refused-too-large = the { $what } is { $size } bytes, and at most { $limit } can be sent
runner-wire-refused-id-used = you used the id { $id } before, for other words, and nothing was sent; the same words under the same id are the same message
runner-wire-refused-unknown = the daemon refused with { $name }, which this version does not know

runner-wire-advice-try-later = try again in a moment
runner-wire-advice-own-children-only = name one of your own children (the list of workers shows whose each is)
runner-wire-advice-name-another-worker = name a worker that is listed and not closed
runner-wire-advice-name-another-role = name another role, or have the role changed
runner-wire-advice-same-version = start the runner and the daemon from the same installed version
runner-wire-advice-put-in-a-file = write the text to a file and send the file's path, so that whoever reads it opens the file
runner-wire-advice-new-id = send the other words under an id of their own, or repeat the first words as they were
runner-wire-advice-close-with-children = close the children first, or ask for the close with with_children set to true, which closes them all, the deepest first
runner-wire-advice-nothing-to-do = nothing; tell the person

runner-wire-daemon-away = nobody answers: the daemon is away
runner-wire-no-answer = no answer came within { $seconds } seconds
runner-wire-too-large = the request is { $size } bytes, and the bus takes { $limit } at most
runner-wire-garbled = the answer cannot be read: { $why }
runner-wire-connection = the bus could not take the request: { $why }
