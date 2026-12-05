# Messages for the crate's errors. Each id is a code, which begins with the
# crate's name; the variables are its args. git's own words are the `said` and
# `detail` args.

remote-git-not-cloned = { $url } is not cloned yet
remote-git-outside-cache = refusing to clone into { $dir }: it is not a place of the cache
remote-git-clear = cannot clear { $path }: { $detail }
remote-git-make = cannot make { $path }: { $detail }
remote-git-write = cannot write { $path }: { $detail }
remote-git-resolve = cannot resolve { $path }: { $detail }
remote-git-working-clone = cannot make a working clone: { $detail }
remote-git-no-repository = { $path } holds no git repository: name one, or write its file:// URL
remote-git-git-missing = the git binary was not found on PATH (it is required to reach a remote)
remote-git-spawn = git { $label }: { $detail }
remote-git-timed-out = git { $label }: did not finish within { $limit } and was killed
remote-git-said = git { $label }: { $said }
remote-git-exited = git { $label }: { $status }
remote-git-unknown-revision = unknown revision { $name }
remote-git-unknown-tag = unknown tag { $name }
remote-git-no-default-branch = cannot determine the repository's default branch
remote-git-no-tree = no tree { $path } at { $sha }
remote-git-cat-no-answer = git cat-file: no answer for { $object }
remote-git-cat-header = git cat-file: { $header }
remote-git-cat-cut-short = git cat-file: { $object } is cut short
