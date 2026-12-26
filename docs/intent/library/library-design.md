---
parent: high-level-design
prefix: LIB
---
# Library

What guidance there is, where it comes from, and how a profile puts it together. The design is still to be written; this page holds what is decided for it.

## Decisions & Alternatives
| Decision | Chosen | Alternatives Considered | Rationale |
|---|---|---|---|
| How a companion's guidance gets into a profile | Its bundle is assigned to profiles like any other; `init` runs the companions to learn which bundles they offer | Into every run, past the profiles | A profile then shows everything that a run is given |
| The name of a companion's bundle | Computed: `bin-companion-{binary-name}` | The companion names it; one reserved bundle for all | Nothing to agree on, and unlikely to meet another bundle's name |
| Where that bundle is kept | Nowhere: it is asked of the program each time it is needed | A copy, renewed at a launch | It always fits the installed program. Accepted: an update that adds a hook brings it unseen; without the program there is no bundle |
| What it brings | Everything it holds, hooks and servers too, each shown in the role, which can leave any out | Guidance only | Registering a companion is the consent |
| A written or pulled bundle whose name begins with `bin-companion-` | Refused | Allowed | It could pass for a companion's and bring hooks. Accepted: whoever uses such a name must change it |
| The bundle of a program named `ctxloom-companion-<name>` | `bin-companion-<name>` | The full program name | The word stands there once |

## Open Questions & Future Decisions
1. How do existing profiles get these bundles, so that their agents do not lose the guidance silently?
2. May an ordinary bundle bring an MCP server into a seat without the role naming it?
