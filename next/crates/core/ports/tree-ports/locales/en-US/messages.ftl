# Messages for the crate's errors. Each id is a code, which begins with the
# crate's name; the variables are its args. An id ending -fix is the remedy of the one before.

tree-ports-invalid-worker = { $worker } cannot name a folder: a worker's name is made of letters, digits, - and _, and does not start with -
tree-ports-trees-in-repository = the folder for worker trees, { $dir }, lies inside the repository { $repository }, so a tree there would sit in the project
tree-ports-trees-in-repository-fix = keep trees under a data directory that is outside every repository
tree-ports-occupied = { $folder } is already there and is not the tree of worker { $worker } on branch { $branch }: { $why }
tree-ports-occupied-fix = move or remove { $folder } by hand, then launch again
tree-ports-git = git could not { $operation }: { $why }
tree-ports-files = could not read or write { $path }: { $why }
