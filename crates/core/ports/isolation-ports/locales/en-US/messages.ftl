# Messages for the crate's errors. Each id is a code, which begins with the
# crate's name; the variables are its args. An id ending -fix is the remedy of the one before.

isolation-ports-image-base-invalid = { $value } is not an image ref, so it cannot be the container base
isolation-ports-image-base-invalid-fix = set isolation.base to ctxloom, devcontainer or the name of an image that exists on this machine
isolation-ports-compose-devcontainer = the devcontainer at { $path } is a compose devcontainer (it names a compose file), which cannot be the agent image's base
isolation-ports-compose-devcontainer-fix = set isolation.base to ctxloom or to the name of an image that exists on this machine
isolation-ports-devcontainer-missing = isolation.base is devcontainer, and this project has no devcontainer
isolation-ports-devcontainer-missing-fix = run ctxloom container scaffold to give the project one, or set isolation.base to ctxloom
isolation-ports-mount-exposes-root = { $source } cannot be mounted into a container: it is the filesystem root, a system directory the engine or kernel runs from, or a directory above your home
isolation-ports-mount-exposes-root-fix = mount a directory below your home instead; /etc, /root and /tmp are allowed, the system directories are not
isolation-ports-mount-exposes-engine-socket = { $source } contains the container engine's API socket { $socket }, which would give the container control of the host
isolation-ports-mount-exposes-engine-socket-fix = mount a directory that does not contain the socket
isolation-ports-protected-path-symlink = { $component } on the path { $path } is a link or not a directory, so ctxloom cannot tell what a container would reach through it
isolation-ports-protected-path-symlink-fix = remove or replace { $path } by hand so it is a real directory, then start the run again
isolation-ports-host-tree-unreadable = could not read { $path } while planning the container's mounts: { $error }
isolation-ports-worktree-unavailable = a worktree was asked for in { $project }, and none can be had: { $why }
isolation-ports-worktree-unavailable-fix = run in a git repository, or ask for the workspace none, which works in the project itself
isolation-ports-git-dir-unresolved = the git directory of { $project } does not resolve: { $path } is missing or is not a directory, so git cannot work in a container there
isolation-ports-git-dir-unresolved-fix = repair the repository (its .git file and the directory it names), or run with runtime host
