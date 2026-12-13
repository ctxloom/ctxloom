# Messages for the crate's errors. Each id is an error's code, which begins with
# the crate's name; the variables are its args.

runs-application-denied = no such domain: { $domain }
runs-application-refused = refused: { $reason }
runs-application-failed = could not be done: { $reason }

runs-application-footprint-no-grant = this run holds no write grant on { $tree }; nothing was written.
runs-application-footprint-no-grant-fix = Ask for one with RequestGrant, naming the tree and the paths.
runs-application-footprint-path-outside = this run's grant on { $tree } does not cover { $path }; nothing was written.
runs-application-footprint-path-outside-fix = Ask for it with RequestGrant, naming the path.
runs-application-footprint-path-not-normal = { $path } is not a plain relative path (no empty, `.` or `..` component, no leading slash); nothing was written.
runs-application-footprint-path-not-normal-fix = Send a plain relative path inside the tree.
runs-application-footprint-op-not-granted = this run's grant on { $tree } does not list { $op }; nothing was written.
runs-application-footprint-op-not-granted-fix = Ask for the operation with RequestGrant.
runs-application-footprint-base-oid-required = a replace of { $path } in { $tree } must carry the content id it was planned on; nothing was written.
runs-application-footprint-base-oid-required-fix = Plan again on the file's current id and send the replace with it as its base.
runs-application-footprint-not-a-runs-command = no run may send this library command (another tool's file, a move into another tree, a slot purge); nothing was written.
runs-application-footprint-not-a-runs-command-fix = Do not send it; a run has no way to this command.
runs-application-footprint-acting-required = a station may not send a library command as itself; nothing was written.
runs-application-footprint-acting-required-fix = Act for the run the work is for, and send it as that run.
runs-application-footprint-wrong-stream = the command names { $tree } but was sent to another tree's stream; nothing was written.
runs-application-footprint-wrong-stream-fix = Address the command to the stream of the tree it names.
