# Messages for the crate's errors. Each id is an error's code, which begins with
# the crate's name; the variables are its args.

runs-already-enqueued = this run was already enqueued
runs-no-run = there is no such run
runs-stopped-before-enqueue = this run was stopped before it was enqueued
runs-not-the-open-incarnation = incarnation { $incarnation } of this session is not the one it has open ({ $open }), so no run is enqueued for it
runs-ended = this run has ended
runs-fact-on-no-run = { $fact } names a run that was never enqueued, which no host of an engine can have started: a bug
runs-not-its-stream = this stream is not the run's own
runs-ask-unknown = this run holds no ask { $request_id }; nothing was answered.
runs-ask-settled = ask { $request_id } is already { $how }; nothing was answered.
runs-ask-option-not-offered = ask { $request_id } offers { $offered }, not { $option }; nothing was answered.
runs-ask-option-not-offered-fix = Answer with one of { $offered }.
runs-ask-message-not-relayed = ask { $request_id } is { $engine }'s, and its answer cannot carry a message; nothing was answered.
runs-ask-message-not-relayed-fix = Answer again without the message.
runs-needs-relaunch = this run's runner is in a container whose mounts were fixed at its launch, so it cannot be granted a write to { $tree }; nothing was asked.
runs-needs-relaunch-fix = Start a new run that is launched with the grant.
runs-grant-malformed = a grant ask must name a tree, an access and plain relative paths, and a write its operations: { $why }; nothing was asked.
runs-no-credential = a child agent run of { $engine } needs a credential in the environment (any one of: { $variables }), and none is set
runs-no-credential-fix = run `claude setup-token` (it needs a Pro, Max, Team or Enterprise plan and makes a one-year token), then export CLAUDE_CODE_OAUTH_TOKEN with it, or store it in your secret manager
runs-file-only-credential = a child agent run of { $engine } needs a credential in the environment (any one of: { $variables }), and engines.{ $engine }.auth names only a file, which serves the primary interactive session alone
runs-file-only-credential-fix = name one of those variables in engines.{ $engine }.auth.<type>.env and export it (for claude-code, `claude setup-token` makes CLAUDE_CODE_OAUTH_TOKEN); the file keeps serving the primary session
runs-no-prompt = nothing to run: give a prompt as arguments, with --command <name>, or on standard input
runs-no-prompt-fix = ask the model something, e.g. ctxloom run --one-shot "what does this project expect of me?"
runs-unknown-engine = no engine named { $name } can be driven here; this build drives: { $known }
runs-unknown-engine-fix = name one of them with --engine, or leave --engine off for the default agent's
runs-launch-refused = the run was not started: { $count } of its checks failed
runs-untrusted-project-settings = This project's own config sets { $paths }, which reach past the project, and you have not trusted it, so nothing was launched.
runs-untrusted-project-settings-fix = Look at what trusting the project allows with `ctxloom project trust`, then say yes (off a terminal, `ctxloom project trust --yes`); or take those settings out of the project's config.
# DRAFT (owner ruling 2026-11-21): a fatal finding of a launch's plan, said as
# the library said it, its remedy the fix line.
runs-fatal-finding = { $text }
runs-fatal-finding-fix = { $remedy }
runs-fatal-finding-said = { $text }
