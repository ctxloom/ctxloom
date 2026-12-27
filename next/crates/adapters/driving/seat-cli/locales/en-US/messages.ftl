# Messages for the crate's errors. Each id is an error's code, which begins with
# the crate's name; the variables are its args. A refusal says what to do.

seat-cli-needs-terminal = "ctxloom { $command }" needs a terminal, because the agent talks to you there, and this is none. Run it in a terminal. To start an agent without one, have an agent launch it as a child.
seat-cli-seat-in-use = { $seat } is in use since { $since }, started in a terminal. Write to it with "ctxloom seat send", or stop it first with "ctxloom seat stop { $seat }".
seat-cli-seat-in-use-by-orchestrator = { $seat } is in use since { $since }, as a child of { $orchestrator }. Write to it with "ctxloom seat send", or stop it first with "ctxloom seat stop { $seat }".
seat-cli-no-such-seat = there is no seat { $seat }. See the seats there are with "ctxloom seat list".
seat-cli-no-such-role = there is no role { $role }; the roles are { $roles }. The first word of "ctxloom run" is the role now, and no longer the prompt: write the role first, and the prompt to the agent in its terminal.
seat-cli-no-roles = there is no role { $role }, and there are no roles yet. The first word of "ctxloom run" is the role now, and no longer the prompt: write a role file first.
seat-cli-no-container = the role { $role } runs in a container, and containers are not available yet. Give it a role that runs on the host.
seat-cli-prompts-off = the role { $role } has its permission prompts off, and that is not allowed outside a container. Set allow_prompts_off_on_host in config.json to allow it, or use a role that asks.
seat-cli-mode-not-supported = the role { $role } has the permission mode { $mode }, which is not supported on the host yet. Use a role whose mode asks (default, acceptEdits or plan).
seat-cli-no-such-entry = there is no entry { $entry } in the inbox. See what is there with "ctxloom inbox list".
seat-cli-entry-ended = the entry { $entry } ended at { $since }: { $how }. Nothing more is to be done with it.
seat-cli-not-an-option = the answers to { $entry } are: { $options }. Write one of them as it is; "ctxloom inbox show { $entry }" has them.
seat-cli-wrong-kind = "{ $entry }" is not an entry that this command fits. The commands fit { $kinds }.
seat-cli-role-invalid = the role { $role } cannot be read: the file { $file } has a fault at { $key } ({ $problem }); it may be { $allowed }. Mend the file and try again.
seat-cli-not-running = { $seat } has no run to stop. Start it again with "ctxloom seat resume { $seat }" or write to it with "ctxloom seat send".
seat-cli-not-clearable = { $seat } is a seat that you type into: clear it by typing the clear of its program in its terminal. ctxloom clears the seats of agents.
seat-cli-is-closed = { $seat } was closed and is gone for good: it is not started, written to, stopped or closed again. Start a new seat with "ctxloom run".
seat-cli-too-large = the { $what } is { $size } bytes, and at most { $limit } can be sent. Nothing was sent. Write the text to a file and send the file's path instead, so that whoever reads it opens the file.
seat-cli-id-used = you used the id { $id } before, for other words, so nothing was sent. The same words under the same id are the same message; send these words under an id of their own.
seat-cli-config-invalid = the settings cannot be read: the file { $file } has a fault at { $key } ({ $problem }); it may be { $allowed }. Mend the file and try again.
seat-cli-ambiguous-seat = { $given } begins more than one seat: { $matches }. Write more of the name.
seat-cli-ambiguous-entry = { $given } begins more than one entry: { $matches }. Write more of the name.
seat-cli-stop-not-over = { $seat } was asked to stop, and the time for that passed with it not stopped. It is stopping still: look again with "ctxloom seat show { $seat }".
seat-cli-answer-late = your answer to { $entry } was recorded, but the ask had ended by then (declined because nobody had answered in time, or closed with its turn), so it came too late. The agent asks again if it still needs it.
seat-cli-no-text = "ctxloom seat send" has no text to send. Write the text after the way, or give it on standard input.
seat-cli-stdin-unreadable = standard input could not be read: { $ext_err_txt }
seat-cli-unknown-refusal = the daemon refused for a reason this program does not know ({ $reason }). It may be newer than this program: install the same version of both.
seat-cli-runner-failed = the agent of { $seat } could not be run on this terminal: { $ext_err_txt }. The seat is open; "ctxloom seat resume { $seat }" tries again.
seat-cli-daemon-gone = the daemon could not be reached after { $attempts } tries: { $ext_err_txt }. See "ctxloom daemon status".
seat-cli-key-refused = the daemon refused the key in its record. Its record is not the one of the daemon that serves: "ctxloom daemon stop" and run the command again.
seat-cli-call-failed = the daemon answered with a failure ({ $status }): { $ext_err_txt }
seat-cli-empty-answer = the daemon's answer to { $call } held nothing. It may be newer than this program.
