# Messages for the crate's errors. Each id is a code, which begins with the
# crate's name; the variables are its args.

container-ports-not-started = { $runtime } could not be started: { $ext_err_txt }
container-ports-unexpected = { $runtime } answered something that was not expected: { $what }
container-ports-refused = { $runtime } refused to { $asked }: { $last }
container-ports-timed-out = { $runtime } did not { $asked } in time, and was ended
container-ports-files = the file { $path } could not be written or read: { $ext_err_txt }
container-ports-machine = could not { $what }: { $ext_err_txt }
