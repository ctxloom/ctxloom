# Messages for the crate's faults. Each id is a code, which begins with the
# crate's name; the variables are its args.

setup-cli-output = could not write the answer: { $ext_err_txt }
setup-cli-unknown-engine = unknown engine "{ $engine }"; ctxloom knows: { $known }
setup-cli-engine-not-applied = --engine { $engine } cannot be applied: .ctxloom already exists, and the engine is only recorded while scaffolding it
setup-cli-engine-not-applied-fix = change the default agent's engine with `ctxloom agent edit <agent> --engine <name>` (or remove .ctxloom to re-scaffold)
setup-cli-remote-not-added = failed to add remote "{ $remote }" ({ $url }): { $cause }
setup-cli-stale-binding-not-released = this root's stale taskloom binding was not released, so taskloom may still name the old project: { $cause }
setup-cli-not-created = failed to create { $kind } "{ $name }": { $cause }
setup-cli-token-not-exported = delegated agents need a token, and none is exported ({ $variables })
setup-cli-token-not-exported-fix = run `{ $command }` (it needs a Pro, Max, Team or Enterprise plan, and the token lasts a year), then export { $export } with it, or store it in your secret manager
setup-cli-runtime-question = Run agents on the host or in containers? Answer { $choices }. Host is not isolated: the agent runs as you, with your files.
setup-cli-runtime-question-host-only = Run agents on the host? Host is not isolated: the agent runs as you, with your files.
setup-cli-runtime-containers-absent = containers are not offered: { $reason }
setup-cli-runtime-container-unavailable = { $runtime } was asked for, but this machine fails the container check: { $reason }
setup-cli-runtime-container-unavailable-fix = run `ctxloom doctor --check container` for the diagnosis, or pass --runtime host
setup-cli-doctor-found = the report holds problems: { $failed } failed, { $warned } warned
setup-cli-doctor-found-fix = read the rows marked [fail] and [warn] above, and mend what each says
