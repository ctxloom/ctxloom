# Messages for the crate's notices. Each id is a notice's code, which begins
# with the crate's name; the variables are its args.

engine-opencode-no-model = opencode will choose its own model for agent { $agent }: agents.{ $agent }.engine.opencode.model is not set, and opencode's own choice may not support tool use
engine-opencode-no-model-fix = ctxloom agent edit { $agent } --engine opencode --model <provider/model>

engine-opencode-feed-unreachable = a message for the opencode session was not delivered: its terminal's server at { $url } did not answer ({ $detail })
engine-opencode-feed-unreachable-fix = check that the opencode terminal is still open; the message is posted again when it is fed again
engine-opencode-feed-refused = a message for the opencode session was not delivered: its terminal's server refused { $url } with status { $status }
engine-opencode-feed-refused-fix = a 401 means the terminal's password is not the one ctxloom launched it with: restart the session
engine-opencode-feed-unreadable = a message for the opencode session was not delivered: { $url } answered something that is not understood ({ $detail })
engine-opencode-feed-unreadable-fix = restart the session if messages keep failing; the terminal's server is not the opencode one ctxloom launched
