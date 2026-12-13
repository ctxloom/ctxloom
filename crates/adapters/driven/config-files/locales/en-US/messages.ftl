# Messages for the crate's errors. Each id is an error's code, which begins
# with the crate's name; the variables are its args.

config-files-read = cannot read the config file { $path }: { $ext_err_txt }
config-files-not-text = the config file { $path } is not text (it is not UTF-8)
config-files-write = cannot write the config file { $path }: { $ext_err_txt }
config-files-secret-file-read = cannot read the secret file { $path }: { $ext_err_txt }
config-files-secret-file-not-text = the secret file { $path } is not text (it is not UTF-8)
config-files-secret-file-too-large = the secret file { $path } is too large to be a secret (over 64 KiB)
config-files-secret-file-not-absolute = the secret file path { $path } is neither absolute nor under ~/, and a relative path has no fixed meaning
config-files-secret-file-no-home = the secret file { $path } is under ~/ and there is no user home to resolve it against
config-files-home-not-migrated = the home library has moved to { $library }, and its files are still at { $path }: run `ctxloom library migrate` to move them
