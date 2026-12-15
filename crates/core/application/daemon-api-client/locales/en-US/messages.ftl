# Admission is by API compatibility, not by build (the Captain, 2026-12-15).
daemon-api-client-version-skew = the serving daemon is ctxloom { $daemon }, not this ctxloom { $own }, and does not accept what this ctxloom offers ({ $package }): { $why }; it accepts { $accepts }
daemon-api-client-version-skew-fix = stop the daemon with `ctxloom daemon stop` (`--even-if-live` ends what it hosts) so a daemon of this build starts, or use the ctxloom this daemon serves
