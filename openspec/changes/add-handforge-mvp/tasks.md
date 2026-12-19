# Tasks

## 1. Repository and project setup

- [x] 1.1 Create the Cargo workspace with `crates/handforge-core`, `crates/handforge-content`, `crates/handforge-harness` and `crates/handforge-cli` (binary `handforge`), using edition 2024 and a `rust-toolchain.toml` pinned to stable. Verify that `cargo build --workspace` succeeds and `cargo run -p handforge-cli -- --version` prints the version.
- [x] 1.2 Add `LICENSE-MIT`, `LICENSE-APACHE`, `curriculum/LICENSE` (CC BY-SA 4.0), `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md` and a `.gitignore`, and expand `README.md` (what and why, install, quickstart, AI policy, license). Verify that the files exist and the README links resolve.
- [x] 1.3 Add contributor agent guidance (root `AGENTS.md` and `CLAUDE.md`): no solution code in `curriculum/`, no reference solutions in this repository, don't echo hint or guide text into chat, and run lint before committing. Keep the root `llms.txt` (created during planning) consistent with them. Verify that the three files exist and agree, and that `llms.txt` satisfies the handforge-repository scenario in `specs/ai-guardrails/spec.md`.
- [x] 1.4 Add `.github/workflows/ci.yml`. On Linux it runs `cargo fmt --check`, `cargo clippy --workspace -- -D warnings` and `cargo test --workspace`; on macOS it runs `cargo build`. Verify that the workflow passes on GitHub after the push.

## 2. Core domain model (`handforge-core`)

- [x] 2.1 Define the serde models for `track.toml`, `topics.toml` and `challenge.toml`: tiers, arcs, milestones, languages, dependency policy, oracle and status. Verify with round-trip unit tests over fixture manifests.
- [x] 2.2 Define the `handforge.toml` config model with defaults and validation errors that name the key, the bad value and the allowed values. Verify with unit tests for every config scenario in `specs/workspace/spec.md`, including the invalid weekday.
- [x] 2.3 Define the versioned progress event schema (ULID `id`, `ts`, `learner`, `type`, payload) and a JSONL codec. The codec reports line-numbered errors and handles unknown event types in read-only mode. Verify with unit tests for the corrupt-line and newer-event scenarios.
- [x] 2.4 Implement the `Clock` port (with the `HANDFORGE_NOW` override) and slot generation using `jiff`: weekday and time in an IANA zone, and the first slot at least 5 days after init. Verify with unit tests for the init-on-Saturday, init-on-Tuesday and Europe/Berlin DST scenarios.
- [x] 2.5 Implement the release engine from design D3: unlock, hold for limit or content, forfeit, early credit, bonus, pause and resume, skip and unskip, track complete. Verify with one table-driven test per scenario in `specs/weekly-release/spec.md` (including "machine off for three weeks"), plus a proptest that replay is deterministic and active challenges never exceed `max_active`.
- [x] 2.6 Implement the derived progress state and statistics: active, completed and skipped challenges; milestone passes; hints; on-time rate; weekly streaks with neutral weeks; the hand-written streak; topic coverage. Verify with unit tests for every scenario in `specs/learning-progress/spec.md` and for the `generated-code` stats scenario.
- [x] 2.7 Implement the Leitner scheduler (1, 3, 7, 14, 30 and 90 days; a miss goes back to box 1). Verify with unit tests for the remembered, forgotten and nothing-due scenarios.

## 3. Content loading and lint (`handforge-content`)

- [x] 3.1 Load a track, its topics and its challenges from a content root, resolving ids, tiers and arcs. Verify by loading a fixture track and checking the error when a challenge directory is missing.
- [x] 3.2 Implement the manifest and track lint rules: layout per status, field validity, difficulty range, unknown topics, duplicate ids and topics, the milestone rules, the dependency policy for each language, the oracle requirement, gradual difficulty, prerequisite order, consecutive arcs, the frontend share of 10% or less, and core skill areas. Verify with one failing fixture per rule id that asserts the rule id and severity.
- [x] 3.3 Implement the Markdown structure rules: brief sections and their order, guide subsections for each milestone, at least 2 production examples with links, Topics covered matching the manifest, at least 2 examples with code blocks, the interview angle, figures, broken image references, and diagram renders. Verify with fixture tests for every scenario in `specs/challenge-format/spec.md`.
- [x] 3.4 Implement the implementation-free rule: Rust blocks and starters are checked with `syn`, TypeScript with `oxc_parser`, and a block that can't be parsed is an error. Apply it to briefs, guides, hints, review answers and starters. Verify with accepted and rejected fixtures, including the scenarios for the implemented function, the signature-only block, the unparseable block and pseudocode.
- [x] 3.5 Implement the hint lint (1–3 hints per core milestone) and the review lint (at least 5 questions with answers), and turn content findings into warnings for drafts. Verify with fixtures, including the two draft scenarios.
- [x] 3.6 Expose `handforge author lint [path] [--json]` with `rule path:line message` output and the exit codes, and add it to `ci.yml`. Verify the clean-track and JSON-findings scenarios with `assert_cmd`.
- [x] 3.7 Add `handforge author new <id>`, which scaffolds a `draft` challenge with every required file and heading as TODO placeholders. Verify that a freshly scaffolded challenge passes lint with warnings only.
- [x] 3.8 Write `docs/authoring.md`, with one heading per lint rule id, the section templates, figure rules, guidance on writing hints, the oracle policy and spoiler etiquette. Verify with a unit test that fails when any rule id has no documentation.

## 4. Workspace and progress store

- [x] 4.1 Implement workspace discovery: search upward from the current directory, then `HANDFORGE_WORKSPACE`, then `~/handforge`, then an error that suggests init. Verify with integration tests for the scenarios for running inside a challenge directory and for no workspace.
- [x] 4.2 Implement the file-backed `ProgressStore`: append-only, advisory lock, `fsync`, and `.gitattributes` `merge=union`. Verify with tests for concurrent appends, the corrupt-line error, and a union merge of two diverged logs replaying correctly.
- [x] 4.3 Implement `handforge init`: interactive prompts with defaults, `--yes`, flag overrides, learner id generation, the workspace layout including `llms.txt`, guard files (stubbed until group 9), `git init` with an initial commit and a `.gitignore` that excludes `challenges/`, repair of an existing workspace, and refusal for a non-empty directory that isn't a workspace. Verify with `assert_cmd` tests for every scenario in the workspace initialization and setup requirements.
- [x] 4.4 Run `release::advance` before every command. Add `next --early`, `next --bonus`, `skip`, `unskip`, `pause` and `resume`, each with confirmations and messages. Verify with CLI integration tests that use `HANDFORGE_NOW` for the early-unlock, pause, skip and arc-skip scenarios.
- [x] 4.5 Implement `handforge start`: numbered directories, each `git init`-ed as its own repository with the `.handforge-challenge.toml` marker; rendering the starter for the chosen language; copying documents; `NOTES.md`; guard and notice files (stubbed until group 9); the initial commit; the not-linked reminder; arc continuation under `docs/part-<n>/` in the same repository; a base starter when the earlier part is missing; never overwriting learner files; and `--refresh-docs`. Verify with integration tests for every scaffolding, arc and overwrite scenario, including the no-repository-linked scenario.
- [x] 4.6 Implement optional auto-commit in the challenge repository when a milestone first passes locally (no push). Verify with a test that checks the commit message in the challenge repository and that the remote stays unchanged.

## 5. Content distribution

- [x] 5.1 Define the bundle format (`manifest.json` with schema, version and SHA-256 per file; a separate `content-index.json`; `llms.txt` at the root) and implement `handforge author bundle`. Verify that a fixture track bundles, unpacks and verifies, and that the bundle root contains the human-only `llms.txt` notice.
- [x] 5.2 Implement content source resolution (release channel, `path`, the `--content` override) and the installed layout under `$XDG_DATA_HOME/handforge/content/<ver>/` with a `current` pointer. Verify the local-directory scenario with no network access.
- [x] 5.3 Implement `handforge update` and `update --rollback`: GitHub Releases discovery for `content.repo`, picking the newest compatible schema, downloading to a temporary directory, checking checksums, atomic switch-over, and a change summary that shows only titles for locked challenges. Verify against a local HTTP fixture server that serves good, corrupt and too-new bundles. This covers the update, checksum, rollback and compatibility scenarios.
- [x] 5.4 Implement the first content install during `init` and the offline failure message. Verify the offline-init scenario.
- [x] 5.5 Implement the progress-safe update rules: statuses unchanged, passes never revoked, workspace documents refreshed only on request, and a status note that refreshed documents are available. Verify the checks-changed and documents-untouched scenarios.
- [x] 5.6 Add `.github/workflows/content.yml`. On `content-v*` tags it runs lint, oracle validation, PDF rendering, bundling and release publishing; a lint failure publishes nothing. Verify with a dry run on a branch with `workflow_dispatch`.
  - Verified: a `workflow_dispatch` dry run on `main` linted, ran `author oracle --ready` (new), rendered, bundled and uploaded the bundle as an artifact without publishing. Tags must point at a commit on `main`; content releases are published with `--latest=false` so `releases/latest` keeps pointing at the CLI binaries. The oracle step checks out `handforge-reference` only when `REFERENCE_DEPLOY_KEY` exists (12.3).

## 6. Challenge reader

- [x] 6.1 Parse Markdown once (with GFM extensions and GitHub alert callouts) into a shared document model. Verify with unit tests over sample documents.
- [x] 6.2 Implement the terminal renderer: ANSI styling, `syntect` highlighting, paging through `$PAGER`, `NO_COLOR`, figure captions with absolute SVG paths, and inline text figures. Verify with `insta` snapshots and the figure-in-terminal scenario.
- [x] 6.3 Implement the HTML renderer: a single file with inlined SVG, an embedded theme, a print stylesheet, and nothing loaded from the network. Verify with snapshots and a test asserting there are no remote `src` or `href` references to scripts, styles, fonts or images.
- [x] 6.4 Implement the Markdown-to-Typst converter, `templates/typst/challenge.typ` (cover, header, callouts) and `handforge author render`. Verify with snapshots of the Typst output and by compiling a PDF in CI with `typst`.
- [x] 6.5 Implement `handforge open` with the viewer choice, PDF fallback messages and spoiler protection for locked challenges. Verify with integration tests for the default open, viewer override, PDF missing and locked challenge scenarios.
- [x] 6.6 Implement `handforge hint` (confirmation, progressive reveal, events, `--list`, the no-more-hints message) and the review gating that shows questions before completion and answers after. Verify with integration tests for every hint and review scenario.
- [x] 6.7 Implement `handforge roadmap [--json]`: tiers, every status, and projected dates from the release engine. Verify the projected-dates and full-catalog scenarios.

## 7. Solution checking harness (`handforge-harness`)

- [x] 7.1 Define and parse the check DSL (cases, steps, matchers, fixtures, probes, server block, timeouts) with line-numbered errors, and write `docs/check-dsl.md`. Verify with parser unit tests and by checking every DSL example in the docs.
- [x] 7.2 Implement the build runner for each language from the manifest, passing compiler output through. Verify with a fixture crate that doesn't compile (the compilation-error scenario).
- [x] 7.3 Implement the CLI case executor: a temporary directory, arguments, stdin, input files, exit codes, and the exact, lines, regex, JSON and bytes matchers. Verify with toy fixture programs, including the JSON-equivalent and timeout scenarios.
- [x] 7.4 Implement the TCP and HTTP executors: free ports, `{port}` and `PORT`, readiness polling, concurrent connections, and the fixture upstream services `echo_http`, `slow_http` and `static_files`. Verify with toy servers, including the never-listens and fixture-upstream scenarios.
- [x] 7.5 Implement process supervision: process groups, SIGTERM then SIGKILL, Ctrl-C handling and temporary directory cleanup. Verify with a test asserting that no child processes or bound ports remain after a timeout and after a simulated interrupt.
- [x] 7.6 Implement the probes needed by weeks 1–6 (for example `http.concurrent_get`, `http.load`, `memcached.text`, `tcp.concurrent`, `ratelimit.burst`). Verify each probe against the toy fixture servers.
- [x] 7.7 Implement failure reports (what it verifies, input, a truncated diff, guide anchor) and `--json` output. Verify with snapshots for the wrong-status and JSON-output scenarios.
- [x] 7.8 Implement the dependency policy check for Cargo (`cargo metadata`) and npm (`package.json`), always allowing path dependencies inside the workspace. Verify the forbidden-crate and earlier-challenge-reuse scenarios.
- [x] 7.9 Implement `handforge check` against the local working tree: milestone selection, regression runs for passed milestones, arc regression, recording local milestone passes only once, regression warnings, and the auto-commit hook. Expose the run as a library entry point that takes a source directory, so evaluation (group 8) reuses it. Verify with integration tests for every check, regression and arc scenario.
- [x] 7.10 Implement `handforge bench [--json]`: workloads, HDR percentiles, `bench.scale`, history, and the performance milestone gate. Verify the below-threshold and slower-machine scenarios against a toy server.

## 8. Submission repositories and evaluation

- [x] 8.1 Implement the `.handforge-challenge.toml` marker (challenge id, arc, track, repository URL and path) and URL normalization from SSH to anonymous HTTPS. Verify with unit tests, including the SSH-remote-normalized scenario.
- [x] 8.2 Implement the anonymous public-access check (`git ls-remote` with `GIT_TERMINAL_PROMPT=0`, `GIT_ASKPASS=/bin/false`, an empty credential helper and an empty `HOME`). Verify against a local smart-HTTP test server in anonymous and 401 modes, covering the private-repository-refused and repository-made-private-later scenarios.
- [x] 8.3 Implement `handforge repo link`, `repo status` and `start --repo`, with `repo_linked` events and arc parts sharing a repository. Verify with integration tests for the linking-an-existing-repository and arc-parts-share scenarios.
- [x] 8.4 Implement `handforge repo create` and `start --create-repo` through `gh repo create --public` with confirmation, using `submission.owner` and `submission.prefix`. Verify with a fake `gh` on `PATH` for the create-on-start and gh-not-available scenarios.
- [x] 8.5 Implement the first part of the `handforge submit` flow: resolve refs to a full SHA, warn about uncommitted changes, refuse commits that aren't on the remote (with an ahead count), and support `--push` and `--ref` for tags. Verify with tests against a local remote for the unpushed-commits, uncommitted-changes and submitting-a-specific-tag scenarios.
- [x] 8.6 Implement clean evaluation: a cached bare mirror fetch, a reachability check, `git archive` extraction into a new temporary directory, the build time limit, the dependency policy, and every milestone plus arc regression through the group 7 harness entry point. Verify the build-depends-on-an-untracked-file and build-time-limit scenarios.
- [x] 8.7 Implement `evaluation_recorded` events (URL, path, SHA, content version, outcome per milestone, bench results, verdict), verified milestone passes, and the evaluation report with `--json` and exit codes. Verify the partial-pass and report-for-a-passing-submission scenarios with snapshots.
- [x] 8.8 Implement the completion gate: `complete` requires a passing evaluation and records the URL and SHA, and `submit` offers completion on a full core pass. Verify the local-checks-pass-but-nothing-evaluated and complete-after-a-passing-submission scenarios.
- [x] 8.9 Implement `handforge verify [id|--all]` with `verification_recorded` events (`pass`, `regressed`, `unreachable`) that never revoke completions. Verify the repository-deleted and newer-checks-after-a-content-update scenarios.
- [x] 8.10 Implement the check for notice files during evaluation (warnings for a missing `llms.txt` or `AGENTS.md`, suggesting `handforge repo guard`). Verify the notice-missing scenario.

## 9. AI guardrails

- [x] 9.1 Check the current formats against the official docs: Claude Code settings, permissions and the PreToolUse hook protocol; Codex `AGENTS.md`; Copilot instructions; Cursor rules and ignore files; Gemini; the AI settings of VS Code and Zed; LazyVim `.lazy.lua`; and the llmstxt.org `llms.txt` format. Record links and findings in `docs/guardrails.md`. Verify that the doc lists a source link for every guard file.
- [x] 9.2 Write the guard file templates for the `tutor` and `strict` levels, with one shared tutor-policy text, and the `llms.txt` templates (for the workspace and challenge repositories) in llmstxt.org format. Connect them to `init`, `start` (committed into the challenge repository), `handforge guard install` and `handforge repo guard`. Verify with snapshot tests and the instruction-files (workspace and challenge repository), tutor-policy, settings-installed, VS Code, switching-to-strict and llms.txt scenarios.
  - `handforge repo guard` (in `commands/repo.rs`, over `guard::repo_guard`) restores and commits a challenge repository's guard and notice files; `tests/submit.rs` covers it with the notice-missing scenario.
- [x] 9.3 Implement `handforge guard hook`: parse the tool-call JSON, normalize paths, find challenge repositories by their marker file (inside or outside the workspace), deny file tools, apply the Bash write heuristics with `shell-words`, apply the allowlist for notes, docs and journal, and return a deny reason in the hook protocol. Verify with table-driven tests over recorded payloads for every guard-hook scenario plus the heuristic cases (`sed -i`, `tee`, a heredoc, `python -c`, `cargo fix`, `cargo test`). Then manually confirm in a real Claude Code session that an edit to `challenges/*/src` is blocked.
  - [ ] Manual check still open: confirm in a real Claude Code session that an edit to `challenges/*/src` is blocked. The automated tests run the hook over recorded payloads only.
- [x] 9.4 Implement guard integrity (comparing SHA-256 with the rendered templates) for the workspace and every challenge repository in `guard status`, `status` and `doctor`, plus the `guard: off` indicator. Verify the guard-deleted, guard-edited and guards-off scenarios, and a modified `llms.txt` in a challenge repository.
- [x] 9.5 Add the hand-written statement and AI-use report to `complete`, and exclude `generated-code` completions from the hand-written streak. Verify the honest-generated-code-report scenario.
- [x] 9.6 Add an end-to-end test that runs `status`, `open`, `start`, `hint`, `check`, `bench`, `complete` and `quiz` under `unshare --net --map-root-user` with loopback up, and checks that `submit` fails with the needs-network message. Verify that it passes in Linux CI. This also covers the offline-operation and submitting-while-offline scenarios in content-distribution.

## 10. Learning progress

- [x] 10.1 Implement the status dashboard (the default command and `status [--json]`): active challenges with local and verified milestones, the linked repository and latest evaluation, the release time or held reason, quiz items due, streak, guard state, and the buffer, guard, no-repository and refresh-docs warnings. Verify with snapshot tests for the typical-week, no-repository-linked, buffer-running-low and track-complete scenarios.
- [x] 10.2 Implement `handforge stats [--json]`, including counts of verifiable and unverifiable completions. Verify the on-time-rate and streak scenarios end to end with `HANDFORGE_NOW`.
- [x] 10.3 Implement creating the retrospective journal on completion: a template, opening `$EDITOR`, `--no-retro`, and never overwriting an existing file. Verify the retro-created and existing-retro-kept scenarios.
- [x] 10.4 Implement `handforge quiz`: pick the questions that are due, reveal answers, record grades, and show when the next question is due. Verify with integration tests for the remembered, forgotten and nothing-due scenarios.
- [x] 10.5 Implement `handforge export --json` with `schema_version`, linked repositories and evaluated commit SHAs. Verify the export scenario and add a JSON schema snapshot test.

## 11. Notifications and GitHub integration

- [x] 11.1 Implement `handforge tick`: process due releases, send notifications once (tracked by `notification_sent` events), notify about held releases, content not ready and pause ends, and exit 0 when no notification service is available. Verify with a fake `Notifier` for the tick-twice, unlock-during-another-command, held and no-service scenarios.
- [x] 11.2 Implement the desktop notifier over D-Bus with `notify-rust`, the content of release notifications, and `handforge notify test`. Verify the content with a unit test, and check manually on Omarchy (mako) that the notification appears.
  - Checked on this Omarchy machine: the ignored `notifier::tests::desktop_notification` test delivered a D-Bus notification, accepted by Omarchy's current notification server (Quickshell, which replaced mako).
- [x] 11.3 Implement `notify install`, `uninstall` and `status` for systemd user units (`OnCalendar=hourly`, `Persistent=true`). Verify with a unit-file snapshot test, then manually check that `systemctl --user list-timers` shows the timer and that uninstall removes it.
  - [ ] Manual check still open: run `handforge notify install`, confirm `systemctl --user list-timers` shows `handforge-tick.timer`, then `handforge notify uninstall` and confirm it is gone. The automated test uses a fake `systemctl`.
- [x] 11.4 Implement the GitHub issue integration through the `gh` CLI: create on unlock with a milestone checklist and the `handforge` label, close on completion with a comment that links to the evaluated commit, retry later when pending, and warn without blocking on failure. Verify with a fake `gh` on `PATH` that records its arguments, for the opened, closed and not-authenticated scenarios.
- [x] 11.5 Implement the daily auto-update check in `tick` (`content.auto_update`, a 24-hour throttle, quiet failure, the same verification and atomic switch-over as `update`). Verify the new-content-before-the-release, offline-tick and auto-update-disabled scenarios against the local bundle fixture server.
- [x] 11.6 Implement `handforge report [id] [--milestone] "<message>"`, which opens a `content-issue` issue on `content.repo` through `gh` with the id, milestone, content version and message only. Verify with a fake `gh` that the issue body contains no curriculum text (the learner-reports-a-wrong-check scenario).

## 12. Default track catalog and the private reference repository

- [x] 12.1 Write `curriculum/systems/topics.toml` covering the topics of all 52 challenges in design D19, each with a skill area. Verify that `handforge author lint curriculum/systems` reports no topic errors.
- [x] 12.2 Write `curriculum/systems/track.toml` with the five tiers and 52 ids in order, plus `planned` manifests for weeks 7–52 (title, difficulty, kind, topics, skill areas, real-world system, arc and part, a one-paragraph summary). Verify that lint passes, `handforge roadmap` lists 52 entries in 5 tiers, and the frontend share is 4/52.
  - Note: weeks 1–6 also start as `planned` manifests with their catalog fields; group 14 turns them `ready`. Every catalog entry already declares its `harness` kinds (weeks 12, 20 and 43 declare `udp`, `browser` and `sim`), ahead of 13.1. The CI content lint is now unconditional.
- [ ] 12.3 Create the private GitHub repository `handforge-reference` **only after the user explicitly confirms**, add a read-only deploy key, and set the `REFERENCE_DEPLOY_KEY` secret in the public repository. Verify that a `workflow_dispatch` run of `content.yml` can check it out.

## 13. Authoring skill and gates without AI

- [x] 13.1 Add the `harness` field (check-harness kinds needed) to manifests and catalog entries, lint unknown kinds, and implement `handforge author capabilities` to list the kinds this CLI supports. Verify with lint fixtures, and check that weeks 12, 20 and 43 declare `udp`, `browser` and `sim` respectively.
- [x] 13.2 Implement `curriculum/pipeline.toml` parsing and validation, and `handforge author plan [--json]`: the target formula, track order, `max_per_run`, the manual-run override and the stop at a missing harness. It is pure and lives in `handforge-content`. Verify with unit tests for the scheduled-run, manual-run, on-target, behind-target, pipeline-disabled, invalid-configuration and UDP-harness-missing scenarios.
- [x] 13.3 Implement `handforge author gate [--base <ref>] [--local] [--json]`, which runs:
  - the scope check: allowed paths, catalog-fixed fields, and no reference-solution files
  - lint at `ready`
  - the oracle, with the reference checked out at the matching branch
  - the starter-negative checks
  - diagram and PDF rendering
  - a dry-run bundle

  Verify with fixtures for the agent-changes-difficulty, agent-edits-a-lint-rule, reference-code-in-public-PR, checks-pass-against-the-starter and oracle-fails-a-check scenarios.
  - Note: this also added `handforge author oracle <id>` (used by the gate and by group 14) and `handforge author diagrams [--check]` (which the `diagram/missing-render` lint message already referred to). Reference solutions live at `<checkout>/<track id>/<challenge id>/` and carry the `HANDFORGE-REFERENCE` marker.
- [x] 13.4 Write `docs/authoring-rubric.md` and `docs/review-verdict.schema.json`, and implement `handforge author verify-review <file>`. Verify with valid, failing and malformed verdict fixtures (the malformed-verdict scenario).
- [x] 13.5 Write the repository skills `.agents/skills/handforge-author-challenge/SKILL.md` and `.agents/skills/handforge-review-challenge/SKILL.md`, linked into `.claude/skills/`. Cover the procedure, file layout, gate loop, writing the reference in the private checkout, and the rule never to print content. Update root `llms.txt` and `AGENTS.md` with the pipeline's narrow exception for reference solutions. Verify by running the authoring skill locally on a throwaway fixture planned challenge, and confirming that `handforge author gate --local` passes and that nothing outside the allowed paths changed.
  - Verified on 2026-12-19 with a throwaway clone and a planned fixture challenge (`word-tally`, deleted afterwards): following the skill, `handforge author gate --local --challenge word-tally` passed all seven gates (render with Typst), only paths inside the challenge directory changed, the reference existed only in the throwaway reference checkout, and `verify-review` accepted a verdict.

## 14. Write the first six challenges (spoiler-safe)

Write each challenge with the `handforge-author-challenge` skill from group 13, and accept it only when `handforge author gate` and the rubric review pass. This is the same path the automated pipeline uses. Each challenge needs: a manifest; a brief; a guide; 1–3 hints per core milestone; at least 5 review questions; Mermaid or Graphviz sources with rendered SVGs; check suites for every milestone; a Rust starter; a bench file where relevant; and oracle validation. Don't paste brief, guide, hint, check or reference text into chat. Report only file names, lint results and oracle results.

- [ ] 14.1 Write `jq-lite` (oracle: `jq`). Verify that `handforge author lint` reports 0 errors at `ready` and `handforge author oracle jq-lite` passes every core check.
- [ ] 14.2 Write `grep-regex` (oracle: GNU `grep -E`). Verify the same way: 0 lint errors and every core check passing on the oracle.
- [ ] 14.3 Write `memcached-lite`. The oracle is `memcached` for the protocol cases and the reference solution for eviction and TTL cases. Verify 0 lint errors and every core check passing on both oracles.
- [ ] 14.4 Write `gzip` (oracle: GNU `gzip`). Verify 0 lint errors and every core check passing on the oracle.
- [ ] 14.5 Write `http-server` (oracle: the reference solution). Verify 0 lint errors and every core check passing on the reference.
- [ ] 14.6 Write `rate-limiter` (oracle: the reference solution). Verify 0 lint errors and every core check passing on the reference.
- [ ] 14.7 Render the PDFs for all six challenges and check them for layout problems: the cover, diagrams embedded, code blocks not overflowing. Verify that 12 PDFs exist (brief and guide per challenge) and each one has at least one embedded image.
- [ ] 14.8 Starting from each challenge's unmodified starter, run `handforge check`. Verify that the build succeeds, the `m1` checks fail with readable reports that point to the guide, and no policy errors appear.

## 15. Release and end-to-end check

- [x] 15.1 Add `.github/workflows/release.yml`, which builds binaries for `x86_64`/`aarch64` Linux and macOS on `v*` tags. Tag `v0.1.0` and verify that the release has all binaries attached.
  - Verified 2026-12-19: `v0.1.0` (run 50505538852) built all four targets, and the release has `handforge-<target>.tar.gz` plus `.sha256` for each, marked latest. The README's binary install lines, followed in a clean `HOME` on x86_64 Linux, print `handforge 0.1.0`, and the checksum matches.
- [x] 15.2 Tag `content-v0.1.0`. Verify that the bundle and `content-index.json` are published, and that `handforge update` installs them in a clean `HOME`.
  - Verified 2026-12-19: `content-v0.1.0` (run 50505581407) published `handforge-content-0.1.0.tar.gz` and `content-index.json`, not marked latest. The catalog has 0 ready challenges. The workflow's own clean-`HOME` check ran before GitHub listed the new release and failed; `handforge update` in a clean `HOME` then printed `installed content 0.1.0` and wrote `content/0.1.0/manifest.json`. content.yml now retries that check for a minute, and a re-run uploads to the existing release.
- [x] 15.3 Add a scripted end-to-end test for CI (no desktop notification) that runs in a temporary `HOME`. It covers: `init --yes`, `status`, `open --viewer html`, `start`, a failing `check` on the starter, `hint`, a guard hook denial, `repo link` to a local anonymous smart-HTTP remote, `submit` refusing unpushed commits, `submit --push` evaluating the starter as incomplete, `roadmap`, a simulated week passing with `HANDFORGE_NOW`, and the second release. Verify that it passes in CI.
  - Verified: `tests/e2e.rs::weekly_loop_end_to_end` passes locally and in CI (`ci (linux)`).
- [x] 15.4 Finish the README quickstart: install, `handforge init`, the weekly loop (`start` → write code → `check` → push → `submit` → `complete`), why challenge repositories must be public, `notify install`, and how the AI guardrails and `llms.txt` work. Verify by following it in a clean `HOME` and confirming every command runs as written.
  - Verified: `tests/e2e.rs::readme_commands_run_as_written` runs every `handforge`/`cd`/`git` line of the README's shell blocks in a clean `HOME` (with fakes for `gh`, `systemctl` and notifications), and it caught one bug (`git push -u origin HEAD`). The binary install lines are verified under 15.1.

## 16. Automated weekly content pipeline

- [ ] 16.1 **After the user explicitly confirms**, set up these pipeline credentials and protections:
  - the Claude credential secret (`ANTHROPIC_API_KEY` or `CLAUDE_CODE_OAUTH_TOKEN`)
  - `CONTENT_BOT_TOKEN`, a GitHub App token or fine-grained PAT scoped to this repository
  - `REFERENCE_WRITE_KEY`, a write deploy key on `handforge-reference`
  - branch protection on `main` requiring `ci` and `content-gates`, with auto-merge allowed

  Verify with `gh secret list` (names only) and `gh api repos/{owner}/{repo}/branches/main/protection`.
  - Done 2026-12-19, after the user confirmed: the private `handforge-reference` repository, its deploy keys `content-gates` (read-only, secret `REFERENCE_DEPLOY_KEY`) and `content-pipeline` (write, secret `REFERENCE_WRITE_KEY`), auto-merge with squash and delete-on-merge, and protection on `main` requiring `ci (linux)` and `content-gates` (admins may bypass). Still open: the user sets the Claude credential and `CONTENT_BOT_TOKEN`.
- [ ] 16.2 Add `.github/workflows/content-gates.yml`, which runs on pull requests labeled `content-pipeline` with no write secrets: `handforge author gate --base origin/main --json`, the review step (a fresh Claude Code run with `handforge-review-challenge`), and `author verify-review`. It writes the spoiler-free gate table into the pull request description. Verify that a test pull request touching `crates/` fails the scope gate, and that a fixture challenge passes.
  - It runs on `workflow_run` after `ci`, because GitHub blocks `pull_request_target` in public repositories by default since December 2026. `ci` re-runs on label and ready-for-review changes, so the gates do too. `content-merged.yml` runs on pushes to `main`.
  - Verified 2026-12-19: the test pull request #1, which touches `crates/`, got the status `content-gates: failure` (run 50505467890). The scope gate failed, the review was skipped, the gate table was written into the description with counts only, and `needs-maintainer` and `needs-attention` were added. Still open: a passing fixture challenge, which needs the Claude credential for the review; the first real run covers it.
- [x] 16.3 Add `.github/workflows/content-author.yml` (schedule `0 3 * * 0`, plus `workflow_dispatch` with `challenge`, `count`, `revise`, `issue` and `dry_run` inputs, plus `issues: labeled` for `content-issue` with an actor-permission check). It covers:
  - the plan job, and the authoring job per challenge, using `anthropics/claude-code-action` with the model and effort from `pipeline.toml`
  - tool permissions and allowed paths, max turns and the spending cap
  - the loop of authoring, gates and review up to `max_attempts`
  - pushing the branch and opening a spoiler-free pull request with the bot token

  Check the action's inputs and the CLI flags against current Claude Code docs, and record the links in `docs/content-pipeline.md`. Verify with a `dry_run` dispatch against a fixture planned challenge, which produces a green local gate and no pull request.
  - Implemented with the Claude Code CLI in print mode (`.github/scripts/pipeline.sh`) instead of `anthropics/claude-code-action`; the reasons and the doc links are in `docs/content-pipeline.md`. It adds `fixture` and `fixture_mode` inputs for runs without AI or secrets.
  - Verified 2026-12-19: a `fixture` dispatch (run 50502479241) planned `toy-kv`, passed every gate (render with real mmdc and typst) and the review, spent $0.50 of $5.0, and pushed nothing. A dry run with real Claude follows once the Claude credential is set.
- [x] 16.4 Implement the post-merge steps: merge the matching `handforge-reference` branch, bump the content minor version, and push the `content-v*` tag with the bot token so `content.yml` publishes. Verify on a test run that the tag triggers `content.yml` and the bundle appears in Releases (the all-gates-pass and reference-merged-with-content scenarios).
  - Verified 2026-12-19 with the first real challenge (`jq-lite`, PR #2, admin-merged because its review ran locally): `content-merged` (run 50520399243) merged the reference branch, tagged `content-v0.2.0` and started `content.yml` with a dispatch (see 16.9). That run (50520848169) passed the oracle and published the bundle. Its clean-HOME check failed only because GitHub's anonymous rate limit answered 403; `update` now sends `GITHUB_TOKEN` when set, and a clean-HOME `handforge update` installed 0.2.0.
- [x] 16.5 Implement failure handling: draft pull request plus the `needs-attention` label plus a spoiler-free issue, resuming from the existing branch on the next run, and the blocked-harness issue. Verify with a dispatch against a fixture challenge whose oracle can't pass (the attempts-exhausted scenario), and with a fixture that needs an unsupported harness kind.
  - Verified 2026-12-19 with `fixture_mode` dispatches: `broken-oracle` (run 50506123940) failed on `oracle` after 2 attempts, the second with feedback; `blocked-harness` (run 50506140181) stopped the plan at week 1 on `udp`, named the issue, and wrote nothing. The draft pull request, the `needs-attention` issue, the blocked-harness issue and the resume from a pushed branch are covered by `tests/pipeline.rs` with a fake `gh`.
- [ ] 16.6 Implement revision runs (`revise` and `issue` inputs, and the labeled-issue trigger) on `content/<id>-fix-<n>` branches, closing the issue on merge. Verify the report-fixed-automatically and label-from-an-outsider scenarios with a fixture `content-issue`.
- [x] 16.7 Add a usage summary for each challenge (model, turns, tokens, estimated cost) to the workflow run summary, and enforce the spending cap. Verify the cap-reached scenario with a deliberately tiny cap on a dry run.
  - Verified 2026-12-19: a `fixture_mode=cap` dispatch (run 50506605391) stopped `toy-kv` at the spending cap after 1 attempt, wrote no pull request, and its run summary has the usage table with the cap row. `tests/pipeline.rs::the_spending_cap_stops_the_run` also covers a cap smaller than one call (`HF_BUDGET_USD=0`: no AI call at all).
- [ ] 16.8 Document the pipeline in `docs/content-pipeline.md` and the README, including the GitHub notification setting for the learner (issues and releases only). Then set `schedule_start` to the date the user ran `handforge init`, set `enabled = true`, and trigger the first real run. Verify that `stream-analytics` (week 7) merges without human action, `content-v0.2.0` is published, the user's `tick` installs it, and no notification the user received contained curriculum text.
- [x] 16.9 Add the local runner `.github/scripts/pipeline-local.sh` (with `pipeline-container.sh` and `.github/pipeline/Containerfile`) and OpenRouter support (`OPENROUTER_API_KEY`, here and in the workflows). `content-merged` starts `content.yml` with a dispatch instead of the bot token. Verify that `--fixture` passes in the container with every gate (render included), that `--check` passes with the user's key and shows whether the cost is counted, and that `tests/pipeline.rs` covers publishing from bundles.
  - Verified 2026-12-19: `--fixture` in the container passed every gate with real mmdc and typst; `--check` answered through OpenRouter with the cost counted; `tests/pipeline.rs` covers publishing from clean repositories fetched from the bundles. The first real local run wrote `jq-lite` in 2 attempts for $7.54 and opened PR #2.

## Workflow follow-up

- Run `openspec validate add-handforge-mvp --strict`, verify the implementation against the specs, then archive the change with `openspec archive add-handforge-mvp`.
- The content pipeline now writes weeks 7–52 automatically. Watch for `needs-attention` and "blocked" issues, which carry no spoilers.
- Propose harness changes before the pipeline reaches them: UDP before week 12, the browser harness before week 20, and the network simulator before week 43. These are tool changes, so reviewing them spoils nothing.
