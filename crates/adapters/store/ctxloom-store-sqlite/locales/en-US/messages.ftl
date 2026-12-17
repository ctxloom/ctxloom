# Messages for the crate's errors. Each id is an error's code, which begins with
# the crate's name; the variables are its args.

ctxloom-store-sqlite-project-dir-unmade = could not make the project's directory { $path }: { $ext_err_txt }
ctxloom-store-sqlite-export-no-store = there is no store at { $path } to export
ctxloom-store-sqlite-export-held = the store at { $path } is open to another process ({ $holders }); stop the daemon and export again
ctxloom-store-sqlite-export-target-exists = { $path } is there already; the export is never written over a file
ctxloom-store-sqlite-export-copy-failed = could not copy the store to { $path } to export it from: { $ext_err_txt }
ctxloom-store-sqlite-export-write-failed = could not write the export to { $path }: { $ext_err_txt }
ctxloom-store-sqlite-export-previous-generation = the store at { $path } was written by the previous generation of ctxloom (migration level { $level }), which this build cannot open: export it with the previous ctxloom build (`ctxloom store export`)
ctxloom-store-sqlite-previous-generation = the store at { $path } was written by the previous generation of ctxloom (migration level { $level }) which this build cannot open: use the previous ctxloom build
ctxloom-store-sqlite-files-failed = could not work on { $path } to judge the store: { $ext_err_txt }
