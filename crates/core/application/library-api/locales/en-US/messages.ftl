# Messages for the crate's notices. Each id is a notice's code, which begins
# with the crate's name; the variables are its args.


# A full resource name (projects/<project>/...) a command was given that it
# does not take: no shape ctxloom names anything by, another kind of
# resource than the one asked for, or a name in another project.
library-api-name-malformed = "{ $name }" is not a name ctxloom gives a resource: a full name is projects/<project>/ followed by a collection and an id, as `list` prints it
library-api-name-wrong-kind = "{ $name }" names a { $found }, and a { $expected } is asked for
library-api-name-foreign-project = "{ $name }" is in { $project }, and this command acts on { $acting }: run it in that project, or give the short name
