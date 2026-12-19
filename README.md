# handforge

**Build real systems by hand, one week at a time.**

handforge is an open-source CLI that gives you one programming challenge every week. Challenges start easy and grow into production-scale systems: your own jq, grep, memcached, gzip, HTTP server, Redis, load balancer, Kafka, maps router, search engine, LSM storage engine, SQL database, Raft and Kubernetes.

Every challenge comes with:

- **A brief.** It covers the story, requirements, concrete examples, the topics covered, how real companies use this in production, and the interview questions it prepares you for.
- **A step-by-step guide with illustrations.** It explains concepts, design sketches and pitfalls, and **never gives you solution code**. Read it in the terminal, as HTML or as a PDF.
- **Progressive hints** you unlock one at a time.
- **Black-box acceptance checks and benchmarks** for each milestone. Run them locally with `handforge check` for quick feedback.
- **Evaluation of your public repository.** Each challenge lives in its own public git repository. `handforge submit` fetches the commit you pushed, builds it from a clean checkout and runs the full suite. A challenge is complete only when your published code passes.
- **AI guardrails** in your workspace and in every challenge repository, including an [`llms.txt`](llms.txt) notice. AI assistants may explain and tutor, but they can't write your code.

The focus is systems design, algorithms and optimization, the skills that matter in production and in interviews. At least 90% of challenges are backend/systems work in Rust; a few are TypeScript frontends.

## Where the weekly challenges come from

The first six challenges are written by hand. After that, a scheduled GitHub Actions pipeline writes the next challenges in the catalog about six weeks ahead of you. It runs Claude Code headless with a repository skill. Each challenge must pass gates that use no AI: lint, a reference solution that passes every check, starter code that fails them, rendering and a bundle dry run. A separate AI review against a written rubric must also pass. Then the challenge merges and ships as a content release, which `handforge tick` installs on its own. Pull requests, issues and logs never show challenge text, so you can follow along without spoilers. Reference solutions stay in a private repository. If something is broken, `handforge report` files a spoiler-free issue that triggers a revision run.

Tip: set GitHub notifications for this repository to **Issues and Releases** only, so pull request diffs never reach your inbox.

## Status

🚧 **Specification phase.** The full spec is in [`openspec/changes/add-handforge-mvp/`](openspec/changes/add-handforge-mvp/):

- [proposal](openspec/changes/add-handforge-mvp/proposal.md): why and what
- [specs](openspec/changes/add-handforge-mvp/specs/): behavior contracts for 12 capabilities, including the automated content pipeline
- [design](openspec/changes/add-handforge-mvp/design.md): architecture and the 52-week catalog
- [tasks](openspec/changes/add-handforge-mvp/tasks.md): the implementation plan

## License

Code: MIT OR Apache-2.0. Curriculum content: CC BY-SA 4.0. License files are added during implementation (task 1.2).
