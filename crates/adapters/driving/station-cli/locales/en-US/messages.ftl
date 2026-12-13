# Messages for the crate's errors. Each id is a code, which begins with the
# crate's name; the variables are its args. An id ending -fix is the remedy of the one before.

station-cli-help-not-payload = help is not a payload: ctxloom station has no machine-readable form, so --format { $format } cannot be honoured
station-cli-help-not-payload-fix = name a verb: status or takeover
station-cli-output = cannot write the output: { $ext_err_txt }
station-cli-daemon-older = the daemon serving this home is older than this command: it does not serve { $method }
station-cli-daemon-older-fix = restart it so a daemon of this build serves: ctxloom daemon stop, then run the command again
