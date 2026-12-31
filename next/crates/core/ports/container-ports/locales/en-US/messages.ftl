# Messages for the crate's errors. Each id is a code, which begins with the
# crate's name; the variables are its args.

container-ports-not-started = { $runtime } could not be started: { $ext_err_txt }
container-ports-unexpected = { $runtime } answered something that was not expected: { $what }
container-ports-refused = { $runtime } refused to { $asked }: { $last }
container-ports-timed-out = { $runtime } did not { $asked } in time, and was ended
container-ports-files = the file { $path } could not be written or read: { $ext_err_txt }
container-ports-machine = could not { $what }: { $ext_err_txt }
container-ports-proxy-unknown = the settings name the proxy "{ $name }"; the proxies known here: { $known }
container-ports-proxy-entry-not-understood = the settings have the entry { $entry }, which the adapter of { $proxy } does not understand; take it out
container-ports-proxy-program-missing = the program of the proxy { $proxy } is not made into an image on this machine; run "{ $command }"
container-ports-proxy-program-differs = the program in the image of the proxy { $proxy } is not the one that ctxloom expects (expected { $expected }, found { $found }); run the build of the proxy again
container-ports-proxy-file-differs = the file { $file } for the proxy { $proxy } was not read back as it was written, and the proxy is not started
container-ports-proxy-cannot = the proxy { $proxy } cannot do what is asked of it: { $what }
container-ports-checksum-differs = { $what } is not the file that ctxloom expects (expected { $expected }, found { $found }), and nothing of it is kept
container-ports-fetch-failed = could not fetch { $what }: { $ext_err_txt }
container-ports-other-machine = the program of the proxy { $proxy } that ctxloom has a checksum for is not for this kind of machine ({ $machine }); no other file is taken
container-ports-variable-not-allowed = the variable { $name } cannot be given to a box: the values go to the runtime on its input, one line each, so a name with an equals sign, a space or a line's end in it, or a value with a line's end in it, cannot be said; nothing was made. Change the variable
container-ports-mount-not-allowed = the directory { $path } is not shown to a box: its name has a colon, a comma or a line's end in it, which a runtime reads as part of its own option (a name could make itself writable, or land elsewhere), or it is no absolute path; nothing was made. Rename the directory
