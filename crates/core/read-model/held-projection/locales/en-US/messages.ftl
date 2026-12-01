# Messages for the crate's errors. Each id is a code, which begins with the
# crate's name; the variables are its args. An id ending -fix is the remedy of the one before.

held-projection-gap-unfilled = the projector { $projector } could not read sequences { $from } to { $to } of the stream { $domain }/{ $root } from the store, so it did not fold the book that follows them and stays as it was: { $ext_err_txt }
held-projection-gap-unfilled-fix = nothing to do by hand: the stream's next book asks the store again, and a restart of the daemon folds every stream from the start
