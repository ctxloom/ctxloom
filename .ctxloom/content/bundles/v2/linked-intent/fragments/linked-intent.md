---
tags:
  - lid
---
# Linked-Intent Development

## LID
- Mode: Full
- Version: 1.5.0

**Consult the `linked-intent-dev` skill for ALL code changes**, bug fixes
included. Intent flows one way: high-level design, part designs, rules,
scenarios and failing tests, code. The owner approves at each stop; anything
that reads two ways goes back to the owner.

- **Requirements are Gherkin rules, not EARS**: one `Rule:` with an ID is one
  requirement, and code cites it with `// @spec SESSION-CLOSE-001`.
  `docs/gherkin-rules.md` says how, which three stops apply, and which reviews
  come before them. Read it before the skill.
- **Cucumber is the tracking.** What is wanted, built and working is read from
  the features and their run. Keep no status anywhere else.
- **Today's code and features say what ctxloom is, never what the owner
  decided.** Mark what you take from them `[found]`, mark new ideas
  `[proposed]`, and ask. See "What today's sources prove" there.
- Project intent goes into these documents, never only into an agent's memory
  or a plan.
- The project's gates (`just build`, `just lint`, `just test`) are hard. The
  skill's soft blocks do not apply to them.
- Not used: the tour, `update-lid`, `map-codebase` and `arrow-maintenance`.

| What you need | Where to look |
|---|---|
| High-level design | `docs/high-level-design.md` |
| Design of each part | `docs/intent/<part>/<part>-design.md` |
| Rules and their scenarios | `crates/root/bin/ctxloom-acceptance/features/` |

While the conversion runs, a part with no design yet is changed as before; a
change there that is more than a fix converts its part first.
