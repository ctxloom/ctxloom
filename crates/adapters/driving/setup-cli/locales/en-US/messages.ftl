# Messages for the crate's faults. Each id is a code, which begins with the
# crate's name; the variables are its args.

setup-cli-output = could not write the answer: { $ext_err_txt }
setup-cli-no-such-command = { $noun } is not a setup command
setup-cli-token-not-exported = delegated agents need a token, and none is exported ({ $variables })
setup-cli-token-not-exported-fix = run `{ $command }` (it needs a Pro, Max, Team or Enterprise plan, and the token lasts a year), then export { $export } with it, or store it in your secret manager
setup-cli-runtime-question = Run agents on the host or in containers? Answer { $choices }. Host is not isolated: the agent runs as you, with your files.
setup-cli-runtime-question-host-only = Run agents on the host? Host is not isolated: the agent runs as you, with your files.
setup-cli-runtime-containers-absent = containers are not offered: { $reason }
setup-cli-runtime-container-unavailable = { $runtime } was asked for, but this machine fails the container check: { $reason }
setup-cli-runtime-container-unavailable-fix = run `ctxloom container check` for the diagnosis, or pass --container-tool host
