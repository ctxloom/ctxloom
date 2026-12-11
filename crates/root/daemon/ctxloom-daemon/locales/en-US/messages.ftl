# Messages for the daemon's own errors. Each id is a code, which begins with the
# crate's name; the variables are its args. An id ending -fix is the remedy of the one before.

ctxloom-daemon-project-move-live = project { $project } was not moved to its one id: a session of it is live (its lock { $lock } is held); it is moved at a daemon start when none is
ctxloom-daemon-project-move-live-fix = end the project's sessions, then restart the daemon (ctxloom daemon stop, then any ctxloom command)
ctxloom-daemon-project-move-rename = project { $project } was not moved to its one id: taskloom's rename refused or failed ({ $cause }); it is tried again at the next daemon start
ctxloom-daemon-project-move-io = moving a project's directories to its one id stopped at { $path }: { $detail }; it is tried again at the next daemon start
ctxloom-daemon-project-move-repair = the checkout { $checkout } was moved but git could not reconnect it with its repository: { $detail }
ctxloom-daemon-project-move-repair-fix = run `git worktree repair` in { $checkout }
ctxloom-daemon-project-move-own-home = a test build refused to move projects in the account's own ctxloom home { $home }
ctxloom-daemon-store-export-not-absolute = the export's directory { $path } is not an absolute path: it would be the daemon's directory's, not yours
ctxloom-daemon-store-export-not-absolute-fix = name the directory by its absolute path, or name none for the place beside the store
ctxloom-daemon-store-export-exists = something is at { $path } already: an export writes only a new directory, never into or over one
ctxloom-daemon-store-export-exists-fix = name a directory that does not exist yet, or move the one at { $path } away
ctxloom-daemon-store-export-fold = the store's { $domain } streams could not be folded for the export's digest: { $detail }
ctxloom-daemon-store-export-moved = the stream { $stream } was written while the store was exported (exported at { $exported } events, folded at { $digested }); nothing was left behind
ctxloom-daemon-store-export-moved-fix = export again once nothing is running (end the sessions the daemon hosts first)
ctxloom-daemon-store-export-undigested = the stream { $stream } is in the export or its digest but not in both, so the import could not check how it folds; nothing was left behind
ctxloom-daemon-store-export-io = the export could not write { $path }: { $detail }; nothing was left behind
