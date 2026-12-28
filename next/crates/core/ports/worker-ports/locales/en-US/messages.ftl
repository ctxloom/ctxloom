# Messages for the crate's errors. Each id is an error's code, which begins with
# the crate's name; the variables are its args.

worker-ports-start-failed = the agent could not be started: { $why }
worker-ports-not-taken = the message did not reach the agent and can be offered again: { $why }
worker-ports-maybe-given = the message may have reached the agent, and it must not be given again as new: { $why }
worker-ports-record-failed = what the agent did could not be put on record: { $why }
worker-ports-door-failed = the door could not answer now: { $why }
worker-ports-lock-taken = another runner holds the worker { $worker }
worker-ports-lock-unreadable = the lock of the worker { $worker } could not be examined: { $ext_err_txt }
worker-ports-cannot-end = the agent process { $pid } could not be ended: { $ext_err_txt }
worker-ports-cannot-identify = the process { $pid } could not be identified by its start: { $ext_err_txt }
worker-ports-record-unreadable = the kept record of a run could not be read: { $why }
worker-ports-model-usage-limit = the model's usage limit is reached
worker-ports-model-no-login = the model's program has no login: none was handed on by name
worker-ports-model-failed = the model could not be asked: { $why }
