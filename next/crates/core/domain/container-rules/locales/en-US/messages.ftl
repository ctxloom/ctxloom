# Messages for the crate's errors. Each id is a code, which begins with the
# crate's name; the variables are its args.

container-rules-no-runtime = neither podman nor docker is installed, and an agent in a container needs one of them; install podman or docker, without administrator's rights, and run the command again
container-rules-no-runtime-answers = { $runtimes } is installed and does not answer; start it (or log in as the user that it runs for) and run the command again
container-rules-runtime-with-rights = { $runtime } runs with administrator's rights, and a hole in a runtime like that gives away the whole machine; its wall has not been tried and it is refused; use podman, or docker in its rootless mode (a context whose daemon runs as you)
container-rules-devcontainer-unreadable = the project's dev container cannot be read: { $why }
container-rules-devcontainer-services = the project's dev container is made of services ({ $found }), which ctxloom does not take: only a Dockerfile or the name of an image is; build ctxloom's own image instead, with the option --ctxloom-image
container-rules-devcontainer-no-image = the project's dev container names neither a Dockerfile nor an image (it has { $found }), so its tools would be missing without a word; name a Dockerfile or an image in it, or build ctxloom's own image with the option --ctxloom-image
container-rules-devcontainer-outside = the file { $path } of the project's dev container lies outside the project, and is not taken
