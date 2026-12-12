# Messages for the crate's errors. Each id is an error's code, which begins with
# the crate's name; the variables are its args.

site-station-unadmitted = the daemon admits no station yet, so this one did not attach
site-station-unadmitted-fix = Wait for the release that admits stations.
site-station-attach-refused = the daemon refused this station's attach: { $reason }
site-station-superseded = the daemon refused this station's renewal for epoch { $epoch }: a later attachment holds the site, so this station stopped
site-station-endpoint-unpublished = this station's endpoint file could not be published: { $reason }
site-station-lost = this station could not renew for { $seconds } seconds, longer than its attachment lasts, so it stopped: the daemon will have lapsed it
