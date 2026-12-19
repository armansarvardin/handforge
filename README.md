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

## Status

🚧 **Specification phase.** The full spec is in [`openspec/changes/add-handforge-mvp/`](openspec/changes/add-handforge-mvp/):

- [proposal](openspec/changes/add-handforge-mvp/proposal.md): why and what
- [specs](openspec/changes/add-handforge-mvp/specs/): behavior contracts for 11 capabilities
- [design](openspec/changes/add-handforge-mvp/design.md): architecture and the 52-week catalog
- [tasks](openspec/changes/add-handforge-mvp/tasks.md): the implementation plan

## License

Code: MIT OR Apache-2.0. Curriculum content: CC BY-SA 4.0. License files are added during implementation (task 1.2).
