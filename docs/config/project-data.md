# What a project's files may point at

A project's own files are data the project's owner chose. Two of them may
name something **outside the project**, and ctxloom follows both. This is a
deliberate choice, not an oversight: "if the user wants to use an ex-repo
containerfile/dockerfile or mapping, they can."

The same applies to both builds (`ctxloom` and `ctxloom-purge`); neither
narrows it.

## A devcontainer's `dockerfile` and `context`

A project's `devcontainer.json` may set `build.dockerfile` and
`build.context` to a path that resolves **outside the project** (for
example `../../shared/Dockerfile`). ctxloom does not confine either to the
project.

`ctxloom container build` sends the resolved build context to the
container engine. Everything under that directory leaves for the engine, not
only the project's own files. Point `context` at a directory you are content
to hand to the engine.

## A project config's `ctxloom+file:///<abs>` bundle references

A bundle reference in the project's config of the form
`ctxloom+file:///<absolute path>//bundles/<name>` reads another local
repository's content into the model's context. ctxloom does not refuse it
from the project layer.

The content of that repository becomes part of what the session is given.
Read the references in a project's config before using the project: they
name what its sessions will be given.
