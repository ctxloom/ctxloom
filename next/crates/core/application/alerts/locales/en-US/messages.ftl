# What angzarr's report callback tells that a person is to hear of, one line each. The variables are an alert's args: the handler,
# the stream (its domain and root) and the code of what failed; never the contents of a message.

alerts-held = { $handler } had to wait with an event of { $stream } because what it needs was away ({ $code }); its quick tries are spent and it is tried again with longer pauses, nothing is lost
alerts-set-aside = { $handler } set aside an event of { $stream } as a dead letter ({ $code }); it is put back when the handler can go on
alerts-suspended = { $handler } is suspended: it failed for good on too many streams and is handed nothing until it is resumed
alerts-behind = { $handler } is behind on { $stream } after the catch-up at the start ({ $outcome }); what it has not handled waits there
alerts-catch-up-failed = { $handler } could not be caught up at the start ({ $code }); what it has not handled waits
