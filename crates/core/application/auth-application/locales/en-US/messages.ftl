# What a credential row says beside it. Each id is a code, which begins with
# the crate's name; the variables are its args.

auth-application-claude-remedy = run `claude setup-token` and export CLAUDE_CODE_OAUTH_TOKEN (or store it in your secret manager)
auth-application-export = export { $variables }
auth-application-keyless = not needed: none of { $variables } is exported, so { $engine } runs keyless on its free models; export one for a provider's models
auth-application-child-remedy-one = for a child agent, export { $variable }, or name the variable it reads in engines.{ $engine }.auth.<type>.env and export that
auth-application-child-remedy-many = for a child agent, export one of { $variables }, or name the variable it reads in engines.{ $engine }.auth.<type>.env and export that
auth-application-child-remedy-one-claude = for a child agent, export { $variable }, or name the variable it reads in engines.{ $engine }.auth.<type>.env and export that (for claude-code, `claude setup-token` makes CLAUDE_CODE_OAUTH_TOKEN)
auth-application-child-remedy-many-claude = for a child agent, export one of { $variables }, or name the variable it reads in engines.{ $engine }.auth.<type>.env and export that (for claude-code, `claude setup-token` makes CLAUDE_CODE_OAUTH_TOKEN)
auth-application-primary-signs-in-engine = { $refused }; the primary interactive session can still sign in with { $engine }'s own login
auth-application-primary-signs-in-file = { $refused }; the primary interactive session can still sign in with the file engines.{ $engine }.auth names
