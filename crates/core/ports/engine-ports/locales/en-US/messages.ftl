# Messages for the crate's errors. Each id is an error's code, which begins with
# `run-ports-`, the crate these errors were first written in (see lib.rs); the
# variables are its args. An id ending in -fix is the remedy of the error whose
# code it follows.

run-ports-engine-not-yet = the { $engine } engine has not built { $operation } yet
run-ports-engine-unknown-effort = the { $engine } engine takes no effort level "{ $level }"; it takes: { $known }
run-ports-engine-bad-permissions = the permissions document handed to the { $engine } engine is not JSON ({ $ext_err_txt }); nothing was launched
run-ports-engine-cannot-carry = the { $engine } engine cannot carry what the session's profiles offer: { $ext_err_txt }; nothing was launched
run-ports-engine-no-host-home = the { $engine } engine is set to use the host's own home (session_home: host), but this environment names no HOME
run-ports-engine-no-host-home-fix = set HOME, or give the engine a session home of its own (engines.{ $engine }.session_home: session)
run-ports-bearer-malformed = a bearer is a run id, a dot and 64 hexadecimal characters, not { $length } characters
run-ports-endpoint-malformed = the listener endpoint { $endpoint } is not https://<host>:<port>
run-ports-endpoint-malformed-fix = give the endpoint as https://<host>:<port>
run-ports-endpoint-scheme = the listener endpoint scheme { $scheme } is not https
run-ports-endpoint-plaintext = the listener endpoint { $endpoint } is plaintext http, and the callback is TLS only
run-ports-endpoint-plaintext-fix = give the endpoint as https://<host>:<port>; ctxloom never falls back to http
run-ports-endpoint-port-zero = the listener endpoint { $endpoint } has port 0, which asks to bind a port and is not a place to dial
run-ports-endpoint-port-zero-fix = give the port the listener is bound to
run-ports-cert-missing = the listener certificate is not in the environment
run-ports-cert-missing-fix = run the hook under ctxloom's own run, which sets CTXLOOM_TLS_CERT; ctxloom never falls back to plaintext or to the system's roots
run-ports-cert-malformed = the listener certificate ({ $length } characters) is not base64 of a DER certificate
run-ports-cert-malformed-fix = restore CTXLOOM_TLS_CERT as the run set it; ctxloom never falls back to plaintext or to the system's roots
run-ports-child-not-started = could not start the child's engine { $program }: { $ext_err_txt }
run-ports-child-not-started-fix = check that { $program } is installed and on the PATH ctxloom runs it with (or set engines.<engine>.command)
run-ports-child-session-mismatch = the child's engine named the session { $named } where ctxloom set or resumed { $expected }: the run is failed, and the session is never rebound to another id
run-ports-child-session-mismatch-fix = this is a bug in the engine's adapter or in the engine's version; report it with the run's id
run-ports-command-too-long = the engine's command is too long to start on { $os }: its { $measure } is { $length } where at most { $limit } fit, and the session's opening prompt is the one long part of it
run-ports-command-too-long-fix = start the session without the prompt and paste it in once it is open, or use `ctxloom run --one-shot`, which reads the prompt from stdin
run-ports-program-not-found = the engine was not started: { $program } was not found, looked for as { $names } in each directory of the engine's PATH ({ $dirs })
run-ports-program-not-found-fix = install { $program }, or put the directory that holds it on PATH, then run again
run-ports-program-not-found-no-path = the engine was not started: { $program } was not found, as the engine's PATH names no directory to look for { $names } in
run-ports-program-not-found-no-path-fix = set PATH to the directories your programs are in, then run again
run-ports-batch-arguments = { $program } is a batch file, which cannot be handed an argument holding a line break or a NUL (cmd.exe would end the command there), and the session's opening prompt holds one
run-ports-batch-arguments-fix = install claude's native build (claude.exe; `irm https://claude.ai/install.ps1 | iex` in PowerShell), or start the session without the opening prompt and paste it in once it is open
run-ports-process-io = could not ask about or end the process: { $error }
run-ports-cannot-tell-running = the program's file { $path } could not be read, so it cannot be told whether an agent of this worker still runs: { $ext_err_txt }
run-ports-not-given-no-such-moment = the { $engine } engine does not carry the { $kind } { $item }: it has no { $moment } moment
run-ports-not-given-no-such-tool = the { $engine } engine does not carry the { $kind } { $item }: it has no tool of the class { $tool } to narrow it to
run-ports-not-given-server-empty = the { $engine } engine does not carry the { $kind } { $item }: it names neither a command to start nor a URL to reach
run-ports-not-given-replaced-by-own = the { $engine } engine does not carry the { $kind } { $item }: the { $name } server of ctxloom's own takes its place
run-ports-guard-not-carried = the { $engine } engine cannot carry the hook { $hook }, which can forbid something, so the role { $role } does not start with it; to start it without that hook, name the role in the setting { $setting }
run-ports-no-project-switch = the { $engine } engine has no switch that leaves a project's own settings out, and the project is not trusted, so it is not started there; see what the project would run, and say yes, with `project trust`
run-ports-model-usage-limit = the model's usage limit is reached
run-ports-model-no-login = the model's program has no login: none was handed on by name
run-ports-model-failed = the model could not be asked: { $why }
