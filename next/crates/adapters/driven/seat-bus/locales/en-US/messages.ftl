# Messages for the crate's errors. Each id is an error's code, which begins with
# the crate's name; the variables are its args.

seat-bus-binary-missing = nats-server is not at { $path }. ctxloom starts the bus from the program placed beside it: install ctxloom again to put it back. The daemon goes on trying.
seat-bus-binary-unusable = nats-server at { $path } cannot be run: { $ext_err_txt }. Replace it with the one that comes with ctxloom's install. The daemon goes on trying.
seat-bus-binary-version = nats-server at { $path } says { $found }, and ctxloom is made for { $expected }. Replace it with the one that comes with ctxloom's install: install ctxloom again to put it back. The daemon goes on trying.
seat-bus-binary-altered = nats-server at { $path } is not the file that ctxloom ships (its SHA-256 is { $found }, the shipped file's is { $expected }). Replace it with the one that comes with ctxloom's install: install ctxloom again to put it back. The daemon goes on trying.
seat-bus-key-exposed = the bus key at { $path } can be read by others (mode { $mode }); it is not used. Remove the file and the bus makes a new one when it next starts.
seat-bus-key-unusable = the bus key at { $path } cannot be used: { $ext_err_txt }
seat-bus-files = the bus's files could not be prepared: { $what }: { $ext_err_txt }
