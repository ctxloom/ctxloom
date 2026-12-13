daemon-api-contract-refused = the daemon refused with { $ext_err_txt }
daemon-api-contract-failed = the daemon could not answer: { $ext_err_txt }
daemon-api-contract-name-invalid = { $name } is not a resource name: { $reason }
daemon-api-contract-session-not-found = no session is named { $harp }
daemon-api-contract-project-not-found = no project is named { $name }
daemon-api-contract-run-not-found = the daemon hosts no run named { $name }
daemon-api-contract-unimplemented = the daemon does not serve { $method } yet
daemon-api-contract-transcript-empty = { $name } has no captured transcript yet
daemon-api-contract-project-unknown = { $cwd } is in no ctxloom project
daemon-api-contract-daemon-hosting = the daemon hosts { $runs } live run(s): { $harps }
daemon-api-contract-daemon-hosting-fix = wait for them to end, or end them with it: ctxloom daemon stop --even-if-live
daemon-api-contract-draining = the serving daemon, ctxloom { $daemon }, is shutting down and takes no new call; it still hosts: { $harps }
daemon-api-contract-client-revision-newer = this client offers { $package }, newer than the serving daemon's newest of its family ({ $current }); this daemon accepts { $accepts }
daemon-api-contract-client-revision-newer-fix = start a daemon of this client's revision (a newer ctxloom install), or use a client of this daemon's; what the client holds is kept until one serves
daemon-api-contract-client-revision-unliftable = this client offers { $package }, below the serving daemon's oldest accepted version of its family ({ $floor }); this daemon accepts { $accepts }
daemon-api-contract-client-revision-unoffered = this request offers no ctxloom packages (the ctxloom-api header said { $offered }); this daemon accepts { $accepts }
daemon-api-contract-client-revision-unoffered-fix = send the packages the client compiles in the ctxloom-api request header, for example ctxloom.v1
daemon-api-contract-client-revision-unliftable-fix = upgrade the client (restart the session's MCP server or the frontend) so it offers this daemon's revision
daemon-api-contract-call-package-unoffered = this call was made on the service of { $package }, which the client's ctxloom-api offer did not name (it agreed { $agreed }); this daemon accepts { $accepts }
daemon-api-contract-call-package-unoffered-fix = call the service of the package the client offers, or offer the package it calls
daemon-api-contract-draining-fix = run the command again once it has exited (the next daemon resumes each child it handed over); to stop what it hosts now: ctxloom daemon stop now
# Owner ruling 2026-11-17: DRAFT wording, the owner's to approve.
daemon-api-contract-home-gone = the daemon's home { $home } is gone, so it creates nothing there and is exiting
daemon-api-contract-home-gone-fix = run the command again: it starts a fresh daemon
daemon-api-contract-age-invalid = { $key } { $value } is neither an age nor a date
daemon-api-contract-age-invalid-fix = give an age such as 90d, 1h30m or 1.5d, or a date such as 2026-01-01
daemon-api-contract-request-id-invalid = the request id { $request_id } is not a UUID, so the request is refused rather than sent under another id
daemon-api-contract-request-id-invalid-fix = send no request id, or a UUID such as 0190a4c2-7d1e-7c3a-9b5f-0123456789ab
daemon-api-contract-stream-id-invalid = the id { $id } is no UUID, so it names no session, run or ask
daemon-api-contract-stream-id-invalid-fix = give the session's, run's or ask's id as a UUID such as 0190a4c2-7d1e-7c3a-9b5f-0123456789ab
# step 10c U11: DRAFT wording, the owner's to approve.
daemon-api-contract-plan-stale = what the preview showed has changed since (it was { $seen }, it is { $now } now), so nothing was applied
daemon-api-contract-plan-stale-fix = look again: run the command without --yes, and answer what it shows now
# step 10c U11: DRAFT wording, the owner's to approve.
daemon-api-contract-needs-unanswered = the apply did not answer what its preview asked ({ $needs }), so nothing was applied
daemon-api-contract-needs-unanswered-fix = run the command without --yes, and answer what it asks
daemon-api-contract-config-unreadable = the configuration of the project at { $root } does not read: { $ext_err_txt }
# Step 8 U4 (texts.md §5, D14): accepted verbatim (owner, 2026-11-16; reviewed before release).
# DRAFT (step 10e Stage 2a, `session restart`).
daemon-api-contract-primary-not-hosted = { $harp } is a terminal session run by its own ctxloom process: the daemon does not host its engine, so it can neither restart nor stop it
daemon-api-contract-primary-not-hosted-fix = end the session and resume it with `ctxloom run --session { $harp }`
# DRAFT (dogfood fix 2, 2026-11-21): a stop or restart of a session whose run has ended.
daemon-api-contract-run-ended = { $harp } has no run open: its last run has ended, so there is nothing to stop or restart
daemon-api-contract-run-ended-fix = resume it with `ctxloom run --session { $harp }`
daemon-api-contract-session-not-hosted = { $name } is no session this daemon runs, so its ask was not recorded
daemon-api-contract-approval-ambiguous = { $harp } has { $count } asks waiting ({ $asks }), so its name does not say which you mean; nothing was answered.
daemon-api-contract-approval-ambiguous-fix = Name the ask itself: `ctxloom session answer <ask> <option>`, with one of { $asks }.
daemon-api-contract-approval-none-waiting = { $harp } has no ask waiting, so nothing was answered.
daemon-api-contract-approval-none-waiting-fix = List what waits with `ctxloom session asks`, and name the ask (`ask-...`) to answer one that is settled or another session's.
daemon-api-contract-approval-needs-project = { $word } names an ask or a session of the project the command is in, and it is in none.
daemon-api-contract-approval-needs-project-fix = Name the ask in full, projects/<project>/approvals/<ask> (`ctxloom session asks` lists them, or run `ctxloom top`), or run the command from inside the project.
daemon-api-contract-unknown-home-write = { $entry } is no home write entry, so nothing was changed. The entries are: { $known }.
daemon-api-contract-unknown-home-write-fix = List the entries with `ctxloom home-write list`, and name one of them.
