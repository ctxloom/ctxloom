# Messages for the daemon's own errors. Each id is a code, which begins with the
# crate's name; the variables are its args. An id ending -fix is the remedy of the one before.

ctxloom-daemon-project-move-live = project { $project } was not moved to its one id: taskloom's lock { $lock } on it is held; it is moved at a daemon start when none is
ctxloom-daemon-project-move-live-fix = let the taskloom command holding the project's lock finish, then restart the daemon (ctxloom daemon stop, then any ctxloom command)
ctxloom-daemon-project-move-running = project { $project } was not moved to its one id: its session { $session } has a run open; it is moved at a daemon start when none has
ctxloom-daemon-project-move-running-fix = end the project's sessions, then restart the daemon (ctxloom daemon stop, then any ctxloom command)
ctxloom-daemon-project-move-rename = project { $project } was not moved to its one id: taskloom's rename refused or failed ({ $cause }); it is tried again at the next daemon start
ctxloom-daemon-project-move-io = moving a project's directories to its one id stopped at { $path }: { $detail }; it is tried again at the next daemon start
ctxloom-daemon-project-move-repair = the checkout { $checkout } was moved but git could not reconnect it with its repository: { $detail }
ctxloom-daemon-project-move-repair-fix = run `git worktree repair` in { $checkout }
ctxloom-daemon-project-move-own-home = a test build refused to move projects in the account's own ctxloom home { $home }

ctxloom-daemon-store-lost = the daemon's store is lost for good ({ $cause }): the daemon exits so its supervisor restarts it
ctxloom-daemon-store-lost-fix = restore or repair the store's file under the ctxloom home if it is gone or damaged; the supervisor restarts the daemon meanwhile
ctxloom-daemon-store-wedged = the daemon's store writer is wedged ({ $cause }): the daemon exits so its supervisor restarts it
ctxloom-daemon-store-wedged-fix = if it recurs, find the process holding the store's write lock

ctxloom-daemon-held-unknown-set-aside = set aside { $files } held files of { $records } records that name types this build does not know, an earlier build's: they are kept beside where they were under { $dir } as <session root>.held.unknown-<time>, and never delivered
