# Messages for the crate's errors. Each id is an error's code, which begins with
# the crate's name; the variables are its args.

ctxloom-store-sqlite-project-dir-unmade = could not make the project's directory { $path }: { $ext_err_txt }
ctxloom-store-sqlite-export-no-store = there is no store at { $path } to export
ctxloom-store-sqlite-export-held = the store at { $path } is open to another process ({ $holders }); stop the daemon and export again
ctxloom-store-sqlite-export-target-exists = { $path } is there already; the export is never written over a file
ctxloom-store-sqlite-export-copy-failed = could not copy the store to { $path } to export it from: { $ext_err_txt }
ctxloom-store-sqlite-export-write-failed = could not write the export to { $path }: { $ext_err_txt }
ctxloom-store-sqlite-export-previous-generation = the store at { $path } was written by the previous generation of ctxloom (migration level { $level }), which this build cannot open: export it with the previous ctxloom build (`ctxloom store export`), then start this one
ctxloom-store-sqlite-previous-generation = the store at { $path } was written by the previous generation of ctxloom (migration level { $level }) and nothing here carries it: start the daemon, which carries it from its export
ctxloom-store-sqlite-carry-no-export = the store at { $path } is of the previous generation (migration level { $level }) and has no export beside it: run `ctxloom store export` with the previous ctxloom build first, then start this one
ctxloom-store-sqlite-carry-held = the store at { $path } is open to another process ({ $holders }), or another carry is on: it is carried only at rest
ctxloom-store-sqlite-carry-files-failed = the carry could not work on { $path }: { $ext_err_txt }
ctxloom-store-sqlite-carry-export-unreadable = line { $line } of the previous generation's export is no JSON: { $ext_err_txt }
ctxloom-store-sqlite-carry-rewrite-refused = line { $line } of the previous generation's export could not be carried ({ $cause }): { $detail }
ctxloom-store-sqlite-carry-unverified = the carried store is not what the export held: { $detail }
ctxloom-store-sqlite-carry-name-taken = { $path } is there already; the carry never writes over a file, and the old store is as it was
ctxloom-store-sqlite-carry-failed = the previous generation's store could not be carried: { $detail }
