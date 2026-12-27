# Messages for the crate's errors. Each id is an error's code, which begins with
# the crate's name; the variables are its args.

run-ports-records-bad-path = { $rel } is not a path inside a session's directory
run-ports-records-io = could not use { $rel } of session { $harp }: { $ext_err_txt }

run-ports-hold-io = could not use the hold { $path }: { $ext_err_txt }
run-ports-hold-restrict = could not make the hold { $path } its owner's alone: { $ext_err_txt }
run-ports-hold-lock = could not take the hold's lock { $path }: { $ext_err_txt }
run-ports-hold-format = the hold { $path } is in a format this ctxloom cannot read; it is left as it is
run-ports-hold-format-fix = run a ctxloom at least as new as the one that wrote it
run-ports-sealing-no-key = the project { $project } has no usable seal key ({ $file }), so its secrets cannot be sealed or opened
run-ports-sealing-no-key-fix = make the keys directory of the ctxloom home readable and writable by you, then run the command again
run-ports-sealing-bad-key = the stored seal key { $file } of the project { $project } is not a key: it must be 64 hexadecimal digits
run-ports-sealing-unknown-key = a value of the project { $project } was sealed to the key { $key_id }, which is not the project's stored seal key
run-ports-sealing-unknown-key-fix = the value cannot be opened with this project's key: set it again
run-ports-sealing-unregistered = the project { $project } is not registered, so it has no seal key
run-ports-sealing-unregistered-fix = register the project by running `ctxloom init` in it, then run the command again
run-ports-sealing-key-file-exists = { $file } already exists, so the key was not written
run-ports-sealing-key-file-exists-fix = name a file that does not exist yet
run-ports-sealing-key-conflict = the project { $project } already has a different seal key, so the key was not installed
run-ports-sealing-key-conflict-fix = a project has one key: keep the one it has, or export that one and import it where it is wanted
run-ports-sealing-key-file = the key file { $file } could not be used: { $ext_err_txt }
run-ports-sealing-seal = could not seal { $field }: { $ext_err_txt }
run-ports-sealing-open = could not open the sealed { $field }: { $ext_err_txt }
