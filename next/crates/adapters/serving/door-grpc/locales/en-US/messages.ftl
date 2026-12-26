# Messages for the crate's errors. Each id is an error's code, which begins with
# the crate's name; the variables are its args.

door-grpc-cannot-mint = the door's certificate could not be made: { $ext_err_txt }
door-grpc-cannot-serve = the door could not be opened on loopback: { $ext_err_txt }
door-grpc-cannot-stop = the door did not stop cleanly: { $ext_err_txt }
door-grpc-cannot-write-record = the door's record could not be written to { $path }: { $ext_err_txt }
door-grpc-missing-call-id = the call has no call id; the client makes one for each call and keeps it while it repeats
door-grpc-missing-field = the call has no { $field }
door-grpc-unknown-way = { $value } is not a way to send a message
