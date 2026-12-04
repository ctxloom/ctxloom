# Messages for the crate's errors. Each id is an error's code, which begins with
# the crate's name; the variables are its args.

container-runtime-bind-loopback-unreachable = a probe from inside the { $runtime } child found the host's loopback unreachable, so the hook listener has no narrow address to bind
container-runtime-bind-loopback-unreachable-fix = run the child where the runtime reaches the host's loopback (see the runtime's host-alias settings), or use the host runtime; ctxloom will not bind a wider address
container-runtime-bind-no-bridge-gateway = the { $runtime } child's bridge network has no gateway address to bind the hook listener on
container-runtime-bind-no-bridge-gateway-fix = create the run's user-defined bridge network first, then retry
container-runtime-bind-unspecified = the hook listener would bind { $addr }, an address on every interface
container-runtime-bind-told-other-than-bound = the child would be told to dial { $told }, which is not the listener's address { $bind }, so its token would go to an interface the listener is not on
container-runtime-spec-not-contained = ctxloom refused to create a container: { $token } is not a form its containers are made with ({ $why }); this is a defect in ctxloom, not in the project
container-runtime-image-no-engine = no agent image is defined for the engine { $engine }
container-runtime-image-no-runtime = the container runtime { $runtime } is not installed or did not run
container-runtime-image-no-runtime-fix = install it, or name one that is installed with --runtime
container-runtime-image-base-missing = the base image { $image } is not on this machine, and ctxloom never pulls a base it was not asked to build
container-runtime-image-base-missing-fix = build or load the image into the container runtime, or set isolation.base to ctxloom
container-runtime-image-build-failed = building the image { $image } under { $runtime } failed: { $stderr_tail }
container-runtime-image-engine-not-run = the container runtime { $runtime } is installed but its command could not be started: { $ext_err_txt }
container-runtime-image-engine-timed-out = the container runtime { $runtime } did not finish in time and was stopped
container-runtime-image-name-invalid = { $image } is not an image name, so no command is run on it
container-runtime-image-dockerfile-unreadable = the devcontainer's Dockerfile at { $path } could not be read
container-runtime-image-devcontainer-no-dockerfile = the devcontainer at { $path } names an image, not a Dockerfile, so ctxloom has no base to build from
container-runtime-image-devcontainer-no-dockerfile-fix = give the devcontainer a build.dockerfile, or set isolation.base to ctxloom or to an image
container-runtime-image-context-unwritable = the build context at { $path } could not be written
container-runtime-image-list-failed = listing the agent images under { $runtime } failed
container-runtime-image-remove-failed = removing the image { $image } under { $runtime } failed
container-runtime-literal-env-not-allowed = { $name } is not a path variable, so it cannot be given to the container as NAME=value
container-runtime-literal-env-not-allowed-fix = give it by name, so its value travels in the engine's environment and never in the arguments
container-runtime-mask-path-unrenderable = podman cannot hide { $path } inside the container: its mask list is separated by colons and the path holds one
container-runtime-mask-path-unrenderable-fix = rename the path so it holds no colon, or run the container on docker
container-runtime-mask-cover-missing = docker hides the file { $path } by binding the daemon's cover file over it, and no cover file was given
