# Messages for the crate's errors. Each id is an error's code, which begins with
# the crate's name; the variables are its args.

seat-ports-start-failed = the agent could not be started: { $why }
seat-ports-not-taken = the message did not reach the agent and can be offered again: { $why }
seat-ports-record-failed = what the agent did could not be put on record: { $why }
seat-ports-door-failed = the door could not answer now: { $why }
seat-ports-lock-taken = another runner holds the seat { $seat }
seat-ports-lock-unreadable = the lock of the seat { $seat } could not be examined: { $ext_err_txt }
seat-ports-cannot-end = the agent process { $pid } could not be ended: { $ext_err_txt }
