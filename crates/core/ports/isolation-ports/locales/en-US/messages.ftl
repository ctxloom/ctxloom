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
isolation-ports-session-home-unavailable = the session home { $path } is not a directory, so the contained child has no home to run in
isolation-ports-session-home-unavailable-fix = the launch prepares the home before it starts the child; if it is gone, the session directory was removed under the daemon
isolation-ports-map-source-missing = the map source { $source } does not exist, and ctxloom never creates a map's host path
isolation-ports-map-source-missing-fix = create the directory yourself, or remove the map from isolation.projects in the home config
isolation-ports-map-source-not-directory = the map source { $source } is not a directory
isolation-ports-map-source-not-directory-fix = map a directory; a single file cannot be mapped
isolation-ports-map-target-reserved = the map target { $target } would hide or replace { $reserved }, which ctxloom mounts itself
isolation-ports-map-target-reserved-fix = choose another target for the map, or omit it to map the directory at its own path
isolation-ports-map-target-duplicate = two maps share the target { $target }
isolation-ports-map-target-duplicate-fix = give each map its own target
isolation-ports-source-inside-protected = the { $origin } source { $source } is inside { $protected }, which a container may only see read-only or not at all
isolation-ports-source-inside-protected-fix = map the directory that contains it instead (it is then overlaid), or for the ctxloom home's sensitive entries say ctxloom_home: as-is on that map
isolation-ports-plan-destination-conflict = two mounts of this run want { $dst } with different sources, which is a bug in the mount plan
isolation-ports-protected-leaf-not-directory = { $path } must be a real directory for ctxloom to protect it inside the container, and it is a link or something else
isolation-ports-protected-leaf-not-directory-fix = remove { $path } by hand so ctxloom can make it as a directory, then start the run again
isolation-ports-protected-leaf-create-failed = ctxloom could not make the directory { $path } it protects inside the container: { $error }
isolation-ports-ensure-did-not-settle = after ctxloom made the directories it protects, { $leaves } more were still to make, so the project changed under the launch
isolation-ports-ensure-did-not-settle-fix = start the run again once nothing else is changing the project
