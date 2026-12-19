---
name: handforge-author-challenge
description: Write one handforge challenge package (brief, guide, hints, review, diagrams, checks, starter) from its planned catalog entry, plus its reference solution in the private handforge-reference checkout, and loop on `handforge author gate --local` until every gate passes. Use only in the content pipeline (content-author.yml) or when a maintainer explicitly asks to author or revise a named challenge. Never print challenge content.
license: MIT OR Apache-2.0
metadata:
  author: handforge
  version: "1.0"
---

# Author a handforge challenge

You write one challenge of the handforge curriculum: a week-long "build your own X" project that a human solves **by hand**. The maintainer who runs this is also a learner, so the content you write must stay unseen. This skill is the one narrow exception in `AGENTS.md` that lets an agent write a reference solution, and only in the private `handforge-reference` checkout.

## Hard rules

1. **Never print content.** Don't paste or summarize brief, guide, hint, check, review or reference text in chat, commit messages, pull requests, issues or your final message. Report file names, gate status lines and oracle counts only. Don't run `handforge author oracle --details` or `gate --details` in a session a maintainer is watching; read the check files you wrote instead.
2. **One challenge.** Write only the challenge you were given. It must be the next `planned` challenge in track order (`handforge author plan` names it), or a `ready` challenge you were asked to revise with an issue.
3. **Allowed paths.** Change only `curriculum/<track>/challenges/<id>/**`, and add (never change or remove) entries in `curriculum/<track>/topics.toml`. Don't touch `track.toml`, other challenges, `crates/`, `docs/`, `templates/`, `.github/`, `curriculum/pipeline.toml` or lint rules. The scope gate fails any other change and flags it for a maintainer.
4. **Catalog fields are fixed.** Keep `id`, `title`, `difficulty`, `kind`, `arc` and `real_world_system` exactly as the planned manifest has them, and the challenge's place in the track. Set `status = "ready"` when you're done.
5. **Reference code stays private.** Write the reference solution only in the `handforge-reference` checkout: `$HANDFORGE_REFERENCE`, else `../handforge-reference` next to this repository, at `<track id>/<challenge id>/`. Start every reference file with a comment containing `HANDFORGE-REFERENCE` (for example `// HANDFORGE-REFERENCE: <id>`). Never write solution code in this repository, and never in a learner's workspace or in a repository with a `.handforge-challenge.toml` file.
6. **Content explains, never implements.** Briefs, guides, hints, reviews and starters may contain types, traits, signatures, protocol data, usage examples and placeholders (`todo!()`, `unimplemented!()`, `throw new Error("todo")`) only. Prose, tables and figures must not spell out an implementation step by step.
7. **Don't game the gates.** Never weaken a check, the lint, the oracle or the starter to make a gate pass. If a gate is wrong, stop and say which gate and why, in one sentence without content.

## Read first

- The planned manifest `curriculum/<track>/challenges/<id>/challenge.toml`, and the challenge's week and tier in `track.toml`.
- For arc parts: the earlier parts' packages and their reference solutions. Each part builds on the earlier ones, and its starter continues from them.
- `docs/authoring.md`: package layout, section templates, figures, hints, the oracle policy and every lint rule.
- `docs/check-dsl.md`: the check format. Run `handforge author capabilities` to see which harness kinds exist.
- `docs/authoring-rubric.md`: how the independent review will grade your work.
- Two or three `ready` challenges of nearby difficulty, to match tone, size and depth.

## Procedure

1. **Branches.** Work on `content/<id>` in this repository and on the same branch name in the reference checkout (`content/<id>-fix-<n>` for a revision of issue `n`).
2. **Shape the week.** Choose 3–6 milestones: core first, then stretch. Core work should fit `hours.core` for the difficulty (about 6–10 hours at difficulty 1–2, 10–16 at 3–5). In tiers 1–2, performance milestones are stretch. Use only the harness kinds the catalog declares.
3. **Manifest.** Add `hours`, `languages.rust` (`build`, `run`, optional `bin`, and `deps` with a policy and a reason), the `[[milestones]]`, the `oracle` and `bench` if needed. Prefer an external oracle when a widely available implementation of the same protocol or format exists (`jq`, `grep -E`, `gzip`, `redis-server`, `memcached`, `nginx`); otherwise use `{ kind = "reference" }`. Add topics to `topics.toml` only when the taxonomy lacks them.
4. **Brief.** Follow the brief template: the story, what to build, an architecture figure, topics covered, at least two real production uses with sources, requirements, examples, milestones, constraints, stretch goals, the interview angle and further reading.
5. **Checks.** Write `checks/<milestone>.toml` for every milestone. Each case says what it verifies (`explains`) and which guide section to reread (`guide`). Keep fixtures in `fixtures/` and deterministic. Every example in the brief and guide must agree with the checks.
6. **Reference solution** (when the oracle needs it). Write it in the reference checkout, as a project a learner could have written, within the dependency policy. Run `handforge author oracle <id>` until every core case passes.
7. **Starter.** Under `starters/rust/` (and other languages the manifest lists): a compiling skeleton with module layout, types and signatures, and placeholder bodies only. Use `{{challenge}}` and `{{title}}` where the learner's names go. It must build, and every core milestone must fail at least one check against it.
8. **Guide.** One section per milestone, each with concepts, a design sketch (a figure), step-by-step direction that leaves the design and the code to the learner, pitfalls and how to verify.
9. **Hints.** One to three per core milestone in `hints/<milestone>-<n>.md`, from a nudge to a near-answer, never code.
10. **Review.** At least five spaced-repetition questions with answers in `review.md`.
11. **Diagrams.** Mermaid, Graphviz or Typst sources in `diagrams/`; run `handforge author diagrams curriculum/<track>/challenges/<id>` to write the SVGs next to them.
12. **Status.** Set `status = "ready"`.

## Gate loop

Run these from the repository root until they pass:

```console
$ handforge author lint curriculum/<track>/challenges/<id> --as-ready
$ handforge author oracle <id>
$ handforge author gate --local --challenge <id>
```

`author gate --local` runs every gate the pull request will face: scope, harness, lint at ready, oracle, starter, render and bundle. Fix what each problem line names, then run it again. In `--local` runs, a gate whose tool is missing is skipped; in CI it fails, so say which tool was missing.

If review issues come back from the independent review (a file of issues), address every one of them, run the gate loop again, and don't quote the issues back.

## Finish

- Commit in this repository with a structural message such as `content: author <id>` or `content: revise <id> (#<n>)`, and in the reference checkout on the same branch. Push only when the workflow or the maintainer asks.
- Your final message lists the files you created or changed (paths only), the gate summary lines, and the oracle counts. Nothing else.
