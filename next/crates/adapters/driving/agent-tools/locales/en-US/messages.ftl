# Messages for the crate's errors. Each id is an error's code, which begins with
# the crate's name; the variables are its args.

agent-tools-no-door = this program was started with no door to its runner: { $variable } is not set
agent-tools-door-unreadable = the record of the door at { $path } could not be read: { $ext_err_txt }
agent-tools-door-malformed = the record of the door at { $path } is not one this program reads
agent-tools-runner-gone = the runner could not be reached after { $attempts } tries: { $ext_err_txt }
agent-tools-key-refused = the runner refused this run's key
agent-tools-call-failed = the runner answered with a failure ({ $status }): { $ext_err_txt }
agent-tools-empty-answer = the runner's answer to { $call } held nothing
agent-tools-unknown-tool = { $tool } is not a tool of ctxloom
agent-tools-argument-missing = { $tool } needs the argument { $argument }
agent-tools-unknown-argument = { $tool } has no argument { $argument }
agent-tools-argument-type = the argument { $argument } of { $tool } must be { $expected }
agent-tools-way-invalid = { $given } is not a way to send a message; it is wake, steer, urgent or interrupt
agent-tools-refused = { $why } { $what_to_do }
agent-tools-mcp-failed = the tools could not be served: { $ext_err_txt }
