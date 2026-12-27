# Messages for the crate's errors. Each id is an error's code, which begins with
# the crate's name; the variables are its args.

seat-host-no-data-dir = ctxloom's data directory is not known: neither a setting nor CTXLOOM_DATA_DIR names it, and there is no HOME
seat-host-relative-data-dir = the data directory { $path } is not an absolute path
seat-host-bad-name = { $name } cannot name a folder: a name is made of letters, digits, - and _, and does not start with -
seat-host-outside = { $path } is not inside the folder it was to be made in
seat-host-files = could not read or write { $path }: { $ext_err_txt }
seat-host-prepare = the program's adapter could not prepare the seat home: { $why }
seat-host-spawn = could not start { $program }: { $ext_err_txt }
