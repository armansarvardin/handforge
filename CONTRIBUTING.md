# Contributing to handforge

Thanks for helping. handforge has two parts, and they have different rules.

## The tool (`crates/`, `templates/`, `docs/`, `.github/`)

The tool is ordinary open-source Rust. Pull requests are welcome.

- The workspace is pinned to stable Rust in `rust-toolchain.toml`. Before you push, run:

  ```sh
  cargo fmt --all
  cargo clippy --workspace --all-targets -- -D warnings
  cargo test --workspace
  cargo run -q -p handforge-cli -- author lint curriculum/systems
  ```

- `handforge-core` holds the domain model and must stay free of I/O (no files, network, processes or clock reads). Put I/O in the CLI adapters behind the ports in `handforge-core::ports`.
- handforge must never call an AI or LLM service. Hints, feedback and explanations are written in advance.
- Larger changes start as an [OpenSpec](https://github.com/Fission-AI/OpenSpec) change in `openspec/changes/`. Changes to the check harness (new probes, new harness kinds such as UDP) always go through an OpenSpec change.

## The curriculum (`curriculum/`)

The curriculum is CC BY-SA 4.0 (see `curriculum/LICENSE`). It follows strict rules, because it is the learner's homework:

- **No solution code.** Briefs, guides, hints, review answers and starters contain only types, signatures, protocol data and placeholders (`todo!()`, `unimplemented!()`, `throw new Error("todo")`). `handforge author lint` rejects anything else.
- **No reference solutions in this repository.** Reference solutions live in a separate private repository and are used only by CI to prove the checks can be passed.
- **Don't spoil.** Don't paste guide, hint, check or reference text into issues, pull request descriptions or chat. Refer to challenges by id and milestone.
- Follow `docs/authoring.md`. Every lint rule id has a section there.

New challenges are written by the content pipeline (see `docs/content-pipeline.md`), and they pass the same gates as hand-written ones.

## Reporting problems

- Bugs in the tool: open an issue with the command, the output and `handforge --version`.
- A broken challenge: run `handforge report <id> --milestone <m> "what went wrong"`. The issue it opens contains only the id, milestone, content version and your words, so nobody gets spoiled.

## Code of conduct

Everyone taking part follows the [Code of Conduct](CODE_OF_CONDUCT.md).

## License

By contributing, you agree that your code contributions are dual-licensed under MIT OR Apache-2.0, and your curriculum contributions are licensed under CC BY-SA 4.0.
