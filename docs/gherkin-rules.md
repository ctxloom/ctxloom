# Requirements are Gherkin rules

A requirement of ctxloom is one `Rule:` in a feature file (`crates/root/bin/ctxloom-acceptance/features/`). Where the
`linked-intent-dev` skill says EARS spec, spec line or `{node}-specs.md`, read `Rule:`; no specs file is written. The
skill's advice on wording, scope and stable IDs holds.

Where a rule exists, it wins over any README, design document, ruling or comment that says the same thing. The commit
that adds a rule deletes what it replaces. A commit that puts existing scenarios under rules leaves fewer words than it
found.

## One requirement, one rule

```gherkin
  @SESSION-CLOSE-001
  Rule: When a session is closed, its children are closed with it

    A child whose owner is gone has nobody to report to. What happens to its files is another rule's.

    # new: the owner's close reaches a grandchild
    Scenario: ...
```

- **The title is the requirement.** One behaviour, one sentence, in the user's words: "When ..., ...", "While ..., ...",
  "If ..., then ...", or a plain statement when it always holds.
- **It says what, never how.** If a change of implementation would change the wording, it is too low. Commands, exit
  codes and messages a user meets are what, not how.
- **A rule is what the owner would say aloud**, not each case of it. Several scenarios usually share one.
- **The ID is a tag on the rule**, `@<AREA>-<NNN>`. The area begins with the prefix of a part under `docs/intent/`. An ID
  is never renumbered or used again.
- **The text beneath** says why, and what the rule does not cover. It adds no requirement.
- **The scenarios are examples that pin the rule**: the fewest that do, and at least one. Prefer a row or a merge to a
  new scenario. A new one starts with a `# new: <why>` comment, which the feature lint asks for.

- **A feature file is standard Gherkin**: the official parser reads it, and tags only select.
- **A scenario sets up its own world.** A value that a setting decides is set by the scenario and shown, with `<name>` and an
  `Examples:` table; it is not read from the environment, and not assumed. The table uses values other than ctxloom's own, so
  that a number fixed in the code fails. What ctxloom uses unless changed is stated by one scenario, once. An exit code is named by
  its meaning, not by its number.
- **An interchangeable part is named as the part, not as one kind of it**: the bus, a child, a container. The suite is run once with
  each kind that ctxloom has an adapter for, and the tags `@every-agent`, `@every-bus`, `@every-container-runtime` and `@every-proxy` select what
  belongs to such a run, so a new adapter is tested without a new scenario. Where kinds differ, name the ability and not the product. An ability that a kind claims is
  tested on that kind.

## What today's sources prove

Today's code, features, documents and design notes say what ctxloom **is**. They do not say what the owner decided: much
of it was designed by an LLM where the owner had not said enough. So:

- For what ctxloom does today, read the code; it wins over any document about it.
- For what ctxloom should do, only the owner's word counts: what they said, or their answer to a question that put the
  matter plainly. A feature, a comment that says "ruling" or a line that says "accepted cost" is a reason to ask.
- A design marks `[inferred]`, as the skill does, whatever the owner has not confirmed; a
  part is approved only when no mark is left in it. A decision goes into the Decisions &
  Alternatives table of the design that owns it, and what is not decided into its Open Questions. No log of rulings is kept beside
  the designs; git has the history.
- Where the owner's word is thin, say so and ask; do not fill the gap in silence.
- **Goals and rules are drawn from the owner, one at a time**, and written from the answers: one matter in each question,
  with a note of what exists today and an example of what each answer would lead to. What exists is probably right; the
  question is there to find where it is not. A finished draft handed over for approval is not enough; what
  the owner does not notice in it passes for their decision.

## Existing rules and scenarios

- They keep today's behaviour from breaking by accident until their part is converted. They do not decide what the part
  should do.
- **Converting a part starts from its design, not from its scenarios.** Write the rules the design needs, then see which
  existing rules and scenarios fit under them. Each one left over is merged, or proposed to the owner for removal with
  the code only it needs. Starting from the scenarios would carry the old design over.
- Before writing a rule, search for one that covers, limits or contradicts the behaviour. If it is the same requirement,
  add a scenario to that rule. Changing or removing what a rule says is the owner's decision: quote it and ask.
- **A `Rule:` takes every scenario below it until the next `Rule:`**, whatever the indentation. Scenarios under no rule
  stay at the top of the file.
- A rule stands once, in one file.

## Cucumber is the tracking

What is wanted, built and working is read from the features and their run, and written down nowhere else: no status in a
design, no index, no list of finished rules.

| State | How it shows |
|---|---|
| Wanted, not built | the rule, or a scenario of it, is tagged `@pending` |
| Being built | its scenarios run and fail, on a branch |
| Built | none of its scenarios is `@pending`, and all pass in `just test` |
| Deferred or withdrawn | there is no rule; the owner is told |

taskloom says who does what next. It does not say what ctxloom does.

## The levels agree

High-level design, part designs, rules, scenarios, tests and code say the same thing at every moment, each in its own detail.

- **A decision is carried to every level in the same change**, upward as well as downward. An answer given about a scenario may
  change a design, and even a goal. Search all levels for the words it touches, and for what it makes untrue.
- **Before each stop, compare the levels both ways**: each promise of a design has a rule or is an open question; each rule and scenario
  has its reason in a design; no two say different things. Show the owner what you found, with the stop.
- **Repair what is already decided, and say so. Ask about the rest.** A rule may not rest on a sentence marked `[inferred]`: get that
  sentence confirmed first.
- A level that is not written yet has its open point under "Open Questions & Future Decisions" of the design that will own it.

## Links

- Code cites the rule once, where the behaviour starts: `// @spec SESSION-CLOSE-001`, in place of a ruling or task name
  there. A unit test cites a rule only when no scenario pins it.
- Before work is called done, show the searches: each `@spec` ID is a tag on exactly one rule, and each rule has an ID
  and a scenario.

## At the stops

These three replace the skill's stops after each phase. The owner approves at each.

1. **Design and rules**: the design, each rule's title and reason, one line for each planned scenario.
2. **Scenarios and tests**, in full, failing for the right reason. Their assertions then change only with the owner's
   agreement.
3. **Code.**

Two reviews come before the first stop, each by a reader who did not write the design:

- **A blind reader** gets only the titles and texts of the new rules and of the others in their area, and lists every
  second reading and every conflict. This is the skill's edge audit.
- **An adversarial reviewer** gets the design, the rules, the owner's answers and the code, and tries to break them: an
  unmarked claim the owner never made, a crash or a race that
  breaks a promise, a rule no scenario would catch being broken, a claim about the code that is false, a part that could
  be left out. The skill has no such step; this one is ours.

The adversarial reviewer comes again before the third stop, with the code. The owner is shown every finding that stands,
with the proposed fix, and is told how many were rejected and why. A review that finds nothing says where it looked
hardest.
