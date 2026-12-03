# Messages for the crate's errors. Each id is a code, which begins with the
# crate's name; the variables are its args. An id ending -fix is the remedy of the one before.

isolation-ports-image-base-invalid = { $value } is not an image ref, so it cannot be the container base
isolation-ports-image-base-invalid-fix = set isolation.base to ctxloom, devcontainer or the name of an image that exists on this machine
isolation-ports-compose-devcontainer = the devcontainer at { $path } is a compose devcontainer (it names a compose file), which cannot be the agent image's base
isolation-ports-compose-devcontainer-fix = set isolation.base to ctxloom or to the name of an image that exists on this machine
isolation-ports-devcontainer-missing = isolation.base is devcontainer, and this project has no devcontainer
isolation-ports-devcontainer-missing-fix = run ctxloom container scaffold to give the project one, or set isolation.base to ctxloom
