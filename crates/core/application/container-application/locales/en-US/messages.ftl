# Messages for the crate's errors. Each id is a code, which begins with the
# crate's name; the variables are its args. An id ending -fix is the remedy of the one before.

container-application-unknown-backend = unknown backend "{ $backend }" (available: { $available })
container-application-unknown-runtime = unknown container runtime "{ $runtime }" ({ $known })
container-application-no-prune-runtime = container prune: no container runtime is available to prune
container-application-no-prune-runtime-fix = install and start docker or podman
container-application-no-build-runtime = container build: no container runtime is available to build with
container-application-no-build-runtime-fix = install and start docker or podman
container-application-devcontainer-exists = this project already has a devcontainer ({ $path }); edit it rather than scaffolding a new one - the agent image builds from it unless isolation.base says otherwise
container-application-not-ported = { $command } needs a live container runtime, and that part is not ported yet
