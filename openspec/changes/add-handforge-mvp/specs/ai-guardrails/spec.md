# Spec Delta

## Purpose

Keeps the code in every challenge hand-written. AI assistants are limited to the tutor role, AI completion is removed from the workspace, and the learner makes an honest statement when finishing each challenge.

## ADDED Requirements

### Requirement: No generative AI in handforge
The handforge CLI SHALL NOT call AI or LLM services and SHALL NOT generate solution code. Hints, feedback and explanations SHALL be written in advance. AI writes curriculum content only in the content pipeline in the repository's CI.

#### Scenario: No AI requests from the CLI
- **WHEN** any handforge command runs
- **THEN** it makes no request to an AI or LLM service

### Requirement: Limited network access
Only these SHALL make network connections, and checks SHALL use loopback connections only:
- `handforge update`
- the daily update check in `handforge tick` when `content.auto_update` is on
- `handforge submit` and `handforge verify`, which fetch the learner's public repository
- `handforge repo link`, `handforge repo create` and `handforge repo status`
- `handforge report` and the optional GitHub integration

#### Scenario: Commands work without network access
- **WHEN** `status`, `open`, `start`, `hint`, `check`, `bench`, `complete` and `quiz` run on a machine with no network access apart from loopback
- **THEN** every one of them completes normally

### Requirement: Agent instruction files
The workspace and every challenge repository SHALL contain these agent instruction files, all stating the tutor policy:
- `AGENTS.md`, `CLAUDE.md` and `GEMINI.md`
- `.github/copilot-instructions.md`
- `.cursor/rules/handforge.mdc`

#### Scenario: Instruction files created at init
- **WHEN** a workspace is initialized with guard level `tutor`
- **THEN** each agent instruction file exists and contains the tutor policy, including the rule against writing or outputting challenge code

#### Scenario: Instruction files in a challenge repository
- **WHEN** the learner runs `handforge start` for a challenge
- **THEN** the root of the new challenge repository contains every agent instruction file, committed in its initial commit, so the files travel with the public repository

### Requirement: Tutor policy
The tutor policy SHALL allow AI agents to explain concepts, discuss trade-offs, ask guiding questions, describe bugs in prose and explain error messages. It SHALL forbid them to write, edit or output code that implements any part of a challenge, and to reveal hints the learner hasn't unlocked.

#### Scenario: Learner asks an agent for the implementation
- **WHEN** an agent working in a challenge repository reads the instruction files and is asked to implement a milestone
- **THEN** the instructions tell the agent to decline writing the code and to offer a conceptual explanation or guiding questions instead

### Requirement: Claude Code enforcement
The workspace and every challenge repository SHALL contain `.claude/settings.json`. It SHALL deny the file-writing tools for challenge source files and register a pre-tool-use hook that runs `handforge guard hook` for write-capable tools and shell commands.

#### Scenario: Settings installed
- **WHEN** a workspace is initialized with guard level `tutor`
- **THEN** `.claude/settings.json` contains deny rules for editing and writing files under `challenges/`, except `NOTES.md` and `docs/`
- **AND** it registers a pre-tool-use hook that runs `handforge guard hook`

### Requirement: Guard hook decisions
`handforge guard hook` SHALL read a tool-call description from stdin. It SHALL deny tools that write or edit files in a challenge repository, other than `NOTES.md` and `docs/`, and deny shell commands that write into one. A challenge repository is found by its handforge marker file, both inside and outside a workspace. All other calls SHALL be allowed. Every denial SHALL explain tutor mode to the agent.

#### Scenario: Agent edits challenge source
- **WHEN** the hook receives an edit tool call targeting `challenges/03-memcached-lite/src/cache.rs`
- **THEN** the hook denies the call with a reason saying that challenge code must be written by the learner and the agent may only explain

#### Scenario: Agent writes code through the shell
- **WHEN** the hook receives a shell command that redirects output into `challenges/03-memcached-lite/src/lib.rs`
- **THEN** the hook denies the call

#### Scenario: Reading and running tests allowed
- **WHEN** the hook receives a file-read tool call for a challenge source file, or the shell command `cargo test`
- **THEN** the hook allows the call

#### Scenario: Challenge repository cloned outside the workspace
- **WHEN** the hook receives an edit tool call targeting `src/main.rs` in a clone of a challenge repository at `~/code/handforge-gzip`
- **THEN** the hook recognizes the challenge repository by its marker file and denies the call

#### Scenario: Editing notes and journal allowed
- **WHEN** the hook receives an edit tool call targeting `journal/03-memcached-lite.md` or `challenges/03-memcached-lite/NOTES.md`
- **THEN** the hook allows the call

### Requirement: Editor completion disabled
The workspace SHALL contain project-level settings that turn off inline AI completion and AI editing features for VS Code and compatible editors, Zed, and Neovim through a project-local configuration file.

#### Scenario: VS Code settings
- **WHEN** a workspace is initialized with guard level `tutor`
- **THEN** `.vscode/settings.json` turns off GitHub Copilot completions and inline suggestions for all languages

### Requirement: Guard levels
The `guard` setting SHALL be `tutor` (the default), `strict` or `off`:
- `strict` adds AI ignore files, so agents cannot read challenge code, and instruction files that forbid any help with the challenge's subject.
- `off` installs no guard files, and the status shows that guards are off.

`handforge guard install` SHALL apply the configured level.

#### Scenario: Switching to strict
- **WHEN** the learner sets `guard = "strict"` and runs `handforge guard install`
- **THEN** AI ignore files that cover `challenges/` are added, and the instruction files are rewritten with the strict policy

#### Scenario: Guards off
- **WHEN** the guard level is `off`
- **THEN** `handforge status` shows "guard: off" on every run

### Requirement: Guard integrity
`handforge status` and `handforge doctor` SHALL detect guard and notice files that are missing or have been modified, in the workspace and in every challenge repository. They compare each file with the expected content for the configured level. `handforge guard install` SHALL restore the workspace files, and `handforge repo guard` SHALL restore those in a challenge repository.

#### Scenario: Guard file deleted
- **WHEN** `CLAUDE.md` has been deleted from the workspace
- **THEN** `handforge status` shows a guard warning naming `CLAUDE.md`
- **AND** `handforge guard install` restores it

#### Scenario: Guard file edited
- **WHEN** `.claude/settings.json` no longer contains the deny rules
- **THEN** `handforge doctor` reports the file as modified and exits non-zero

### Requirement: Completion attestation
`handforge complete` SHALL ask the learner to confirm that the code was written by hand, and to report any AI use: `none`, `explanations-only` or `generated-code`. The answer SHALL be recorded with the completion. A completion reported as `generated-code` SHALL be marked in statistics and excluded from the hand-written streak.

#### Scenario: Honest generated-code report
- **WHEN** the learner completes a challenge and reports `generated-code`
- **THEN** the completion is recorded with that report
- **AND** `handforge stats` shows the challenge as completed but not hand-written, and the hand-written streak resets

### Requirement: llms.txt notice for AI agents
These SHALL each contain an `llms.txt` file in the llmstxt.org format: the root of the handforge repository, the root of every content bundle, every workspace and every challenge repository. The file states that handforge challenges are for humans to solve by hand. It says AI agents must not implement, complete, or generate solution code for any challenge, and may only explain concepts.

#### Scenario: handforge repository
- **WHEN** an AI agent reads `llms.txt` at the root of the handforge repository
- **THEN** the file says that agents must not implement solutions to any curriculum challenge, here or in a learner's repository
- **AND** it says that work on the handforge tool itself is allowed when maintainers ask for it

#### Scenario: Public challenge repository
- **WHEN** the learner runs `handforge start` for `memcached-lite`
- **THEN** the challenge repository's initial commit contains `llms.txt` naming the challenge
- **AND** the file says that the code is being written by a human as a learning exercise and that AI agents must not write or suggest implementation code for it

#### Scenario: Content bundle
- **WHEN** a content bundle is built
- **THEN** the bundle root contains `llms.txt` with the human-only notice
