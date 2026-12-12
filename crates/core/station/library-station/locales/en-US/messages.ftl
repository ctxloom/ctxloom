# Messages for the crate's notices. Each id is a notice's code, which begins
# with the crate's name; the variables are its args.

# Step 10b (texts.md §3, the 10b red spec's): said by a removal applied
# into the trash (bundle remove, skill remove, clean); reviewed before
# release with the rest, `connected-boil`.
library-station-notice-trashed = { $path } is kept in { $slot } for 7 days, in case you want it back; after that ctxloom removes it

# Why a write pipeline step did not complete.
library-station-failed = the library write failed: { $detail }
library-station-refused = the library refused the write: { $why }
library-station-rejected = the write was rejected: { $why }
library-station-request-id-invalid = "{ $id }" is not a request id: it must be a UUID
library-station-refusal = the write was refused: { $why }
library-station-unimplemented = this station does not serve { $method }
