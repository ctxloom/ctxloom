# Messages for the crate's errors. Each id is an error's code, which begins with
# the crate's name; the variables are its args.

projects-harp-invalid = { $harp } cannot be a project id (the id is the project's harp): { $reason }
projects-identity-changed = { $root } is not the repository registered as { $project }: its root commit is { $found_commit }, not { $registered_commit }
projects-identity-changed-fix = put back the repository { $project } was registered with, or start a new project here: run `ctxloom project remint` in { $root }, which writes a new harp into .ctxloom/project
