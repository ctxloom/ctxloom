# Messages for the crate's errors. Each id is an error's code, which begins
# with the crate's name; the variables are its args.

content-fs-list-root = cannot list the bundles directory { $path }: { $ext_err_txt }
content-fs-list-dir = cannot list { $path }: { $ext_err_txt }
content-fs-read-file = cannot read { $path }: { $ext_err_txt }
content-fs-bad-name = "{ $name }" is not the name of a bundle: a name is a path below the bundles directory and does not climb out of it
content-fs-overlay-not-private = the secrets overlay { $path } can be read by others (mode { $mode }), so its secrets are not read from it
content-fs-overlay-not-private-fix = make it private: `chmod 600 { $path }`
content-fs-bad-path = "{ $path }" is not a path inside a bundle: it is absolute, climbs out, or goes through a link
content-fs-write-file = cannot write { $path }: { $ext_err_txt }
content-fs-remove-path = cannot remove { $path }: { $ext_err_txt }
content-fs-make-dir = cannot make the directory { $path }: { $ext_err_txt }
content-fs-rename = cannot rename { $from } to { $to }: { $ext_err_txt }
content-fs-sync-dir = cannot make the renamed entries of { $path } durable: { $ext_err_txt }
content-fs-bad-request = "{ $request_id }" is not a write's request id: its staging and its trash are named by it, so it is one plain name
content-fs-lock = cannot take the lock that makes a write to { $path } safe: { $ext_err_txt }
content-fs-not-planned = the bytes to write to { $path } are not the ones the write was recorded with (it names { $expected }, they are { $found }), so nothing was written
content-fs-state-link = { $path } is a link: ctxloom keeps its working state (staging and trash) there, and would create and remove files wherever the link points
content-fs-state-link-fix = remove the link ({ $path }); ctxloom makes the directory itself, and a link there is not something ctxloom created
