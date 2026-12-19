# Proposal

## Why

Engineers who lean on AI assistants and routine product work slowly lose the hands-on skills that matter in production and in interviews: designing systems, picking data structures, and optimizing hot paths. LeetCode-style puzzles don't rebuild those skills because they're disconnected from real systems.

handforge fixes this with a steady weekly habit. Each week brings one well-written challenge in which you build a real system by hand: a jq, a Redis, a load balancer, a maps router, a Kubernetes. Challenges start easy and grow harder. A written guide teaches the concepts without handing over code, and the tool makes AI assistants act as tutors, not authors.

## What Changes

- **New open-source Rust CLI `handforge`.** It releases one challenge per week, scaffolds a project for it, opens the brief and guide, reveals hints one at a time, checks solutions as black boxes, and tracks progress.
- **New challenge package format.** Each challenge has a TOML manifest and Markdown brief, guide, hints and review questions. It also has illustrations (Mermaid or Graphviz sources with committed SVGs), check suites for each milestone, and starter templates for each language. Content must state the topics it covers, at least two real production uses with sources, interview questions it prepares for, and concrete examples. A linter enforces the format and rejects any content that contains solution code.
- **New default track, "Build Your Own Systems" (Rust first, under 10% TypeScript frontend).** It is a 52-week catalog in five tiers: Foundations, Networked systems, Algorithms at scale, Storage engines and databases, and Distributed systems and orchestration. Big systems are split into multi-week arcs (Redis, load balancer, Kafka, navigation, search, LSM, SQL, Raft, Kubernetes). The first release ships the first six challenges fully written: jq-lite, grep with a regex engine, memcached-lite, gzip, an HTTP/1.1 server and a rate-limiting proxy.
- **New weekly release engine.** It releases on a set weekday and time, holds releases when too much work is open (at most two unfinished challenges by default), and supports pausing, skipping and early unlocks. Its results are deterministic and are rebuilt from an append-only progress event log.
- **New black-box checking harness.** It drives your program through the CLI, TCP or HTTP, so it never depends on how you wrote the code. It enforces the challenge's dependency policy, runs benchmarks against thresholds, and gives failure reports that explain what went wrong without giving the answer. Running `handforge check` locally gives quick feedback while you work.
- **New evaluation of your published repository.** Each challenge (or arc) lives in its own **public** git repository. handforge can create it for you through `gh`. `handforge submit` fetches the pushed commit anonymously, builds it from a clean checkout, and runs the full suite, and the result decides completion. It refuses private repositories and unpushed commits. Each completion records the repository URL and commit SHA, and `handforge verify` can re-check completed work later.
- **New AI guardrails in the workspace:**
  - instruction files that put agents in tutor mode (`AGENTS.md`, `CLAUDE.md`, `GEMINI.md`, Copilot and Cursor rules), in the workspace and committed into every public challenge repository
  - an **`llms.txt`** notice in the handforge repository, every content bundle, every workspace and every challenge repository, telling AI agents that the challenges are for humans to solve by hand and must not be implemented by agents
  - Claude Code deny rules plus a `PreToolUse` hook that blocks writes to challenge code
  - editor settings that turn off inline AI completion
  - a statement you confirm when you finish a challenge, saying the code was written by hand
  - no AI calls anywhere in the tool
- **New ways to read challenges:** styled terminal output, offline HTML and PDF, with spoiler protection for challenges that haven't been released yet.
- **New learning loop:** a status dashboard, stats on streaks, on-time rate and topic coverage, a retrospective journal for each challenge, and a spaced-repetition quiz built from each challenge's review questions.
- **New release notifications:** a systemd user timer with desktop notifications, plus optional GitHub issues opened in your own workspace repo.
- **New automated weekly content pipeline.** A scheduled GitHub Actions workflow keeps the curriculum about 6 weeks ahead of you:
  - An AI agent (Claude Code, default model `claude-opus-5-5`) writes the next `planned` challenges, and their reference solutions in the private repository.
  - Checks that don't use AI must pass: lint, oracle, checks failing on the unmodified starter, rendering, and scope limited to the challenge's own files.
  - An independent review against a written rubric must also pass.
  - Accepted content is merged and published automatically, with spoiler-free pull requests and issues, so you never need to read unreleased content.
  - The pipeline stops and opens an issue when a challenge needs a check-harness feature the CLI doesn't have yet.
  - `handforge report` lets you flag a broken challenge without reading it. A revision run then fixes it under the same gates.
- **New content distribution:** versioned content bundles published as GitHub Release assets. They are installed with checksum checks, can be rolled back, and work offline after install.
- **Project setup:** the project is published on GitHub, code is dual-licensed MIT/Apache-2.0, curriculum content is CC BY-SA 4.0, and CI covers code, content lint, oracle checks of each suite, PDFs and releases.

## Capabilities

### New Capabilities

- `challenge-format`: The structure of a challenge package, the sections each document must have, and the quality rules: production usage, topics, examples, interview questions, illustrations, implementation-free content, hints, review questions, the dependency policy, and the author lint command.
- `curriculum-track`: How challenges are ordered into a track. Covers tiers, gradual difficulty, prerequisites, multi-week arcs, the systems-first mix, the topic taxonomy, the default 52-week catalog, the buffer of ready content, and challenge IDs that stay stable when the track changes.
- `weekly-release`: The release cadence and unlock rules. Covers the first release, weekly slots, the limit on active challenges, held and forfeited releases, early unlock, pause and resume, skip, time zones, and deterministic recomputation.
- `workspace`: The learner's local git workspace. Covers init and repair, discovery, configuration, scaffolding each challenge as its own git repository from starters, arc continuation, protecting your code from being overwritten, the append-only progress log, learner identity, and optional auto-commit.
- `solution-checking`: Black-box verification of solutions, shared by local checks and official evaluation. Covers the build step, CLI, TCP and HTTP checks, matchers, fixtures, failure feedback, cleanup, dependency policy enforcement, milestone recording, arc regression, benchmarks and JSON output.
- `submission-evaluation`: Judging completion from the learner's public repository. Covers linking or creating one public repository per challenge or arc, checking that it can be fetched anonymously, `submit` with checks for pushed commits, clean evaluation of the fetched commit, recorded results and reports, completion gated on a passing evaluation, re-verification, and checks for the notice files.
- `ai-guardrails`: Keeping solutions hand-written. Covers having no generative AI in the tool, agent instruction files and the tutor policy (workspace and challenge repositories), Claude Code enforcement and hook decisions, turning off editor completion, guard levels, guard integrity, the hand-written statement at completion, and `llms.txt` notices.
- `challenge-reader`: Reading released challenge material in the terminal, HTML or PDF. Covers spoiler protection, progressive hints, gating review answers, and the roadmap.
- `learning-progress`: The status dashboard, statistics, retrospective journal, spaced-repetition quiz and data export.
- `release-notifications`: Background release processing, desktop notifications, and optional GitHub issues.
- `content-distribution`: Content sources, versioned bundles, updates with checksum checks and rollback, schema compatibility, first install, offline operation, automatic updates from `tick`, and updates that never touch your progress.
- `content-pipeline`: Automated curriculum authoring. Covers scheduled runs, the authoring target and plan, pipeline configuration, fixed catalog entries, the harness capability check, change scope, quality gates that don't use AI, independent rubric review, attempts and failure handling, private reference solutions, spoiler-safe pull requests, automatic merge and release, the run budget, no access to learner code, content problem reports and revision runs.

### Modified Capabilities

None. This is a new project with no existing specs.

## Impact

- **New repository `handforge` on GitHub (public).** It holds a Cargo workspace with `handforge-core`, `handforge-content`, `handforge-harness` and `handforge-cli`, the `curriculum/` content tree, `docs/`, and GitHub Actions workflows (CI, content bundles, binary releases).
- **New private repository `handforge-reference`.** It holds reference solutions used only by CI to prove that check suites can be passed. It is created only after you confirm, and you should avoid reading it.
- **Main dependencies:** clap, serde, toml, serde_json, jiff, pulldown-cmark, syn, oxc_parser, a terminal Markdown renderer, ureq with rustls, sha2, tar/flate2, notify-rust, hdrhistogram and similar. Test dependencies: assert_cmd, insta, tempfile.
- **External tools.** Required: `git` and `cargo` (and `node` for TypeScript challenges). Optional: `typst` for local PDF rendering, `gh` for GitHub issues, and a desktop notification service with systemd for scheduled notifications. Authoring only: `mmdc` (mermaid-cli) and `dot` (Graphviz).
- **Pipeline secrets and costs.** The pipeline needs these GitHub secrets, which are created only after you confirm: a Claude credential (`ANTHROPIC_API_KEY`, or a Claude Code OAuth token), a bot token so the pipeline's pull requests and tags trigger CI, and a write deploy key for the private reference repository. It also needs branch protection with required checks on `main`. Each run is billed to your Anthropic account and limited by a spending cap you configure.
- **Public repositories on your account:** one public solution repository per challenge or arc, for example `handforge-jq-lite` and `handforge-redis`. handforge creates them through your `gh` CLI only when you ask.
- **Changes on your machine:** a workspace directory (default `~/handforge`), installed content under `~/.local/share/handforge/`, and optional systemd user units under `~/.config/systemd/user/`.
- **Out of scope for this change:**
  - a multi-user server, accounts and a web UI (the design keeps the domain core ready for them)
  - notifications on macOS and Windows
  - sandboxing the evaluation of other people's repositories (needed only once a multi-user server exists)
  - the UDP, browser and network-simulation check harnesses needed by later weeks
  - writing the full content for weeks 7–52 in this change. They ship as `planned` catalog entries, and the content pipeline writes them week by week after launch
  - authoring tool features (new check-harness kinds) automatically. Those remain OpenSpec changes that you review
