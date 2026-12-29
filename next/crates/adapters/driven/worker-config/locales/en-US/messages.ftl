# Messages for the crate's errors. Each id is an error's code, which begins with
# the crate's name; the variables are its args.

worker-config-unreadable = the file { $file } could not be read: { $ext_err_txt }
worker-config-unwritable = the file { $file } could not be written: { $ext_err_txt }
worker-config-not-json = the file { $file } is not a JSON object: { $ext_err_txt }
worker-config-bad-key = the file { $file } has the key { $key }, which it may not have; its keys are { $allowed }
worker-config-bad-value = in the file { $file } the key { $key } has a value it may not have; it may be { $allowed }
worker-config-missing-key = the file { $file } has no key { $key }; it must have one, and it may be { $allowed }
