# handforge

**Build real systems by hand, one week at a time.**

handforge is an open-source CLI that gives you one programming challenge every week. Challenges start easy and grow into production-scale systems: your own jq, grep, memcached, gzip, HTTP server, Redis, load balancer, Kafka, maps router, search engine, LSM storage engine, SQL database, Raft and Kubernetes.

## Why

Engineers who lean on AI assistants and routine product work slowly lose the hands-on skills that matter in production and in interviews: designing systems, choosing data structures and optimizing hot paths. LeetCode-style puzzles don't rebuild those skills, because they're cut off from real systems. handforge gives you a steady weekly habit of building real systems yourself, with a guide that teaches the concepts but never hands you the code.

Every challenge comes with:

- **A brief.** It covers the story, requirements, concrete examples, the topics covered, how real companies use this in production, and the interview questions it prepares you for.
- **A step-by-step guide with illustrations.** It explains concepts, design sketches and pitfalls, and **never gives you solution code**. Read it in the terminal, as HTML or as a PDF.
- **Progressive hints** you unlock one at a time.
- **Black-box acceptance checks and benchmarks** for each milestone. Run them locally with `handforge check` for quick feedback.
- **Evaluation of your public repository.** Each challenge lives in its own public git repository. `handforge submit` fetches the commit you pushed, builds it from a clean checkout and runs the full suite. A challenge is complete only when your published code passes.
- **AI guardrails** in your workspace and in every challenge repository, including an [`llms.txt`](llms.txt) notice. AI assistants may explain and tutor, but they can't write your code.

The focus is systems design, algorithms and optimization, the skills that matter in production and in interviews. At least 90% of challenges are backend/systems work in Rust; a few are TypeScript frontends.

## Install

handforge runs on Linux and macOS (desktop notifications are Linux-only for now). You need `git`, plus the toolchain of the language you solve in (Rust for most challenges). `gh` is optional; `start --create-repo` uses it to create your public challenge repositories.

Prebuilt binaries for x86_64/aarch64 Linux and macOS are attached to each [CLI release](https://github.com/armansarvardin/handforge/releases/latest):

```sh
target=x86_64-unknown-linux-gnu   # or aarch64-unknown-linux-gnu, aarch64-apple-darwin, x86_64-apple-darwin
curl -fsSL "https://github.com/armansarvardin/handforge/releases/latest/download/handforge-$target.tar.gz" | tar -xz
install -Dm755 "handforge-$target/handforge" ~/.local/bin/handforge
handforge --version
```

Or build from source:

```sh
cargo install --locked --git https://github.com/armansarvardin/handforge handforge-cli
```

## Quickstart

```sh
handforge init --yes          # create ~/handforge and install the latest content release
handforge                     # status: what's active, what's next
handforge open                # read this week's brief (`open guide`, `--viewer html|pdf|markdown`)
handforge roadmap             # the whole track by tier, with projected release dates
handforge notify install      # optional: a systemd timer that announces each weekly release
```

### The weekly loop

```sh
handforge start --create-repo # scaffold the challenge as its own public git repository
cd ~/handforge/challenges/01-*
# … write the code yourself …
handforge check               # run the milestone checks locally (`check --all` for every milestone)
handforge hint                # stuck? reveal the next hint for your current milestone
git push -u origin HEAD       # publish your work (afterwards plain `git push`)
handforge submit              # evaluate the pushed commit from a clean checkout (`--push` pushes first)
handforge complete            # record completion, the hand-written statement and a retro
```

And from time to time:

```sh
handforge verify --all        # re-evaluate completed work against the installed checks
handforge quiz                # spaced-repetition review of completed challenges
handforge stats               # on-time rate, streaks, hand-written completions, coverage
handforge export --json       # your full progress as versioned JSON, for backup
handforge update              # install new content now (`tick` does it on its own once a day)
```

`update` reads the release list anonymously. If GitHub answers 403 because the anonymous rate limit ran out (common on shared networks), wait or export `GITHUB_TOKEN` (or `GH_TOKEN`); handforge sends it only to that one API call and never stores it.

### Why challenge repositories must be public

A challenge counts as complete only when the code you published passes. `handforge submit` fetches your repository **anonymously** from a clean checkout, builds it and runs the full suite, so handforge never needs or stores a GitHub token. That only works for public repositories: a private one answers 401 and `submit` tells you so. Public repositories also make your work a portfolio.

Already have a repository? `handforge repo link <url> [--path <dir>]` links it (SSH URLs are checked as HTTPS), and `handforge repo status --check` shows what is linked. `handforge repo guard` restores the `llms.txt` and agent notices that tell AI agents the code is human-only.

### Schedule

A new challenge unlocks every Monday at 09:00 in your time zone. At most two challenges are active at a time, so missed weeks never pile up. `handforge pause`, `skip` and `next --early` adjust the schedule. `handforge notify install` adds a systemd user timer that runs `handforge tick` hourly: it installs new content and sends a desktop notification for each weekly release.

## AI policy

handforge exists so that **a human writes every line of each solution**.

- The tool itself never calls an AI service.
- Your workspace and every challenge repository contain `AGENTS.md`, `CLAUDE.md`, `GEMINI.md`, Copilot and Cursor instructions and an [`llms.txt`](llms.txt) notice. They put AI assistants in tutor mode: they may explain concepts, errors and trade-offs, but not write challenge code. `llms.txt` is the convention agents look for at the root of a repository; this repository has one too, which tells agents not to implement the challenges.
- In Claude Code, deny rules and a `PreToolUse` hook (`handforge guard hook`) block writes to challenge code.
- Editor settings turn off inline AI completion in VS Code, Zed and Neovim.
- When you complete a challenge you state whether the code was written by hand, and stats count hand-written completions separately.
- `guard = "tutor"` (default), `"strict"` or `"off"` in `handforge.toml` picks the level, and `handforge guard install` applies it. `handforge status` shows the guard state on every run, and `handforge guard status` and `handforge doctor` report missing or edited guard files.

These guardrails are a commitment device, not security. See [`docs/guardrails.md`](docs/guardrails.md).

## Where the weekly challenges come from

The 52-week catalog (titles, topics and prerequisites) is public in `curriculum/systems/`. A scheduled GitHub Actions pipeline writes the challenges themselves, in catalog order, about six weeks ahead of you. It runs Claude Code headless with a repository skill. Each challenge must pass gates that use no AI: lint, a reference solution that passes every check, starter code that fails them, rendering and a bundle dry run. A separate AI review against a written rubric must also pass. Then the challenge merges and ships as a content release, which `handforge tick` installs on its own. Pull requests, issues and logs never show challenge text, so you can follow along without spoilers. Reference solutions stay in a private repository. If something is broken, `handforge report` files a spoiler-free issue that triggers a revision run. See [`docs/content-pipeline.md`](docs/content-pipeline.md) for how it works and how to set it up.

Tip: set GitHub notifications for this repository to **Issues and Releases** only, so pull request diffs never reach your inbox.

## Status

The CLI is usable end to end (v0.1.0). The content pipeline is being switched on: until it has written the first challenges, `handforge init` installs the catalog and reports that no challenge is ready yet, and `handforge tick` picks the challenges up as they are published. The full spec is in [`openspec/changes/add-handforge-mvp/`](openspec/changes/add-handforge-mvp/):

- [proposal](openspec/changes/add-handforge-mvp/proposal.md): why and what
- [specs](openspec/changes/add-handforge-mvp/specs/): behavior contracts for 12 capabilities, including the automated content pipeline
- [design](openspec/changes/add-handforge-mvp/design.md): architecture and the 52-week catalog
- [tasks](openspec/changes/add-handforge-mvp/tasks.md): the implementation plan

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) and the [Code of Conduct](CODE_OF_CONDUCT.md).

## License

- Code: [MIT](LICENSE-MIT) OR [Apache-2.0](LICENSE-APACHE), at your option.
- Curriculum content in `curriculum/`: [CC BY-SA 4.0](curriculum/LICENSE).
