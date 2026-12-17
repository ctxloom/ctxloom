# Messages for the daemon's own errors. Each id is a code, which begins with the
# crate's name; the variables are its args. An id ending -fix is the remedy of the one before.


ctxloom-daemon-store-lost = the daemon's store is lost for good ({ $cause }): the daemon exits so its supervisor restarts it
ctxloom-daemon-store-lost-fix = restore or repair the store's file under the ctxloom home if it is gone or damaged; the supervisor restarts the daemon meanwhile
ctxloom-daemon-store-wedged = the daemon's store writer is wedged ({ $cause }): the daemon exits so its supervisor restarts it
ctxloom-daemon-store-wedged-fix = if it recurs, find the process holding the store's write lock

ctxloom-daemon-held-unknown-set-aside = set aside { $files } held files of { $records } records that name types this build does not know, an earlier build's: they are kept beside where they were under { $dir } as <session root>.held.unknown-<time>, and never delivered
