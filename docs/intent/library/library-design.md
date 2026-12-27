---
parent: high-level-design
prefix: LIB
---
# Library

What guidance there is, where it comes from, and how a profile puts it together. The design is still to be written; this page holds what is decided for it.

Today's library behaves mostly as wanted. Its design is therefore written from what exists, and only what is decided below differs.

## Decisions & Alternatives
| Decision | Chosen | Alternatives Considered | Rationale |
|---|---|---|---|
| How a companion's guidance gets into a profile | Its bundle is assigned to profiles like any other; `init` runs the companions to learn which bundles they offer | Into every run, past the profiles | A profile then shows everything that a run is given |
| The name of a companion's bundle | Computed: `bin-companion-{binary-name}` | The companion names it; one reserved bundle for all | Nothing to agree on, and unlikely to meet another bundle's name |
| Where that bundle is kept | Nowhere: it is asked of the program each time it is needed | A copy, renewed at a launch | It always fits the installed program. Accepted: an update that adds a hook brings it unseen; without the program there is no bundle |
| What it brings | Everything it holds, hooks and servers too, each shown in the role, which can leave any out | Guidance only | Registering a companion is the consent |
| A written or pulled bundle whose name begins with `bin-companion-` | Refused | Allowed | It could pass for a companion's and bring hooks. Accepted: whoever uses such a name must change it |
| The bundle of a program named `ctxloom-companion-<name>` | `bin-companion-<name>` | The full program name | The word stands there once |

| Which files the new program uses while both exist | Those of today's `ctxloom`, for reading, editing and pulling | Reading only; a library of its own | Moving over costs nothing and nothing exists twice. Accepted: until then no file may change in a way that today's program cannot read, and two programs write the same files |
| Where roles are kept | Under `agents:` in the configuration, where they are | Files of their own in the library | One place for both programs. Accepted: the old word stays until today's program goes |
| How existing profiles get the companions' bundles | Until today's program goes, every run is given the bundles of all registered companions, and the role's listing shows them. Then profiles name them | Written into the profiles now; only what a profile names | No agent loses guidance silently, and today's program does not know the names. Accepted: the assignment to profiles comes later |
| An MCP server that an ordinary bundle brings | Comes with it, is shown in the role, can be left out there, and is held back in a project that is not trusted | Only when the role names it | The same rule as for a companion's. Accepted: a new version of a bundle can add one, which is shown before the pin moves |

## Open Questions & Future Decisions
None at present.
