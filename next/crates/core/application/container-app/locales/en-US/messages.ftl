# Messages for the crate's errors. Each id is a code, which begins with the
# crate's name; the variables are its args.

container-app-runtime-not-installed = { $runtime } is not installed on this machine, or is not one that ctxloom-next drives
container-app-program-does-not-run = { $program } does not run in the image { $image }: { $why }; the image is too old for the program, or lacks what it needs; build ctxloom's own image with the option --ctxloom-image, or bring the project's dev container up to date
container-app-no-image = there is no image of ctxloom's for { $runtime } to make the check's box from; build one first: ctxloom-next container build --runtime { $runtime }
container-app-way-did-not-start = the way out did not come up: the proxy { $proxy } did not say that it was ready; its last words: { $last }
