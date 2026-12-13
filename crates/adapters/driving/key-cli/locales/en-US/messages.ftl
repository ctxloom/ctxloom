# Messages for the crate's errors. Each id is a code, which begins with the
# crate's name; the variables are its args. An id ending -fix is the remedy of the one before.

key-cli-runtime = cannot start the runtime: { $ext_err_txt }
key-cli-output = cannot write the output: { $ext_err_txt }
key-cli-no-directory = cannot resolve { $file } to an absolute path: { $ext_err_txt }
key-cli-not-in-this-build = { $verb }: not available in the default `ctxloom` build; this verb exists only in `ctxloom-purge`.
