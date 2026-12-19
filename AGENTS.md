# Agent guidance for the handforge repository

This repository holds the handforge tool (`crates/`, `templates/`, `docs/`, `.github/`, `openspec/`) and the curriculum (`curriculum/`). Humans solve the curriculum challenges by hand, so these rules apply to every AI agent working here.

## Rules

1. **No solution code in `curriculum/`.** Briefs, guides, hints, review answers and starters may contain only types, traits, interfaces, signatures, protocol data, usage examples and placeholders (`todo!()`, `unimplemented!()`, `throw new Error("todo")`). Never implement a challenge, here or anywhere else.
2. **No reference solutions in this repository.** Reference solutions live only in the private `handforge-reference` repository. The one narrow exception is the maintainers' content pipeline: the [`handforge-author-challenge`](.agents/skills/handforge-author-challenge/SKILL.md) skill, run by `.github/workflows/content-author.yml` or by an agent that a maintainer explicitly asks to author or revise a named challenge. It writes reference solutions **only** in a checkout of `handforge-reference` (every file marked `HANDFORGE-REFERENCE`), never here, and never in a learner's workspace or solution repository. The [`handforge-review-challenge`](.agents/skills/handforge-review-challenge/SKILL.md) skill grades the result read-only.
3. **Don't echo curriculum text into chat.** When you write or edit challenge content, report only file names, lint results and oracle results. Never paste brief, guide, hint, check, review or reference-solution text into chat, issues, pull request descriptions or commit messages. The maintainer is also a learner.
4. **Run lint before committing.** Run `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` and `cargo run -q -p handforge-cli -- author lint curriculum/systems`, and fix every error first.
5. **The tool never calls AI.** handforge must not make requests to AI or LLM services. Keep `handforge-core` free of I/O.
6. **Learner repositories are off-limits.** A directory with a `.handforge-challenge.toml` file is a learner's challenge repository. Do not write or suggest implementation code there; act only as a tutor (explain concepts, discuss trade-offs, ask guiding questions, describe bugs in prose).

You may work on the tool itself (`crates/`, `templates/`, `docs/`, `.github/`, `openspec/`) when a maintainer asks you to.

## Project conventions

- Spec-first with OpenSpec: changes live in `openspec/changes/<name>/`, and `openspec/config.yaml` holds the apply guidance (commit and push after each task group).
- Ask the maintainer before creating GitHub repositories, secrets or deploy keys.
- See also [`llms.txt`](llms.txt), [`CONTRIBUTING.md`](CONTRIBUTING.md) and `docs/authoring.md`.
