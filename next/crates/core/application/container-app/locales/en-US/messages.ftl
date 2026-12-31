# Messages for the crate's errors. Each id is a code, which begins with the
# crate's name; the variables are its args.

container-app-runtime-not-installed = { $runtime } is not installed on this machine, or is not one that ctxloom-next drives
container-app-program-does-not-run = { $program } does not run in the image { $image }: { $why }; the image is too old for the program, or lacks what it needs; build ctxloom's own image with the option --ctxloom-image, or bring the project's dev container up to date
container-app-no-image = there is no image of ctxloom's for { $runtime } to make the check's box from; build one first: ctxloom-next container build --runtime { $runtime }
container-app-way-did-not-start = the way out did not come up: the proxy { $proxy } did not say that it was ready; its last words: { $last }
container-app-way-box-did-not-finish = the box that asks the proxy { $proxy } for tunnels did not end well and say that it was done, so what it did not reach cannot be told from what it did not try; the way out is not known to hold: run "ctxloom-next container check" again, and look at the runtime if it does it again
container-app-way-no-record = the proxy { $proxy } has no record of any request of the check: it was not asked, or it died; silence is no refusal, so the way out is not known to hold; build the proxy again ("ctxloom-next container build --proxy") and run "ctxloom-next container check" again
container-app-way-unrecorded = the control reached these names of this machine and the wall did not, but the proxy { $proxy } has no record that it refused them: { $names }; what it did not say it refused is not counted as refused, so the way out is not known to hold
container-app-wall-box-did-not-finish = the { $which } box of the check did not end well and say that it was done, so what it did not reach cannot be told from what it did not try; the wall is not known to hold: run "ctxloom-next container check" again, and look at the runtime if it does it again
container-app-no-agent-image = there is no image of ctxloom's for { $program } in { $runtime }, and none is built for a start; build it first: { $command }
container-app-agent-needs-podman = an agent in a container runs on podman, and the runtime here is { $runtime }: docker passes the settings of your proxy into every box, which the way out of the box must not have; install podman (without administrator's rights) and ask again
container-app-no-token = no login for { $program }: the variable { $variable } is not set in the environment of this command; make a token of your plan (for Claude Code: claude setup-token) and set the variable to it for this command
