# Messages for the crate's errors. Each id is a code, which begins with the
# crate's name; the variables are its args. An id ending -fix is the remedy of the one before.

store-cli-runtime = cannot start the runtime: { $ext_err_txt }
store-cli-output = cannot write the output: { $ext_err_txt }
store-cli-no-directory = cannot resolve { $dir } to an absolute path: { $ext_err_txt }
