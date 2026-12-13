# Messages for the crate's notices. Each id is a code, which begins with the
# crate's name; the variables are its args.

scope-systemd-no-systemd-run = engines run without a memory cap: `systemd-run` is not on the PATH
scope-systemd-no-systemd-run-fix = install systemd, or accept that a runaway engine shares the launcher's memory
scope-systemd-no-user-bus = engines run without a memory cap: no systemd user manager answers at { $runtime_dir }
scope-systemd-no-user-bus-fix = start a user session (`loginctl enable-linger`), or accept that a runaway engine shares the launcher's memory
scope-systemd-bad-setting = { $source } is { $value }, which is not a setting
scope-systemd-bad-setting-fix = give { $wanted }
