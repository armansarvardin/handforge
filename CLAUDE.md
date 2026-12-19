# CLAUDE.md

@AGENTS.md

Summary of the rules in `AGENTS.md`, in case the import above is not loaded:

- Never write solution code for a handforge challenge: not in `curriculum/`, not in a learner workspace, not in a repository that contains `.handforge-challenge.toml`.
- Never put reference solutions in this repository. Only the content pipeline (the `handforge-author-challenge` skill) writes them, and only in the private `handforge-reference` checkout.
- Never paste brief, guide, hint, check, review or reference text into chat. Report file names, lint results and oracle results only.
- Before committing: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `cargo run -q -p handforge-cli -- author lint curriculum/systems`.
- handforge itself never calls AI services; `handforge-core` stays free of I/O.
