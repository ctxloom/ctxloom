# Messages for the crate's errors. Each id is an error's code, which begins with
# the crate's name; the variables are its args.

station-held = another station holds this site's attachment (epoch { $epoch }), so this one did not attach
station-held-fix = Wait for it to exit, or for its attachment to lapse: that happens once its station has stopped renewing for longer than its time.
station-stale-epoch = this attach was decided on epoch { $seen }, and the site is at epoch { $current }, so nothing attached
station-stale-epoch-fix = Read the site's attachment again and retry.
station-bootstrap-invalid = the bootstrap this station presented is not one this site issued, or it was spent already, so nothing attached
station-bootstrap-invalid-fix = Launch the station again, so that a fresh bootstrap is issued.
station-ttl-invalid = an attachment needs a time to live above zero, so nothing attached
station-site-retired = the site { $site } is retired, so nothing attaches to it again
station-daemon-start-missing = this attach says the holder is silent without saying when the daemon that found it so started, so nothing attached
station-daemon-start-missing-fix = Send the daemon's start with the evidence that the holder is silent.
