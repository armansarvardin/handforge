# Spec Delta

## Purpose

Gives the learner one local, git-tracked workspace. Challenges are scaffolded there, each as its own git repository that will be published, solutions are written there by hand, and progress is recorded there in a portable format that will last.

## ADDED Requirements

### Requirement: Workspace initialization
`handforge init [path]` SHALL create a workspace at the path, by default `~/handforge`. A workspace contains:
- the files `handforge.toml` (configuration), `.handforge/progress.jsonl` (progress log) and `README.md`
- the directories `challenges/` and `journal/`
- the AI guard files for the configured guard level, plus `llms.txt`

The command SHALL also initialize a git repository with an initial commit. That repository SHALL ignore `challenges/`, because every challenge is its own repository.

#### Scenario: Fresh workspace
- **WHEN** the learner runs `handforge init ~/handforge --yes` and the directory does not exist
- **THEN** the directory is created with the configuration, progress log, README, `challenges/`, `journal/`, guard files and `llms.txt`
- **AND** it is a git repository with one commit containing those files, whose `.gitignore` excludes `challenges/`

#### Scenario: Non-empty directory that is not a workspace
- **WHEN** the learner runs `handforge init` on a non-empty directory that has no `handforge.toml`
- **THEN** the command refuses without writing anything, explains why, and exits non-zero

#### Scenario: Re-running init on an existing workspace
- **WHEN** the learner runs `handforge init` on an existing workspace whose guard files were deleted
- **THEN** the missing files are restored
- **AND** the configuration, progress log, challenges and journal are left unchanged

### Requirement: Guided and non-interactive setup
`handforge init` SHALL prompt for the track, time zone, release weekday and time, active-challenge limit, document viewer, default language and guard level, offering a default for each. `--yes` SHALL accept all defaults, and command-line flags SHALL override individual answers.

#### Scenario: Defaults accepted
- **WHEN** the learner runs `handforge init --yes`
- **THEN** the workspace uses track `systems`, the system time zone, Monday at 09:00, `max_active = 2`, viewer `terminal`, language `rust` and guard level `tutor`

#### Scenario: Flag override
- **WHEN** the learner runs `handforge init --yes --release-day sat --release-time 10:00`
- **THEN** the configuration has release weekday Saturday and release time 10:00, with defaults for everything else

### Requirement: Workspace discovery
Commands SHALL find the workspace in this order:
1. Search upward from the current directory for `handforge.toml`.
2. Use the `HANDFORGE_WORKSPACE` environment variable.
3. Use the default path `~/handforge`.

If none of these is a workspace, commands SHALL print an error suggesting `handforge init`.

#### Scenario: Running inside a challenge directory
- **WHEN** the learner runs `handforge check` inside `~/handforge/challenges/05-http-server/src`
- **THEN** the command uses the workspace at `~/handforge` and the challenge `http-server`

#### Scenario: No workspace anywhere
- **WHEN** no workspace is found by any method
- **THEN** the command prints an error suggesting `handforge init` and exits non-zero

### Requirement: Configuration file
`handforge.toml` SHALL hold: learner name and id, track, time zone, release weekday and time, `max_active`, viewer, default language, guard level, the content source, notification settings, git options, submission settings (repository owner, name prefix, build time limit) and benchmark scale. Invalid values SHALL be reported with the key, the bad value and the allowed values.

#### Scenario: Invalid weekday
- **WHEN** `handforge.toml` contains `release_day = "funday"`
- **THEN** every command fails with an error naming `release_day`, the value `funday`, and the allowed values `mon` through `sun`

### Requirement: Scaffolding a challenge
`handforge start [id] [--lang <language>]` SHALL scaffold an unlocked challenge as its own git repository in `challenges/<nn>-<slug>/`. `nn` is the learner's own unlock sequence number. By default it scaffolds the oldest unlocked challenge that hasn't been started. The repository holds the starter, a handforge marker file, `docs/`, `NOTES.md`, and guard and notice files. All of these go into an initial commit, and a started event is recorded.

#### Scenario: Starting week one in Rust
- **WHEN** the learner runs `handforge start` with `jq-lite` unlocked and not started
- **THEN** `challenges/01-jq-lite/` is created as a git repository with `Cargo.toml`, `src/main.rs`, `NOTES.md`, the handforge marker file, `llms.txt`, the agent instruction files and `docs/` containing the brief, guide and diagrams
- **AND** the only body in `src/main.rs` is a `todo!()` placeholder
- **AND** the repository has one commit containing these files

#### Scenario: No public repository linked yet
- **WHEN** the learner runs `handforge start` without `--repo` or `--create-repo`, in non-interactive mode
- **THEN** the challenge is scaffolded without a linked repository
- **AND** the output reminds the learner that `handforge submit` needs a public repository, linked with `handforge repo link` or created with `handforge repo create`

#### Scenario: Locked challenge refused
- **WHEN** the learner runs `handforge start redis-protocol` before it is unlocked
- **THEN** the command refuses, shows the projected unlock date, and exits non-zero

#### Scenario: Unsupported language
- **WHEN** the learner runs `handforge start --lang go` for a challenge that supports only `rust`
- **THEN** the command lists the supported languages and exits non-zero

### Requirement: Arc continuation
Starting a later part of an arc SHALL reuse the arc's existing project directory and repository. It SHALL add that part's documents under `docs/part-<n>/` without changing the learner's files. If no earlier part exists, the arc's base starter SHALL be scaffolded, with a warning.

#### Scenario: Starting part two of an arc
- **GIVEN** the learner completed `redis-protocol` in `challenges/09-redis/`
- **WHEN** the learner runs `handforge start redis-data-persistence`
- **THEN** `challenges/09-redis/docs/part-2/` is created with the part-two documents
- **AND** no file the learner wrote is modified

### Requirement: Learner code is never overwritten
No handforge command SHALL modify or delete a file the learner created or edited in a challenge directory. Only files in `docs/` that handforge manages may be refreshed, and only with `handforge start --refresh-docs`.

#### Scenario: Refreshing documents after a content update
- **WHEN** the learner runs `handforge start --refresh-docs` for a started challenge
- **THEN** only files in that challenge's `docs/` directory are replaced
- **AND** every other file is unchanged

### Requirement: Append-only progress log
Progress SHALL be stored in `.handforge/progress.jsonl`, one JSON event per line. Each event has a schema version, a UTC timestamp, the learner id and an event type. Events SHALL only ever be appended, and all derived state SHALL be rebuilt from the log. A corrupt line SHALL cause an error that gives its line number, and no data SHALL be dropped silently.

#### Scenario: Corrupt line
- **WHEN** line 14 of the progress log is not valid JSON
- **THEN** commands fail with an error naming line 14 of `.handforge/progress.jsonl`, and do not rewrite the file

#### Scenario: Event from a newer version
- **WHEN** the progress log contains an event type this version of handforge does not know
- **THEN** read-only commands work and print a warning to upgrade
- **AND** commands that would append events refuse until handforge is upgraded

### Requirement: Learner identity
`handforge init` SHALL generate a stable learner id and store it in the configuration together with a display name. Every progress event SHALL carry the learner id, so the log can later be synced or merged with other learners' data.

#### Scenario: Events carry the learner id
- **WHEN** any event is appended to the progress log
- **THEN** the event's `learner_id` equals the id stored in `handforge.toml`

### Requirement: Optional auto-commit
When `git.auto_commit = true`, each milestone that passes locally for the first time SHALL create a commit in the challenge repository, with the message `handforge: <challenge-id> <milestone-id> passed`. Auto-commit SHALL be off by default. handforge SHALL push only when the learner runs `handforge submit --push`.

#### Scenario: Milestone passed with auto-commit on
- **GIVEN** `git.auto_commit = true`
- **WHEN** `handforge check` passes milestone `m2` of `http-server` for the first time
- **THEN** a commit with the message `handforge: http-server m2 passed` is created
- **AND** nothing is pushed to any remote
