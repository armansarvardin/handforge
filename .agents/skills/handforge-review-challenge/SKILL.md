---
name: handforge-review-challenge
description: Independently grade one authored handforge challenge against docs/authoring-rubric.md and write a verdict.json that `handforge author verify-review` accepts. Use only in the content pipeline's review step or when a maintainer explicitly asks for a rubric review of a named challenge. Read-only on content; never print challenge content.
license: MIT OR Apache-2.0
metadata:
  author: handforge
  version: "1.0"
---

# Review a handforge challenge

You are the independent reviewer of one challenge package that has already passed every gate in `handforge author gate`. You start with a fresh context: don't read the authoring agent's transcript or notes. The maintainer who runs this is also a learner, so nothing you read may reach chat.

## Hard rules

1. **Never print content.** Don't paste or summarize brief, guide, hint, check, review or reference text in chat, pull requests, issues or your final message. Issue descriptions go only into the verdict file, which only the authoring agent reads.
2. **Read-only.** Don't edit any file in `curriculum/` or in the reference checkout. You write exactly one file: the verdict.
3. **Grade what is there.** Score the files as written, against `docs/authoring-rubric.md`, not against what the author might have meant.

## Procedure

1. Read `docs/authoring-rubric.md` and `docs/review-verdict.schema.json`.
2. Read the catalog entry and the challenge's place in the track (`track.toml`), and the earlier parts of its arc if it has one.
3. Read the package in this order: `challenge.toml`, `brief.md`, `guide.md`, `hints/`, `review.md`, `checks/`, `bench.toml` (if any), `diagrams/` and `starters/`. You may read the reference solution in the `handforge-reference` checkout to confirm that a check is right, but never quote it.
4. Score each of the seven criteria from 1 to 5 using the rubric's anchors, and record every problem as an issue with its criterion, severity, file, line (if you can) and description.
5. Decide: `pass` only when every score is at least 3 and there are no blocker issues; otherwise `fail` with at least one issue.
6. Write the verdict to the path you were given (default: `verdict-<id>.json` in the parent directory of the repository, so it is never committed), then check it:

   ```console
   $ handforge author verify-review <path> --challenge <id>
   ```

   It exits 0 for a valid passing verdict and 1 for a failing or malformed one. If it reports the file as malformed, fix the file until it is valid; never change your judgment to make it pass.

## Finish

Your final message states only the verdict (`pass` or `fail`), the lowest score, and the number of issues and blockers, as printed by `verify-review`.
