# Messages for the crate's errors. Each id is an error's code, which begins with
# the crate's name; the variables are its args. An id ending -fix is the remedy of the one before.

projection-ports-unavailable = the projection { $projection } could not be opened or kept: { $ext_err_txt }
projection-ports-unavailable-fix = nothing to do by hand: the projection is derived from the event store, so the daemon's next start rebuilds it
projection-ports-undeclared = the projection { $projection } holds no collection named { $collection }, or no index column { $column } on it
projection-ports-malformed = a document of the projection { $projection }, collection { $collection }, does not fit its declaration: { $ext_err_txt }
projection-ports-corrupt = the projection { $projection } holds a document it cannot read: { $ext_err_txt }
projection-ports-corrupt-fix = nothing to do by hand: the projection is derived, so removing its file makes the next start rebuild it
