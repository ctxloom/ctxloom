# Messages for the crate's errors. Each id is a code, which begins with the
# crate's name; the variables are its args. An id ending -fix is the remedy of the one before.

isolation-axes-no-runtime = { $runtime } was demanded and no container runtime is reachable here, so the run is refused rather than started unsandboxed
isolation-axes-no-runtime-fix = install and start a container engine (`ctxloom doctor --check container` lists the ones ctxloom supports), or declare runtime: host on an agent that should run unsandboxed; --degraded does not rescue a demanded container
isolation-axes-ownership-mismatch = { $runtime } was demanded, but the reachable runtime offers only { $offered }; the other ownership is never substituted
isolation-axes-ownership-mismatch-fix = declare the ownership this machine offers, or make the demanded one reachable; --degraded does not rescue it
isolation-axes-image-unavailable = { $runtime } was demanded and the agent image can be neither found nor built, so the run is refused rather than started unsandboxed
isolation-axes-image-unavailable-fix = run ctxloom container build, or name an image that exists with isolation.base; --degraded does not rescue it
isolation-axes-runtime-unknown = { $value } is not a runtime; the words are host, container-rootless and container-rootful
isolation-axes-runtime-unknown-fix = declare one of host, container-rootless or container-rootful
isolation-axes-workspace-unknown = { $value } is not a workspace; the words are none and worktree
isolation-axes-workspace-unknown-fix = declare one of none or worktree
