# Messages for the crate's notices. Each id is a notice's code, which begins
# with the crate's name; the variables are its args.

engine-opencode-no-model = opencode will choose its own model for agent { $agent }: agents.{ $agent }.engine.opencode.model is not set, and opencode's own choice may not support tool use
engine-opencode-no-model-fix = ctxloom agent edit { $agent } --engine opencode --model <provider/model>

engine-opencode-value-unreadable = server { $server } is not started: it reads { $variable }, whose value holds { $why ->
    [quote] a double quote
    [backslash] a backslash
   *[newline] a newline
}, and opencode pastes the value as text into its JSON config, which then cannot be read
engine-opencode-value-unreadable-fix = remove the { $why ->
    [quote] double quote
    [backslash] backslash
   *[newline] newline
} from the value of { $variable }, or give the server another variable to read

engine-opencode-feed-unreachable = a message for the opencode session was not delivered: its terminal's server at { $url } did not answer ({ $detail })
engine-opencode-feed-unreachable-fix = check that the opencode terminal is still open; the message is posted again when it is fed again
engine-opencode-feed-refused = a message for the opencode session was not delivered: its terminal's server refused { $url } with status { $status }
engine-opencode-feed-refused-fix = a 401 means the terminal's password is not the one ctxloom launched it with: restart the session
engine-opencode-feed-unreadable = a message for the opencode session was not delivered: { $url } answered something that is not understood ({ $detail })
engine-opencode-feed-unreadable-fix = restart the session if messages keep failing; the terminal's server is not the opencode one ctxloom launched
engine-opencode-feed-not-ready = a message for the opencode session was not delivered: its terminal has not yet said where it serves ({ $path } is not written)
engine-opencode-feed-not-ready-fix = the message is posted when it is fed again, once the terminal has finished starting
engine-opencode-feed-foreign = a message for the opencode session was not delivered: its terminal named { $url }, which is not on this machine, and nothing is sent there
engine-opencode-feed-foreign-fix = restart the session
engine-opencode-feed-unconfirmed = a message for the opencode session was sent and its delivery is not confirmed ({ $url }: { $detail }); it is not sent again
engine-opencode-feed-unconfirmed-fix = look in the session for the message, and send it again yourself if it is not there

engine-opencode-version-mismatch = the opencode binary is version { $found }, and ctxloom's opencode plugins are written against { $pinned }: they may not load or behave as intended
engine-opencode-version-mismatch-fix = install opencode { $pinned }, or carry on and report anything that misbehaves

engine-opencode-version-unreadable = the opencode binary's version could not be read, so it is not known to be the { $pinned } ctxloom's opencode plugins are written against ({ $why })
engine-opencode-version-unreadable-fix = check that `opencode --version` runs and prints a version; the session launches regardless
