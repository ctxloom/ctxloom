# Messages for the crate's errors. Each id is an error's code, which begins with
# the crate's name; the variables are its args.

site-station-unadmitted = the daemon admits no station yet, so this one did not attach
site-station-unadmitted-fix = Wait for the release that admits stations.
site-station-attach-refused = the daemon refused this station's attach: { $reason }
site-station-site-held = another station holds this site, so this one did not start
site-station-site-held-fix = Wait for it to exit, or stop it; a station that is hung is ended by killing its process.
site-station-lock-failed = this station could not take its site's lock: { $reason }
site-station-endpoint-unpublished = this station's endpoint file could not be published: { $reason }
