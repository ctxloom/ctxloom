# Messages for the crate's errors. Each id is a code, which begins with the
# crate's name; the variables are its args. No message holds a token.

forge-github-token-not-header = the token in { $var } is not a valid header value
forge-github-http-client = cannot make an HTTP client: { $detail }
forge-github-https-client = cannot make an HTTPS client: { $detail }
forge-github-no-trusted-root = cannot make an HTTPS client: the system's certificate store holds no trusted root
forge-github-no-trusted-root-said = cannot make an HTTPS client: the system's certificate store holds no trusted root: { $detail }
forge-github-transport = { $detail }
forge-github-http = HTTP { $status }
forge-github-http-said = HTTP { $status }: { $message }
forge-github-not-json = the answer is not JSON
forge-github-no-field = the answer has no { $path }
forge-github-not-a-name = { $owner }/{ $repo } is not an owner and repository GitHub names
forge-github-empty-file-set = refusing to publish an empty file set to { $owner }/{ $repo }: nothing would be written
forge-github-empty-content = refusing to publish empty content to { $place }: a 0-byte write would replace the remote file with nothing
forge-github-no-token-var = no GitHub token: give the forge a token_env naming the variable that holds one
forge-github-no-token = no GitHub token: set { $vars } to open a pull request
forge-github-search-failed = search failed: { $cause }
forge-github-create-blob = create blob for { $path }: { $cause }
forge-github-create-tree = create tree: { $cause }
forge-github-create-commit = create commit: { $cause }
forge-github-get-repository = get repository { $owner }/{ $repo }: { $cause }
forge-github-resolve-branch = resolve branch { $branch }: { $cause }
forge-github-read-base-commit = read base commit { $sha }: { $cause }
forge-github-create-branch = create branch: { $cause }
forge-github-create-pull-request = failed to create pull request: { $cause }
