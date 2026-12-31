# Messages for the crate's errors. Each id is an error's code, which begins with
# the crate's name; the variables are its args.

worker-host-no-data-dir = ctxloom's data directory is not known: neither a setting nor CTXLOOM_NEXT_DATA_DIR names it, and there is no HOME
worker-host-relative-data-dir = the data directory { $path } is not an absolute path
worker-host-bad-name = { $name } cannot name a folder: a name is made of letters, digits, - and _, and does not start with -
worker-host-outside = { $path } is not inside the folder it was to be made in
worker-host-files = could not read or write { $path }: { $ext_err_txt }
worker-host-prepare = the program's adapter could not prepare the worker home: { $why }
worker-host-spawn = could not start { $program }: { $ext_err_txt }
