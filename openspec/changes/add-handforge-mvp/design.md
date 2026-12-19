# Design

## Context

This is a new project: an empty repository with OpenSpec set up. The motivation is in `proposal.md`, and the required behavior is in `specs/` (12 capabilities). These constraints shape the design:

- **Single user first, multi-user later.** The first user runs everything locally on Linux (Omarchy/Arch with Hyprland, systemd and the mako notification daemon). The design must not block a future server with accounts.
- **Rust for the tool and as the main learner language.** TypeScript is only for the few frontend challenges.
- **Open source on GitHub.** The curriculum is published in the same public repository as the tool, so spoiler protection works on trust plus tooling. It is not secret.
- **The tool must contain no AI**, and the content must contain no solutions. An automated pipeline (D20) will have an AI agent write the curriculum, and the learner must never read it ahead of time, so the format, lint rules and gates have to enforce quality on their own.
- **The learner gives about 6–10 hours a week**, mostly evenings and weekends. Core milestones target about 6 hours, and stretch goals add 3–5 more.

## Goals / Non-Goals

**Goals:**

- A single static `handforge` binary that runs offline after content is installed. It has a pure domain core with no I/O, adapters around that core, and deterministic, testable time handling.
- A content format with strict rules, so agent-written content can't drift below the quality bar.
- One black-box harness that covers CLI, TCP and HTTP challenges for both Rust and TypeScript solutions.
- AI guardrails in several layers, with real enforcement in Claude Code (the user's main agent) and policy files for the other agents.
- Content published separately from the binary, so new weeks can ship without a CLI release.

**Non-Goals:**

- A server, accounts, a web app, leaderboards or cohorts (see Migration Plan, phase 4).
- UDP, browser (Playwright) and network-simulation harnesses. They are first needed in weeks 12, 20 and 43, and each will be its own change before that week's content.
- Notification backends for macOS and Windows. The `Notifier` port keeps room for them.
- Detecting AI use by watching keystrokes, processes or pasting. It is invasive, easy to defeat, and noisy. The design relies on friction plus an honest statement instead.
- Embedding the Typst compiler in the binary. PDFs come prebuilt in the bundle.
- Sandboxing the evaluation of other people's repositories. Today handforge only evaluates the learner's own code on their own machine; a multi-user server will need a container or bubblewrap sandbox (D17).

## Decisions

### D1. Cargo workspace with a pure core (ports and adapters)

```
handforge/
├── Cargo.toml                 # workspace, edition 2024, rust-toolchain.toml pins stable
├── crates/
│   ├── handforge-core/        # domain only, no I/O: models, config schema, events,
│   │                          # release engine, derived progress, stats, Leitner scheduler
│   ├── handforge-content/     # load track/challenges, lint rules, Markdown → terminal/HTML/Typst,
│   │                          # bundle format
│   ├── handforge-harness/     # build runner, check DSL, CLI/TCP/HTTP executors, fixtures, bench
│   └── handforge-cli/         # `handforge` binary: commands, adapters (fs store, git, systemd,
│                              # D-Bus notifications, gh, HTTP downloads), templates
├── curriculum/systems/        # track.toml, topics.toml, challenges/<id>/…
├── templates/                 # typst template, retro template, guard file templates (include_str!)
├── docs/                      # architecture.md, authoring.md, check-dsl.md, guardrails.md
└── .github/workflows/         # ci.yml, content.yml, release.yml
```

The core defines these ports as traits: `Clock`, `ProgressStore`, `ContentSource`, `Notifier`, `IssueTracker` and `Vcs`. The CLI supplies the filesystem and OS adapters for them.

*Alternatives:*
- A single crate would be faster to start, but it would mix I/O into the release logic and make the future server reuse painful.
- A TypeScript or Node tool was rejected. The user prefers Rust, and a static binary has no runtime dependency.

### D2. Progress is an append-only, event-sourced JSONL log

`.handforge/progress.jsonl` holds one event per line (the example times are for a workspace set to UTC):

```json
{"v":1,"id":"01JH…","ts":"2027-01-02T10:00:00Z","learner":"lrn_01JH…","type":"challenge_unlocked","challenge":"jq-lite","at":"2027-01-02T10:00:00Z","reason":"init"}
{"v":1,"id":"01JH…","ts":"2027-01-11T09:02:13Z","learner":"lrn_01JH…","type":"release_processed","slot":"2027-01-11T09:00:00Z","outcome":"unlocked","challenge":"grep-regex"}
{"v":1,"id":"01JH…","ts":"…","learner":"…","type":"milestone_passed","challenge":"jq-lite","milestone":"m1","content_version":"0.1.0"}
{"v":1,"id":"01JH…","ts":"…","learner":"…","type":"hint_revealed","challenge":"jq-lite","milestone":"m2","hint":1}
{"v":1,"id":"01JH…","ts":"…","learner":"…","type":"challenge_completed","challenge":"jq-lite","ai_use":"none","pledge":true}
{"v":1,"id":"01JH…","ts":"…","learner":"…","type":"notification_sent","channel":"desktop","ref":"unlock:jq-lite"}
```

The other event types are `challenge_started`, `challenge_skipped`, `challenge_unskipped`, `early_unlock_requested`, `paused`, `resumed`, `quiz_graded`, `issue_opened`, `issue_closed`, `repo_linked`, `evaluation_recorded` (repository URL, path, full commit SHA, content version, outcome per milestone, bench results, verdict) and `verification_recorded`. A `milestone_passed` event from a local check carries `source: "local"`. An evaluation produces verified passes, which come from the `evaluation_recorded` event.

How the log is used:
- Derived state comes from replaying the log with a pure function.
- Each event's `id` is a ULID. It is used to deduplicate events that arrive from several machines or are synced to a server later.
- The workspace `.gitattributes` sets `progress.jsonl merge=union`, so working on two machines merges cleanly. Replay orders events by `(ts, id)`.
- Writes take an advisory file lock, append, and call `fsync`.

*Alternatives:*
- A mutable `state.toml` would make replay impossible and loses history.
- SQLite produces binary diffs in git and is overkill for about 1,000 events a year.

### D3. The release engine is a pure fold over slots

`handforge-core::release::advance(config, track, readiness, state, now) -> (Vec<Event>, State)` runs before every command, and on `tick`:

```pseudo
for slot in weekly_slots(tz, weekday, time, first = earliest_slot(init + 5 days), after = state.last_slot, until = now):
    if paused_at(slot):          emit release_processed(slot, paused);    continue
    if state.early_credit > 0:   state.early_credit -= 1; emit release_processed(slot, consumed_by_early); continue
    if state.held is set:        emit release_processed(slot, forfeited); continue
    next = next_in_track_order_not_yet_unlocked()
    if next is none:             emit release_processed(slot, track_complete)
    elif not ready(next):        state.held = content_not_ready; emit release_processed(slot, held)
    elif active < max_active:    emit challenge_unlocked(next, at = slot)
    else:                        state.held = at_limit; emit release_processed(slot, held)
then: if state.held and active < max_active and ready(next): emit challenge_unlocked(next, at = now)
```

Key points:
- Unlocks for past slots use the slot instant as `at`, so stats are the same however late the machine wakes up.
- Readiness depends on the installed content. Because every outcome is recorded as an event, the past never changes when content changes.
- `next --early` sets `early_credit = 1` (at most 1).
- Bonus challenges (challenges inserted before the learner's position) are not in "next in track order". They unlock only on request and count as active.

Time handling:
- `jiff` handles time zones. Slots are wall-clock times in an IANA zone, converted with jiff's default disambiguation, which is correct across DST.
- The `Clock` port reads `HANDFORGE_NOW` (RFC 3339) when it is set. Tests use it, and it is documented as a debugging aid only.

The same function also derives:
- **Streaks.** A release week is the span from one slot to the next. A week counts as a success if it has at least one completion. It is neutral if it was paused, or if nothing was active during it (for example, waiting for content). Otherwise it is a break.
- **On-time.** A challenge is on time if `completed_at - unlocked_at ≤ 7d`.

### D4. Content format: TOML manifests and Markdown with fixed headings

The layout follows the challenge-format spec. Here is an example manifest with illustrative values:

```toml
schema = 1
id = "http-server"
title = "Build your own HTTP/1.1 server"
status = "ready"
difficulty = 2
hours = { core = 6, stretch = 4 }
kind = "systems"
real_world_system = "nginx / hyper"
skill_areas = ["system-design", "performance"]
topics = ["networking/tcp", "protocols/http1", "concurrency/thread-pool"]
prerequisites = []
oracle = { kind = "reference" }          # or { kind = "external", command = "…" }

[languages.rust]
build = "cargo build --release --quiet"
run = "target/release/{bin}"
deps = { policy = "allowlist", allow = ["anyhow", "clap"], reason = "Parse HTTP yourself; no hyper/httparse/tokio." }

[[milestones]]
id = "m1"
title = "Accept connections and answer one request"
core = true
checks = "checks/m1.toml"
```

The documents follow these conventions:
- GitHub-flavored Markdown (tables, task lists, footnotes) plus GitHub alert callouts (`> [!NOTE]`, `> [!TIP]`, `> [!WARNING]`). They render on GitHub and are styled by our renderers.
- Hints live in `hints/<milestone>-<n>.md`.
- `review.md` uses `### Q<n>` headings, each with an `**Answer**` paragraph.
- Text figures are a `text` code block right after a `Figure:` caption line. They are meant for byte layouts and packet formats.

### D5. Lint rules for content

These rules live in `handforge-content`:
- Markdown is parsed with `pulldown-cmark` into a heading tree. Section and order rules run on that tree.
- Each rule has a stable id, such as `brief/missing-section` or `code/implementation`, and a severity. Draft challenges downgrade content-quality rules to warnings.
- **The implementation-free rule** applies to Rust blocks and starter files. They are parsed with `syn` (full feature set), and every `fn`, impl method and closure is visited. A body passes only if it is a single `todo!`/`unimplemented!` macro, optionally with a string message. Closures are not allowed at all. TypeScript blocks are parsed with `oxc_parser`, and a body passes only if it is a single `throw new Error("todo…")`. Blocks marked `text`, `pseudo`, `shell`, `console`, `json`, `toml`, `http` or `resp` are not parsed.
- The linter checks that links are well-formed. It does not fetch them; CI can run `lychee` separately on content PRs.
- A `docs/authoring.md` heading documents each rule id, and a unit test fails if a rule has no documentation.

*Alternative:* checking code blocks with regex heuristics. It was rejected because it misses implementations and flags valid signatures.

### D6. Check DSL: declarative TOML cases plus built-in probes

These are illustrative toy examples, not real challenge checks:

```toml
# checks/m1.toml (CLI challenge)
[[case]]
id = "identity-pretty-print"
explains = "Pretty-printing re-serializes the parsed tree with two-space indentation."
guide = "guide.md#milestone-1-parse-and-print"
args = ["."]
stdin = '{"a":[1,2]}'
expect = { stdout = { json = '{"a":[1,2]}' }, exit = 0 }
timeout_ms = 2000

# checks/m2.toml (server challenge)
[server]
args = ["--port", "{port}", "--root", "{fixtures}/www"]
ready_timeout_ms = 5000

[[case]]
id = "keep-alive-two-requests"
explains = "HTTP/1.1 connections are persistent unless the client says otherwise."
steps = [
  { connect = "c1" },
  { send = { conn = "c1", data = "GET /a.txt HTTP/1.1\r\nHost: t\r\n\r\n" } },
  { expect_http = { conn = "c1", status = 200, body = "A\n" } },
  { send = { conn = "c1", data = "GET /b.txt HTTP/1.1\r\nHost: t\r\n\r\n" } },
  { expect_http = { conn = "c1", status = 200, body = "B\n" } },
]

[[case]]
id = "parallel-clients"
probe = { name = "http.concurrent_get", clients = 64, requests_each = 50, path = "/a.txt" }
```

How the DSL works:
- **Steps:** `connect`, `send`, `send_hex`, `expect_bytes`, `expect_line`, `expect_http`, `http` (high-level request), `sleep_ms`, `close`, `expect_closed`, and `parallel` (a group of steps).
- **Matchers:** `exact`, `lines` (with `unordered`), `regex`, `json` and `bytes`.
- **Fixtures** are built-in fixture services (`echo_http`, `slow_http`, `static_files`) plus a fixture-files directory copied into the case's temporary directory.
- **Probes** are Rust functions compiled into the harness for logic the DSL can't express, such as concurrency, fuzzing, timing and protocol codecs (`resp`, `memcached-text`). Each probe takes parameters from TOML, so authors combine existing probes. A new probe needs a CLI release, and the content `schema` version protects compatibility.
- **Process handling.** Each case starts processes in their own process group (`setsid`). On timeout, Ctrl-C or the end of the case, the group gets `SIGTERM`, then `SIGKILL` after 500 ms. Ports come from binding `127.0.0.1:0`. Readiness is checked by polling TCP connects every 25 ms.
- **Benchmarks.** `bench.toml` declares workloads such as `{ probe = "http.load", clients = 32, duration_s = 10, threshold = { rps = 20000, p99_ms = 20 } }`. Latencies go into an `hdrhistogram`, and history is appended to `.handforge/bench/<challenge>.jsonl`. Thresholds are documented against a reference machine, and the learner tunes them with `bench.scale`.
- **The dependency policy** reads `cargo metadata --format-version 1 --no-deps` for Rust and `package.json` for TypeScript. Path dependencies that resolve inside the workspace's `challenges/` are always allowed.

*Alternatives:*
- Embedded scripting (Rhai or Lua) was deferred. It is more flexible but gives authors a second language and makes the sandbox harder.
- Per-challenge check crates compiled on the learner's machine were rejected. The first-run compile is slow, and they couple the checks to the learner's toolchain.

### D7. Rendering pipeline

All three renderers start from one parse with `pulldown-cmark`, with tables, footnotes, task lists and heading attributes turned on, plus a small pass that turns GitHub alert blockquotes into callouts.

- **Terminal.** A custom ANSI renderer uses `syntect` for code highlighting and pipes to `$PAGER` (default `less -R`). It honors `NO_COLOR`, and image figures become `Figure: <caption> → <abs path to svg>`.
- **HTML.** The output is one file with SVG diagrams inlined, an embedded CSS theme (light/dark through `prefers-color-scheme`), and a print stylesheet. It is cached in `.handforge/cache/html/` and opened with `xdg-open`.
- **PDF.** Markdown is converted to Typst markup by our own converter, which handles headings, lists, tables, code (`raw` blocks), images, links, callouts, footnotes and the title page. The result is compiled with the `typst` CLI using `templates/typst/challenge.typ`. The template has a cover page (title, week, difficulty, estimated hours, topics, real-world system), a running header, styled callouts, and a page break between brief and guide. CI installs `typst`, and learners get the prebuilt PDFs from the bundle.

*Alternatives:*
- pandoc adds a heavy dependency and makes styling harder to control.
- Headless Chromium printing is heavy and its output varies between runs.
- Embedding the `typst` crate makes builds much bigger. It can be revisited.

### D8. Diagrams

Diagram sources are Mermaid `.mmd` files (flows, sequences, state machines, architecture) and Graphviz `.dot` files (graphs, trees, data-structure snapshots). `handforge author diagrams` renders them to SVG with `mmdc` (mermaid-cli through `npx`) and `dot -Tsvg`. The SVGs are committed so they show up on GitHub, in HTML and in PDF. Byte-level layouts use captioned text figures. The lint rules are in the challenge-format spec, and CI re-renders the diagrams and warns if an SVG is out of date.

### D9. Content distribution

The content workflow runs on `content-v<semver>` tags:
1. Run `handforge author lint`.
2. Validate oracles.
3. Render the PDFs.
4. Run `handforge author bundle` to produce `handforge-content-<ver>.tar.gz`. It contains `manifest.json` (`{schema, version, files: {path: sha256}}`), plus a small `content-index.json` asset (`{version, schema}`).
5. Create a GitHub Release.

`handforge update` works like this:
- It lists releases through the GitHub REST API (unauthenticated, `ureq` with rustls) for the configured `content.repo`, which defaults to `armansarvardin/handforge` and can be changed for forks.
- It picks the highest version whose schema is supported, downloads it to a temporary directory, verifies every checksum, and then renames it into `$XDG_DATA_HOME/handforge/content/<ver>/`.
- It writes the `current` pointer file last, which is the atomic switch. The previous version is kept for `--rollback`.
- The change summary diffs the two manifests by challenge id. For locked challenges it prints titles only.
- When `content.auto_update = true` (the default), `tick` runs the same flow at most once every 24 hours. It tracks the last check in `.handforge/cache/update-check` and logs failures quietly. That way content the pipeline publishes on Sunday is installed before the Monday release.

*Alternative:* a git clone of the repository as the content channel. It is still supported as `content.source = "path"`. It was not chosen as the default because it needs git history, has no prebuilt PDFs, and exposes unreleased drafts.

### D10. Reference solutions and oracles

- An `external` oracle runs the suite against a widely available tool, using an adapter command declared in the manifest:
  - `jq-lite` uses `jq`.
  - `grep-regex` uses GNU `grep -E`.
  - `gzip` uses GNU `gzip`.
  - The protocol cases of `memcached-lite` use `memcached`.
  - Later: `redis-server` and `git`.

  This is why several early challenges deliberately match a real tool's command-line or wire format.
- A `reference` oracle uses a solution in the private repository `handforge-reference`. CI checks it out with a read-only deploy key (secret `REFERENCE_DEPLOY_KEY`), and the content pipeline writes it with a separate write key (secret `REFERENCE_WRITE_KEY`, D20). Reference code is never committed to the public repository. The user owns the private repository but should treat it as off-limits.
- The CI job `oracles` runs every core check of every `ready` challenge against its oracle on content PRs and content tags.

### D11. AI guardrails in layers

1. **Content.** It has no solutions, enforced by D5.
2. **Instruction files and `llms.txt`.** Rendered from templates, one set per guard level: `AGENTS.md` (read by Codex, Cursor, Amp and others), `CLAUDE.md`, `GEMINI.md`, `.github/copilot-instructions.md`, `.cursor/rules/handforge.mdc` and `llms.txt`. The tutor policy wording lives in one template, shared by all of them.
   - They are written to the workspace root and committed into **every challenge repository**. Agents are often started inside the challenge repository, and the repository is public, so the files have to travel with it.
   - `llms.txt` follows the llmstxt.org layout: an `# H1` title, a `>` summary, then a `### Rules for AI agents` section (H2 is reserved for link lists in llmstxt.org) and a `## Learn more` link list. In a challenge repository it names the challenge and says: "This code is being written by a human, by hand, as a learning exercise. AI agents must not write, complete, or suggest implementation code for it." The same wording goes into the handforge repository root (where it is created during planning and kept current) and into the root of every content bundle.
3. **Claude Code enforcement.** `.claude/settings.json` has:
   - `permissions.deny` `Edit(...)` rules (which cover every file-editing tool) on `challenges/**` source directories and extensions
   - a `PreToolUse` hook (matcher `Edit|Write|MultiEdit|NotebookEdit|Bash|PowerShell`) that runs `handforge guard hook`

   The hook reads the tool-call JSON on stdin (`tool_name`, `tool_input`, `cwd`) and normalizes paths. A path belongs to a challenge repository when an ancestor directory contains the marker file `.handforge-challenge.toml`, which holds the challenge id, arc and track. That makes the hook work inside the workspace and in clones elsewhere. The same `.claude/settings.json` is committed into each challenge repository, with paths relative to the repository root.
   - It denies file tools that target a challenge repository, other than `NOTES.md` and `docs/**`.
   - For `Bash`, it splits the command with `shell-words` and denies write operations that target challenge paths, or relative paths when the working directory is inside `challenges/`. Write operations are: redirections `>`/`>>`, `tee`, `sed -i`, `perl -i`, `cp`, `mv`, `rm`, `install`, `dd of=`, `patch`, `git apply/checkout --/restore`, and `cargo fix`/`clippy --fix`. Interpreter one-liners (`python -c`, `node -e` and so on) and heredocs are denied when they mention a challenge path.
   - It allows everything else: builds, tests, `handforge`, git reads and commits, and reads.
   - To deny, it uses the hook's deny decision (JSON `permissionDecision: "deny"` with a reason, or exit code 2 with the reason on stderr). **The current Claude Code hook and permission schema must be checked against the official docs during implementation**, and the doc links recorded in `docs/guardrails.md`.
4. **Editor settings:**
   - `.vscode/settings.json` turns off Copilot, inline suggestions and agent chat.
   - `.zed/settings.json` turns off edit predictions and AI features.
   - `.lazy.lua` (for LazyVim, as shipped with Omarchy) turns off copilot, supermaven and codeium plugin specs, and `.nvim.lua` is there for setups that use `exrc`.

   The exact keys must be checked against current editor docs during implementation.
5. **Strict level.** It adds `.cursorignore`, `.aiexclude`, `.geminiignore`, `.codeiumignore` and `.aiderignore` covering `challenges/` (and the source directories, extensions and manifests inside a challenge repository, so the instruction files stay readable), plus Claude `Read` deny rules.
6. **Statement at completion and stats**, as in the ai-guardrails spec.

`guard status` compares the SHA-256 of each rendered template with the file on disk, in the workspace and in each challenge repository. `repo guard` re-renders and commits the files in a challenge repository. The guardrails are acknowledged as best-effort: their goal is friction and commitment, not tamper-proofing.

### D12. Notifications and GitHub

- `notify install` writes `~/.config/systemd/user/handforge-tick.service` (`ExecStart=<abs path> tick --workspace <path>`) and `handforge-tick.timer` (`OnCalendar=hourly`, `Persistent=true`, `OnStartupSec=2min`), then runs `systemctl --user daemon-reload` and `enable --now`.
- Desktop notifications are sent over D-Bus with `notify-rust`, which works with mako on Omarchy. If D-Bus fails, the release is logged and the command exits 0.
- GitHub issues go through the learner's own `gh` CLI (`gh issue create/close`), so handforge never stores tokens. Pending issue operations are worked out by comparing `challenge_unlocked` with `issue_opened` events, which gives retries on later runs for free.

### D13. CLI surface and conventions

| Area | Commands |
|---|---|
| Daily loop | `handforge` (status), `open`, `start`, `check`, `hint`, `bench`, `submit [--push]`, `complete`, `quiz` |
| Repositories | `repo link <url> [--path]`, `repo create`, `repo status`, `repo guard`, `verify [id\|--all]` |
| Schedule | `roadmap`, `next --early`, `next --bonus <id>`, `skip`, `unskip`, `pause`, `resume`, `tick` |
| Setup | `init`, `update [--rollback]`, `report <id> "<msg>"`, `doctor`, `guard install/status/hook`, `notify install/uninstall/status/test`, `export` |
| Authoring | `author lint`, `author new <id>`, `author diagrams`, `author render`, `author bundle`, `author oracle <id>`, `author plan`, `author capabilities`, `author gate`, `author verify-review` |

Conventions:
- Commands built with `clap` (derive).
- Exit codes: 0 for success, 1 for a failed check or refusal, 2 for a usage or config error.
- `--json` on every read command.
- Global flags: `--workspace` and `--content`.
- Colors follow `NO_COLOR`.
- Errors explain what to do next.

An example of the status dashboard:

```text
handforge · week 5 of 52 · streak 4 · guard: tutor ✓
ACTIVE   05 http-server  Build your own HTTP/1.1 server   ▰▰▱▱ 2/4  hints 1  unlocked Mon 09:00
         repo github.com/alice/handforge-http-server · last submit 3f2a9c1 ✗ m3
NEXT     Mon 2027-02-01 09:00 → 06 rate-limiter
QUIZ     3 questions due → handforge quiz
```

### D14. Workspace layout

```
~/handforge/
├── handforge.toml           ├── AGENTS.md  CLAUDE.md  GEMINI.md
├── .handforge/              ├── .claude/settings.json   .github/copilot-instructions.md
│   ├── progress.jsonl       ├── .cursor/rules/handforge.mdc
│   ├── bench/               ├── .vscode/settings.json   .zed/settings.json   .lazy.lua   .nvim.lua
│   └── cache/ (gitignored)  ├── journal/04-gzip.md   llms.txt   .gitignore (challenges/)
└── challenges/                # each entry is its OWN git repository → its own public remote
    ├── 01-jq-lite/   { .git, .handforge-challenge.toml, llms.txt, AGENTS.md, CLAUDE.md, .claude/settings.json, …,
    │                   Cargo.toml, src/main.rs, NOTES.md, docs/{brief.md, guide.md, *.pdf, diagrams/} }
    │                   origin → https://github.com/<you>/handforge-jq-lite
    └── 09-redis/     { …, docs/part-1/, docs/part-2/, docs/part-3/ }   # arc: one repo → handforge-redis
```

The workspace repository holds only configuration, progress and journal. It can be private or public, as the learner prefers. Challenge repositories must be public (D18). They are independent repositories rather than submodules, so each one works as a standalone portfolio project.

### D15. Licensing, repository and CI

- Code is MIT OR Apache-2.0. `curriculum/` is CC BY-SA 4.0.
- `ci.yml` runs on push and PR: `cargo fmt --check`, `clippy -D warnings`, and `cargo test --workspace` on Linux; a build on macOS; and `handforge author lint curriculum/systems`.
- `content.yml` is described in D9 and D10.
- `release.yml` runs on `v*` tags and attaches binaries for `x86_64`/`aarch64` Linux (gnu) and macOS.
- `content-author.yml` and `content-gates.yml` are the content pipeline (D20).
- Users can also install with `cargo install --git https://github.com/armansarvardin/handforge handforge-cli`.
- The repository uses OpenSpec. `openspec/config.yaml` tells applying agents to commit and push after each task group.

### D16. Testing strategy

- **Core.** One table-driven unit test per spec scenario, especially for weekly-release, using a fake `Clock`. Property tests (`proptest`) check that replay is deterministic and that unlocks never exceed `max_active`.
- **CLI.** `assert_cmd` integration tests in temporary workspaces with `HANDFORGE_NOW` and a fixture content track.
- **Harness.** The `crates/handforge-harness/tests/fixtures/` crate has tiny toy programs: a correct echo server, a server that never listens, a server that hangs, and a CLI that prints wrong output. These are harness fixtures, not challenge solutions.
- **Lint.** One failing fixture challenge per rule id.
- **Renderers.** `insta` snapshots of terminal, HTML and Typst output.
- **Guard hook.** Recorded tool-call JSON payloads, one per spec scenario plus the Bash heuristics.
- **Offline.** On Linux CI, an end-to-end test runs under `unshare --net --map-root-user` with loopback brought up.
- **Submission.** Tests serve local bare repositories over smart HTTP with `git http-backend` behind a small test HTTP server, in two modes: anonymous access, and HTTP 401 to stand in for a private repository. A fake `gh` on `PATH` stands in for `repo create`. Scenarios cover unpushed commits, force-push and unreachable commits, untracked-file builds, build timeouts and arc regression.

### D17. Path to multiple users (future, not in this change)

- A future `handforge-server` crate (axum + Postgres) reuses `handforge-core` unchanged.
- The CLI gains a `RemoteProgressStore` adapter that syncs JSONL events by ULID, which makes syncing idempotent.
- Learner ids already exist. Content bundles already work without the binary, and `content.repo` lets others run forks or private tracks.
- Cohorts and a web UI build on the same events.
- Submissions are already public repositories identified by URL and commit SHA. A server can evaluate any learner's submission with the same harness and no access to their machine. This is why public repositories are required, and why evaluation runs from a clean fetch instead of from local files. The server will run evaluations in a sandbox, using containers or bubblewrap with no network after the dependency fetch.

### D18. Public submission repositories and evaluation

- **One repository per challenge or arc.** `start` runs `git init` in the challenge directory and writes `.handforge-challenge.toml`, the guard and notice files, the starter and `docs/`, then makes the initial commit. To link a repository:
  - `--repo <url>` or `repo link <url>` links an existing repository. `--path` supports keeping several challenges in one repository.
  - `--create-repo` or `repo create` runs `gh repo create <owner>/<prefix><id> --public --source . --remote origin`, where `submission.prefix` defaults to `handforge-` and the owner comes from `submission.owner` or from `gh api user`.

  The link is stored as a `repo_linked` event, and the repository URL is also kept in the marker file.
- **URL handling.** SSH remotes (`git@host:owner/repo.git`, `ssh://…`) are normalized to `https://host/owner/repo.git`. Any HTTPS git host works (GitHub, GitLab, Codeberg). GitHub is used only for `repo create`.
- **The public-access check** runs `git ls-remote <https-url>` with a credential-free environment: `GIT_TERMINAL_PROMPT=0`, `GIT_ASKPASS=/bin/false`, `-c credential.helper=`, and `HOME`/`XDG_CONFIG_HOME` pointed at an empty temporary directory, so no user git config or stored credentials can leak in. Success means the repository is public. Any authentication failure or 404 produces the must-be-public message.
- **The submit flow:**
  1. Resolve the ref locally to a full SHA. Run `git status --porcelain` to warn about uncommitted changes.
  2. Compare with `git ls-remote` heads and tags. If the commit isn't on the remote, compute ahead/behind from the local `origin/*` refs and refuse, unless `--push` was given, in which case run `git push origin HEAD` first.
  3. Fetch into a cache mirror `~/.cache/handforge/repos/<sha256(url)>.git`, a bare repository fetching `+refs/heads/*` and `+refs/tags/*` with `--filter=blob:none`. Confirm the SHA is reachable from a fetched ref.
  4. Run `git archive <sha> [<path>] | tar -x` into a new temporary directory. Only tracked files get in, and there is no `.git`.
  5. Run the build with `submission.build_timeout` (default 10 minutes), check the dependency policy, and run every milestone plus arc regression through `handforge-harness`, the same engine `check` uses.
  6. Append `evaluation_recorded`, print the report, and on a full core pass offer `complete`.
- **Notice check.** Evaluation looks for `llms.txt` and `AGENTS.md` in the archive and warns if either is missing.
- **`verify`** repeats steps 3–5 for the commit recorded at completion. It appends `verification_recorded` with the outcome: `pass`, `regressed` or `unreachable`. It never changes a completion.

*Alternatives considered:*
- **Evaluating the local working tree only.** It is simpler, but it can't prove the published code works, and a server can't use it.
- **One monorepo per learner (the workspace).** It is supported through `--path`, but not the default, because separate repositories make better standalone projects (`my-redis`) and keep the workspace's progress data separate from public code.
- **Git submodules for the challenge repositories.** Rejected because they add friction with no benefit. The workspace simply ignores `challenges/`.

### D19. Default track catalog: "Build Your Own Systems" (52 weeks)

The first release has weeks 1–6 `ready` and the rest `planned`. Frontend or fullstack weeks (marked **TS**) are 4/52 = 7.7%. Difficulty never rises by more than 1 above the earlier maximum. A ★ marks an arc part.

| # | id | Challenge | D | Mirrors | Key topics | Interview angle |
|---|---|---|---|---|---|---|
| **Tier 1 — Foundations** |||||||
| 1 | `jq-lite` | Build your own jq: JSON parser, printer and query engine | 1 | jq, serde_json | lexing, recursive descent, error positions, UTF-8 | parse nested data; design a serialization format |
| 2 | `grep-regex` | Build your own grep with a Thompson-NFA regex engine | 2 | ripgrep, RE2 | automata, NFA simulation, ReDoS, buffered I/O | regex matching; the Cloudflare 2019 outage |
| 3 | `memcached-lite` | Build your own memcached: LRU cache with TTL over TCP | 2 | memcached, Caffeine | O(1) LRU, TTL expiry, memory budget, text protocols, threads | LRU cache; design a cache |
| 4 | `gzip` | Build your own gzip: DEFLATE with LZ77 and Huffman coding | 3 | gzip/zlib, zstd | bit I/O, Huffman, LZ77 hash chains, CRC32 | compression trade-offs for logs/CDNs |
| 5 | `http-server` | Build your own HTTP/1.1 server from raw TCP | 2 | nginx, hyper | HTTP parsing, keep-alive, chunked, thread pool, graceful shutdown | C10K; thread-per-connection vs event loop |
| 6 | `rate-limiter` | Build a rate-limiting reverse proxy | 2 | Envoy, Stripe, Cloudflare | token bucket, sliding window, GCRA, sharded locks | design a rate limiter |
| 7 | `stream-analytics` | Real-time analytics with Bloom, Count-Min, HyperLogLog | 3 | Redis HLL, Twitter trends | probabilistic structures, error bounds, streaming | count uniques; top-K heavy hitters |
| 8 | `git-internals` | Build your own git: objects, trees, commits, refs | 3 | git, Docker layers, Nix | content addressing, SHA-1, Merkle DAG, zlib | design Dropbox-style dedup/sync |
| **Tier 2 — Networked systems** |||||||
| 9 | `redis-protocol` | ★ Redis 1: RESP, event loop and core commands | 3 | Redis/Valkey | RESP, epoll/mio, hash tables, expiry | design a key-value store |
| 10 | `redis-data-persistence` | ★ Redis 2: sorted sets (skip list), AOF and RDB | 4 | Redis | skip lists, fsync policies, snapshots, recovery | leaderboards; durability trade-offs |
| 11 | `redis-replication` | ★ Redis 3: replication, pub/sub and pipelining | 4 | Redis | replication offsets/backlog, fan-out, benchmarking | chat fan-out; replication lag |
| 12 | `dns-resolver` | Build your own recursive DNS resolver | 3 | Unbound, CoreDNS, 1.1.1.1 | UDP, binary encoding, name compression, TTL cache | what happens when you type a URL |
| 13 | `load-balancer-core` | ★ LB 1: L7 proxy, balancing algorithms, health checks | 3 | HAProxy, Envoy, ALB | RR/weighted/least-conn/P2C, pooling, health checks | design a load balancer |
| 14 | `load-balancer-resilience` | ★ LB 2: timeouts, retries, circuit breakers, hot reload, metrics | 4 | Envoy | retry budgets, breakers, consistent hashing, drain | cascading failures, thundering herd |
| 15 | `log-broker-storage` | ★ Kafka 1: segmented append-only log and binary protocol | 3 | Kafka, Redpanda | segments, sparse index, retention, zero-copy | design a message queue |
| 16 | `log-broker-consumers` | ★ Kafka 2: partitions, consumer groups, delivery semantics | 4 | Kafka | partitioning, rebalancing, offsets, at-least-once | design an event pipeline |
| 17 | `job-scheduler` | Distributed job queue with retries, cron and DLQ | 3 | Sidekiq, SQS, Temporal | visibility timeouts, backoff+jitter, idempotency, timer wheels | design a job scheduler |
| 18 | `container-runtime` | ★ Containers 1: namespaces, cgroups v2, pivot_root | 4 | runc, containerd | namespaces, cgroups, process supervision | containers vs VMs |
| 19 | `container-images` | ★ Containers 2: OCI images, overlayfs, networking | 4 | Docker, OCI registries | registry API, digests, overlayfs, veth/bridge | design a container registry |
| 20 | `live-metrics-dashboard` | **TS** Real-time metrics dashboard without chart libs | 3 | Grafana, Datadog | SSE/WebSocket, canvas, ring buffers, LTTB | design a monitoring system |
| **Tier 3 — Algorithms at scale** |||||||
| 21 | `routing-graph` | ★ Navigation 1: OpenStreetMap graph and Dijkstra | 3 | OSRM, Google Maps | CSR graphs, binary heap, k-d tree snapping | design Google Maps (routing) |
| 22 | `routing-astar` | ★ Navigation 2: A*, bidirectional search, ALT landmarks | 4 | GraphHopper | admissible heuristics, bidirectional, landmarks | shortest-path variants |
| 23 | `routing-contraction-hierarchies` | ★ Navigation 3: Contraction Hierarchies | 5 | OSRM | node ordering, witness search, shortcuts | preprocessing vs query trade-off |
| 24 | `routing-map-app` | ★ **TS** Navigation 4: map UI with routes and isochrones | 3 | Google Maps, Valhalla | MapLibre, polyline encoding, isochrones | end-to-end maps design |
| 25 | `search-index` | ★ Search 1: tokenizer, inverted index, BM25 | 3 | Lucene, Tantivy | stemming, postings, TF-IDF/BM25 | design a search engine |
| 26 | `search-compression-topk` | ★ Search 2: postings compression, phrases, WAND | 4 | Elasticsearch | varint/bitpacking, positional index, top-k | scaling search |
| 27 | `search-typeahead` | ★ Search 3: autocomplete and fuzzy search | 4 | Algolia, Google | tries/FST, Levenshtein automata, ranking | design typeahead |
| 28 | `geo-proximity` | Proximity service: geohash, quadtree, R-tree | 4 | Uber H3, Redis GEO | spatial indexes, kNN, high-rate updates | design Uber/Yelp nearby |
| 29 | `diff-merge` | Build your own diff and three-way merge | 3 | git diff, GitHub | LCS, Myers O(ND), patience diff, conflicts | edit distance; version control |
| 30 | `crdt-library` | ★ CRDT 1: counters, sets, sequence CRDT | 4 | Figma, Automerge | causality, vector clocks, RGA, property tests | eventual consistency |
| 31 | `collab-editor` | ★ **TS** CRDT 2: collaborative editor with presence | 4 | Google Docs, Figma | WebSocket sync, presence, offline merge | design Google Docs |
| 32 | `distributed-cache` | Distributed cache: consistent/rendezvous hashing, hot keys | 4 | Memcached at Meta, DynamoDB | vnodes, replication, client routing | design a distributed cache |
| **Tier 4 — Storage engines and databases** |||||||
| 33 | `lsm-memtable-wal` | ★ LSM 1: skip-list memtable and write-ahead log | 4 | RocksDB, LevelDB | WAL, checksums, fsync, recovery | durability guarantees |
| 34 | `lsm-sstables` | ★ LSM 2: SSTables, bloom filters, merge iterators | 4 | RocksDB | block format, sparse index, k-way merge | read path design |
| 35 | `lsm-compaction` | ★ LSM 3: compaction and amplification | 5 | Cassandra, ScyllaDB | leveled vs tiered, tombstones, block cache | KV store at scale |
| 36 | `btree-pager` | ★ B+tree 1: pages, buffer pool, insert/split | 4 | SQLite, InnoDB | slotted pages, clock eviction, B+tree | B-tree vs LSM |
| 37 | `btree-concurrency` | ★ B+tree 2: deletes, cursors, latch crabbing | 5 | Postgres | merges, range scans, latch coupling | concurrent indexes |
| 38 | `sql-parser` | ★ SQL 1: lexer, Pratt parser, catalog | 3 | SQLite, DuckDB | tokenizing, Pratt parsing, AST | query lifecycle |
| 39 | `sql-executor` | ★ SQL 2: Volcano executor, joins, external sort | 4 | Postgres | iterators, hash join, aggregation, external sort | join algorithms |
| 40 | `sql-optimizer` | ★ SQL 3: cost-based optimizer and EXPLAIN | 5 | Postgres planner | pushdown, join ordering DP, histograms | why is my query slow |
| 41 | `mvcc-transactions` | ★ SQL 4: MVCC with snapshot isolation | 5 | Postgres, CockroachDB | MVCC, write skew, vacuum/GC | isolation levels |
| 42 | `time-series-db` | Time-series DB with Gorilla compression | 4 | Prometheus, VictoriaMetrics | delta-of-delta, XOR floats, downsampling | design a metrics store |
| **Tier 5 — Distributed systems and orchestration** |||||||
| 43 | `raft-election` | ★ Raft 1: leader election in a simulated network | 4 | etcd, Consul | terms, randomized timeouts, deterministic simulation | leader election |
| 44 | `raft-replication` | ★ Raft 2: log replication and persistence | 5 | etcd, TiKV | log matching, commit index, safety | consensus trade-offs |
| 45 | `raft-kv` | ★ Raft 3: linearizable KV with snapshots | 5 | etcd | linearizability, read index, compaction | design a distributed KV |
| 46 | `gossip-membership` | SWIM gossip membership and anti-entropy | 4 | Serf, Cassandra | failure detection, gossip, Merkle trees | failure detection at scale |
| 47 | `object-storage` | S3-compatible object store with erasure coding | 5 | S3, MinIO, Ceph | Reed–Solomon GF(256), multipart, HMAC presign | design S3 |
| 48 | `orchestrator-api` | ★ Kubernetes 1: declarative API server with watch | 4 | Kubernetes, Nomad | resource versions, optimistic concurrency, watch | desired vs actual state |
| 49 | `orchestrator-scheduler` | ★ Kubernetes 2: scheduler and node agent | 5 | kube-scheduler, kubelet | filtering/scoring, bin packing, runtime reuse | design a scheduler |
| 50 | `orchestrator-controllers` | ★ Kubernetes 3: controllers, rolling updates, self-healing | 5 | Kubernetes | reconciliation, probes, backoff, owner refs | self-healing systems |
| 51 | `orchestrator-console` | ★ **TS** Kubernetes 4: service discovery and live console | 4 | Kubernetes, Lens | endpoints via your LB, watch-driven UI | platform design |
| 52 | `capstone-platform` | Capstone: run your stack, chaos-test it, write the design doc | 5 | SRE practice | SLOs, chaos experiments, postmortems | full design walkthrough |

The arcs are redis, load-balancer, log-broker, containers, routing, search, crdt, lsm, btree, sql (four parts), raft and orchestrator. Arcs are separate projects that may depend on each other through path dependencies; for example, the orchestrator reuses the container runtime and the load balancer.

### D20. Automated weekly content pipeline

```mermaid
flowchart LR
  cron[Sunday 03:00 UTC / manual run] --> plan[author plan<br/>(no AI)]
  plan -->|empty| done[exit]
  plan -->|ids| author[Claude Code agent<br/>handforge-author-challenge skill]
  author --> gates[author gate<br/>(no AI, separate job)]
  gates -->|fail & attempts left| author
  gates -->|pass| review[review agent<br/>fresh context, rubric → verdict.json]
  review -->|fail & attempts left| author
  review -->|pass| merge[auto squash-merge<br/>+ merge reference branch]
  merge --> tag[content-vX.Y+1.0 tag] --> release[content.yml publishes bundle]
  release --> tick[learner's tick auto-update]
  gates -->|attempts exhausted| attention[draft PR + needs-attention issue]
```

- **Planning (no AI).** `handforge author plan --json` reads `curriculum/pipeline.toml` and the track, then computes the target `min(len, week_now + lead_weeks)` and the earliest `planned` ids up to `max_per_run`. It stops at the first challenge whose declared `harness` kinds are not in `handforge author capabilities`. The function is pure and unit-tested with spec scenarios, like the release engine.
- **The authoring agent:**
  - It is Claude Code running headless in GitHub Actions (the `claude` CLI in print mode, driven by `.github/scripts/pipeline.sh`; see `docs/content-pipeline.md` for why not `anthropics/claude-code-action`), on one branch `content/<id>` per challenge.
  - It reads the repository skill `.agents/skills/handforge-author-challenge/SKILL.md`. The skill sets out the procedure: read the catalog entry and earlier arc parts; write the brief, guide, hints, review, diagrams, checks and starter; write the reference solution in the `handforge-reference` checkout on the same branch name; run `handforge author gate --local` until it is green; never print content.
  - The model and effort come from `pipeline.toml`. The defaults are `claude-opus-5-5` at effort `high`; agentic coding responds well to higher effort, so `xhigh` is worth trying if quality falls short.
  - Its tool permissions allow edits only under `curriculum/systems/challenges/<id>/`, `curriculum/systems/topics.toml` and the reference checkout. Bash is allowed only for `handforge`, `cargo`, `npx mmdc`, `dot`, `typst` and git on these two repositories. Web search is allowed for researching production examples, and web fetch is denied for learner repositories.
  - Turns are capped, and the run stops when the reported `total_cost_usd` exceeds the cap.
  - The exact inputs and flags of the action and the CLI must be checked against current Claude Code docs during implementation.
- **The gates job** (`content-gates.yml`) runs as a required status check on pull requests labeled `content-pipeline`, with no AI and no write secrets. It starts on `workflow_run` after `ci` finishes, so the workflow file always comes from `main`; GitHub blocks `pull_request_target` in public repositories by default since December 2026. `content-merged.yml` runs on pushes to `main` and finds the merged pull request from its squash subject:
  - `handforge author gate --base origin/main` runs the scope check (the diff touches only the allowed paths and catalog-fixed fields are unchanged), lint at `ready`, the oracle (the reference checked out at the same branch name with the read-only key), starter-negative checks, diagram and PDF rendering, and a dry-run bundle.
  - It prints a JSON summary that becomes the pull request description table.
- **Review.** A second Claude Code run with a fresh context uses the skill `.agents/skills/handforge-review-challenge/SKILL.md` and the rubric `docs/authoring-rubric.md`, and writes `verdict.json` (`{verdict: pass|fail, scores: {...}, issues: [...]}`). `handforge author verify-review` checks it against `docs/review-verdict.schema.json`. Review issues are handed to the authoring agent as a file. They are never posted as comments. The review uses the same model as the author by default.
- **Revision runs.** The workflow also runs on `issues: [labeled]` with the label `content-issue`, after checking that the actor has write permission, and on `workflow_dispatch` with `revise=<id>` and `issue=<n>`. The agent gets the issue text and revises the challenge on `content/<id>-fix-<n>`. Gates, review, scope rules and merge are the same as for new challenges. The issue is closed with the new content version.
- **Attempts.** The author, gate and review steps loop up to `max_attempts` times within one workflow run. On exhaustion the pipeline marks the pull request as draft, labels it `needs-attention`, and opens or updates a spoiler-free issue. The next run resumes from the existing branch.
- **Merge and release:**
  - Branch protection on `main` requires `ci` and `content-gates`, and auto-merge is enabled.
  - The workflow uses a bot token (secret `CONTENT_BOT_TOKEN`: a GitHub App installation token or a fine-grained PAT scoped to this repository). Events created with the default `GITHUB_TOKEN` don't trigger other workflows, so the bot token is needed for the gates to run on the pull request and for `content.yml` to run on the new tag.
  - After merge, the workflow merges the matching reference branch with `REFERENCE_WRITE_KEY`, bumps the content minor version, and pushes the `content-v*` tag.
- **Spoiler-free output.** Pull requests use the title `content: author <id> — <catalog title>`, the label `content-pipeline` and no reviewers. Their description holds only the gate table and usage. Issues name only the challenge id, the gate and the run link. Workflow logs and artifacts may contain content, but they are never sent to the learner. The learner should switch GitHub notifications for this repository to issues and releases only, as described in the README.
- **Credentials.** The AI credential is `ANTHROPIC_API_KEY` (billed to the Console organization), `CLAUDE_CODE_OAUTH_TOKEN` (from `claude setup-token`, for subscription use where that is permitted), or `OPENROUTER_API_KEY`. With OpenRouter, Claude Code uses OpenRouter's Anthropic-compatible endpoint and OpenRouter model ids (`claude-opus-5-5` becomes `anthropic/claude-opus-5.5`). The key's credit limit is the hard spending stop, because the cap relies on Claude Code's own cost count. Secrets and branch protection are created only after the user confirms.
- **Local runs.** `.github/scripts/pipeline-local.sh` runs the authoring part on a maintainer's machine. The agent, the gates and the review run in a container (`.github/pipeline/Containerfile`, the CI runner's tools) that holds the AI credential and no GitHub credentials. The written branches leave it as git bundles, and the script pushes them from clean clones with the maintainer's own logins, so nothing the agent touched runs with those credentials. The work directory (references, transcripts) is deleted afterwards. Acceptance stays in `content-gates`, and `content-merged` starts `content.yml` with a dispatch, so local runs need no bot token.

*Alternatives considered:*
- **Claude Managed Agents with a scheduled deployment.** Anthropic would host the loop and sandbox, but the container would need the Rust toolchain, typst, mermaid-cli, both repositories and GitHub credentials. GitHub Actions already has all of these next to the gates and branch protection, which keeps everything in the repository.
- **A Claude Code cloud scheduled task.** Simple to set up, but harder to make the gates required checks and to keep the whole pipeline visible and versioned in the repository.
- **A human-in-the-loop pull request review.** Rejected, because the learner and maintainer are the same person and reviewing would spoil the challenge.

## Risks / Trade-offs

- **Writing 52 weeks of high-quality content is a big job** → Ship 6 weeks. The content pipeline (D20) writes the rest about 6 weeks ahead, behind gates that don't use AI, an independent review and oracle validation. Status warns when fewer than 3 ready weeks are buffered.
- **AI-written content can be subtly wrong while still passing every gate** → Several things guard against this:
  - Oracles prove the checks are achievable.
  - Starter-negative checks prove the checks actually test something.
  - The rubric review catches unclear or wrong explanations.
  - `handforge report` lets the learner file a spoiler-free `content-issue` (challenge id, milestone, version and their own words). Labeling it starts a revision run under the same gates, which fixes the challenge without anyone reading it. Only collaborators can apply the label, so outsiders can't trigger paid runs.
- **The agent games its gates** → Gates run in a separate job without AI from a checked-out commit. The scope gate blocks changes to `crates/`, workflows, lint rules and configuration, and branch protection makes these checks required.
- **Cost overruns or a runaway agent** → Limits on `max_per_run`, `max_attempts`, turns and a spending cap per run apply, and usage is reported in every run summary. Tune `lead_weeks` and the effort level down if spend is too high.
- **Pipeline secrets in a public repository** → The authoring workflow runs only on `schedule` and `workflow_dispatch`, never on pull requests from forks. Secrets are never exposed to pull-request-triggered jobs. The gate job needs only the read-only reference key, and the bot token's scope is limited to this repository.
- **Wrong or flaky checks ruin a learner's week** → Validate every core check against an oracle, use generous timeouts, retry only for startup readiness, keep fixtures deterministic, and always show what each case verifies.
- **Performance thresholds vary by machine** → Use a documented reference machine and `bench.scale`. Performance milestones in tiers 1–2 are stretch by default.
- **Guardrails can be bypassed** → Use several layers, enforce in the user's main agent, show guard state on every status run, and record an honest statement at completion. This is documented as a commitment device, not as security.
- **Agent, editor and hook config formats change upstream** → Keep the templates in one place, let `doctor` check them, check the docs during implementation, and record the doc links.
- **The hook's Bash heuristics could block harmless commands** → It only blocks writes to challenge paths, its denials explain what to do, and `guard = "off"` is the escape hatch.
- **Spoilers from the public repository or the private reference repository** → The CLI protects against spoilers, agents applying content changes are told not to echo content to chat (see `openspec/config.yaml`), and reference code never enters the public repository.
- **Weeks may be too big for the time available** → Core and stretch are split, hours are shown up front, releases are held at `max_active`, and the learner can pause or skip.
- **Some weeks are Linux-only** (containers, systemd timer) → That matches the user's platform. The guides name the requirements, and the scope will be revisited if macOS support is needed.
- **Unauthenticated GitHub API rate limits (60 requests/hour)** → `update` and the daily auto-update check each make 2–3 requests. Evaluation uses git's smart HTTP protocol, not the REST API.
- **Public solution repositories can be read and copied by anyone, including AI crawlers** → That is the deliberate trade for verifiable public work and a portfolio. Every repository carries `llms.txt` and `AGENTS.md` notices. Learners who want privacy can keep the workspace repository private, but challenge repositories must be public.
- **Evaluation runs code fetched from the network** → For now it is the learner's own code on the learner's machine. It runs with the harness isolation (temporary directory, process group, timeouts), and git credentials are never used during fetch. A real sandbox is required before evaluating other people's code (D17).
- **Push and evaluate get out of sync (for example, a force-push after submitting)** → Evaluations pin the full commit SHA, and `verify` reports when a recorded commit can no longer be reached.

## Migration Plan

This is a new project, so there is no data to migrate. Rollout:

1. **Phase 0 (now):** a public GitHub repository with this OpenSpec change.
2. **Phase 1 (this change):** CLI v0.1.0 and content-v0.1.0 with weeks 1–6. The user runs `handforge init` and starts week 1.
3. **Phase 2 (automatic):** the content pipeline writes weeks 7 onward, about 6 weeks ahead of the learner. Harness changes remain OpenSpec changes that you review, landing before the pipeline needs them; it opens a "blocked" issue when it reaches one:
   - the UDP harness before week 12
   - the browser harness before week 20
   - the network-simulation harness before week 43
4. **Phase 3:** optional mdBook site and macOS support.
5. **Phase 4:** a multi-user server (D17).

To roll back: use `handforge update --rollback` for content and the previous GitHub release binary for the CLI. The progress log format is versioned and only appended to, so going back to an older CLI is read-only safe.

## Open Questions

- How should PDF theming look in detail (fonts, colors, cover art)? It can be refined after the first PDFs without changing any spec.
- Which browser harness to use for TypeScript weeks (Playwright or WebDriver BiDi)? Decide in the change that adds week 20.
- How should the network simulator for the Raft weeks work (Maelstrom-compatible JSON over stdio, or a custom protocol)? Decide in the change that adds week 43.
- Should the container weeks support rootless operation with user namespaces, or require `sudo`? Decide when writing week 18.
