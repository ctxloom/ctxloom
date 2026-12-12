# Messages for the crate's errors. Each id is an error's code, which begins with
# the crate's name; the variables are its args.

projects-harp-invalid = { $harp } cannot be a project name: { $reason }
projects-name-taken = the project name { $harp } is another project's
projects-not-named = the project { $project_id } has no name yet, so it cannot be registered
projects-identity-changed = { $root } is not the repository registered as { $project }: its root commit is { $found_commit }, not { $registered_commit }
projects-identity-changed-fix = put back the repository { $project } was registered with, or start a new project here: run `ctxloom project remint` in { $root }, which writes a new harp into .ctxloom/project
projects-harp-mismatch = this directory is the project { $project }, not projects/{ $expected }
