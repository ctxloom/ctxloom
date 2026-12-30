# Messages for the crate's errors. Each id is an error's code, which begins with
# the crate's name; the variables are its args.

runner-door-cannot-mint = the runners' door's certificate could not be made: { $ext_err_txt }
runner-door-cannot-serve = the runners' door could not be opened on loopback: { $ext_err_txt }
runner-door-cannot-stop = the runners' door did not stop cleanly: { $ext_err_txt }
runner-door-cannot-make-key = the key of a run could not be made: { $ext_err_txt }
runner-door-cannot-write-record = the record of a run's door could not be written to { $path }: { $ext_err_txt }
runner-door-unknown-projector = the daemon has no projector named "{ $name }"
