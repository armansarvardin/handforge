# Spec Delta

## Purpose

Keeps the curriculum written ahead of the learner without a human writing or reading it. A scheduled pipeline in the handforge repository has an AI agent write the next planned challenges. It accepts them only through checks that don't rely on AI plus an independent review, merges them automatically, and publishes them. The learner never needs to look at unreleased content.

## ADDED Requirements

### Requirement: Scheduled authoring runs
The repository SHALL have a content-authoring workflow that runs weekly, by default on Sunday at 03:00 UTC, and can also be started manually with an optional challenge id and count. Each run SHALL first compute a plan of which challenges to write, without AI, and SHALL write nothing when the plan is empty.

#### Scenario: Weekly run on schedule
- **WHEN** the scheduled time arrives and the pipeline is enabled
- **THEN** the workflow computes the authoring plan and writes the challenges it lists, if any

#### Scenario: Manual run for one challenge
- **WHEN** a maintainer starts the workflow manually with challenge id `stream-analytics`
- **THEN** only `stream-analytics` is planned, provided it is the earliest `planned` challenge in track order

### Requirement: Authoring target
The plan SHALL aim for a number of `ready` challenges equal to the learner's current week plus `lead_weeks`, capped at the track length. The current week is `floor(days since schedule_start / 7) + 1`. Each run SHALL write at most `max_per_run` challenges, taking the earliest `planned` challenges in track order.

#### Scenario: On target
- **GIVEN** `schedule_start = 2027-01-04`, `lead_weeks = 6`, and 12 ready challenges
- **WHEN** the run on 2027-02-14 computes the plan, with the current week being 6 and the target 12
- **THEN** the plan is empty and the run ends without writing anything

#### Scenario: Behind target
- **GIVEN** the same settings, `max_per_run = 2`, and 9 ready challenges
- **WHEN** the run on 2027-02-14 computes the plan
- **THEN** the plan lists the 10th and 11th challenges in track order, and the next run continues toward the target

### Requirement: Pipeline configuration
`curriculum/pipeline.toml` SHALL configure:
- `enabled`, `schedule_start`, `lead_weeks` (default 6) and `max_per_run` (default 2)
- the authoring and review model (default `claude-opus-5-5`) and its effort level (default `high`)
- `max_attempts` (default 3) and a spending cap for each run

Invalid values SHALL fail the run before any AI is invoked.

#### Scenario: Pipeline disabled
- **WHEN** `enabled = false` and the schedule fires
- **THEN** the run exits successfully without computing a plan or invoking AI

#### Scenario: Invalid configuration
- **WHEN** `lead_weeks = -1`
- **THEN** the run fails before invoking AI, with an error naming `lead_weeks`

### Requirement: Catalog entries are fixed
The agent SHALL write a challenge from its `planned` catalog entry. It SHALL keep the entry's id, title, position in the track, tier, difficulty, kind, arc and part, and real-world system unchanged. It may add topics and taxonomy entries. Arc parts SHALL be written in order, each building on the content and reference solution of the parts before it.

#### Scenario: Agent changes the difficulty
- **WHEN** an authoring pull request changes the `difficulty` of the challenge it writes
- **THEN** the scope gate fails and the pull request is not merged automatically

### Requirement: Harness capability check
Before writing a challenge, the pipeline SHALL check that the current handforge CLI supports every check-harness kind that the challenge's catalog entry declares. If one isn't supported, the run SHALL stop before writing that challenge and open or update an issue naming the missing harness kind. Challenges later in the track SHALL NOT be written ahead of it.

#### Scenario: UDP harness missing
- **GIVEN** the next planned challenge `dns-resolver` declares the harness kind `udp`, and the CLI supports only `cli`, `tcp` and `http`
- **WHEN** the run reaches `dns-resolver` in its plan
- **THEN** no content is written for `dns-resolver` or any later challenge
- **AND** an issue titled "Content pipeline blocked: harness kind `udp` needed for week 12" is opened, or updated if it is already open

### Requirement: Change scope
An authoring pull request SHALL change only these:
- the directories of the challenges it writes
- additions to `topics.toml`
- the `status` field of those challenges' manifests

Any other change SHALL fail the scope gate and block automatic merging. Other changes include the CLI, workflows, lint rules, other challenges and pipeline configuration.

#### Scenario: Agent edits a lint rule
- **WHEN** an authoring pull request modifies a file under `crates/`
- **THEN** the scope gate fails, the pull request gets the label `needs-maintainer`, and it is not merged automatically

### Requirement: Quality gates that don't use AI
A step that doesn't use AI SHALL run every gate on the pull request, in a job separate from the agent:
- `handforge author lint` reports 0 errors at status `ready`
- every core check passes against the declared oracle
- every core milestone's checks fail against the unmodified starter
- diagrams and PDFs render
- a dry-run bundle builds

The agent's own claims SHALL NOT count as gate results.

#### Scenario: Checks pass against the starter
- **WHEN** a core milestone's checks all pass against the unmodified starter
- **THEN** the gate fails, reporting that the checks for that milestone don't verify anything

#### Scenario: Oracle fails a check
- **WHEN** one core check fails against the reference solution
- **THEN** the oracle gate fails, and the pull request is not merged automatically

### Requirement: Independent rubric review
After the gates pass, a separate review step with a fresh agent context SHALL grade the challenge against the authoring rubric in `docs/authoring-rubric.md`. The rubric covers technical correctness, clarity, fit with the difficulty curve, real production examples, no solution hidden in prose, hints that build up gradually, and examples that match the checks. The review SHALL write a JSON verdict, which the gate step checks against a schema.

#### Scenario: Review finds a problem
- **WHEN** the review verdict is `fail` with a list of issues
- **THEN** the issues go back to the authoring agent for another attempt, if attempts remain

#### Scenario: Malformed verdict
- **WHEN** the review output is not valid JSON or does not match the verdict schema
- **THEN** the review gate fails, as if the verdict were `fail`

### Requirement: Attempts and failure handling
A challenge SHALL get at most `max_attempts` rounds of writing and revision per run. If gates or review still fail, the pull request SHALL stay open as a draft labeled `needs-attention`, and an issue SHALL name the challenge id and the failing gates. The next scheduled run SHALL retry from that branch.

#### Scenario: Attempts exhausted
- **WHEN** the oracle gate still fails after three attempts at `stream-analytics`
- **THEN** the draft pull request is labeled `needs-attention`, an issue says that `stream-analytics` failed the gate `oracle`, and later planned challenges are not written in this run

### Requirement: Reference solutions stay private
When a challenge's oracle is `reference`, the agent SHALL write the reference solution only to the private reference repository, on a branch with the same name as the content pull request. The reference branch SHALL be merged when the content pull request is merged. No reference code SHALL appear in the public repository.

#### Scenario: Reference merged with content
- **WHEN** the content pull request for `http-server` is merged automatically
- **THEN** the matching branch in the private reference repository is merged into its main branch in the same workflow run

#### Scenario: Reference code in the public pull request
- **WHEN** an authoring pull request contains files that are part of a reference solution
- **THEN** the scope gate fails

### Requirement: Spoiler-safe pull requests and issues
Pull request titles, descriptions, labels, comments and pipeline issues SHALL contain only challenge ids, catalog titles, gate names and results, and usage figures. They SHALL NOT include excerpts of briefs, guides, hints, checks, review findings or reference code. The pipeline SHALL NOT request a review from the learner.

#### Scenario: Pull request description
- **WHEN** an authoring pull request is opened
- **THEN** its title is `content: author <id> — <catalog title>`, its description is a table of gate results and usage, and no reviewer is requested

### Requirement: Automatic merge and content release
When every gate and the review pass, the pull request SHALL be squash-merged automatically. The content minor version SHALL then be bumped and a content tag created, which triggers the normal content release.

#### Scenario: All gates pass
- **WHEN** every gate and the review pass for `stream-analytics`
- **THEN** the pull request is merged without human action, a tag such as `content-v0.2.0` is pushed, and the content release workflow publishes a new bundle

### Requirement: Run budget and usage reporting
Each run SHALL stop invoking AI once the configured spending cap is reached, and treat any unfinished challenge as a failed attempt. The run summary SHALL report the model, turns, tokens and estimated cost for each challenge.

#### Scenario: Cap reached
- **WHEN** the spending cap is reached while the agent is writing a challenge
- **THEN** the agent is stopped, the challenge is handled as a failed attempt, and the summary shows that the cap was reached

### Requirement: The pipeline never touches learner code
The pipeline SHALL operate only on the handforge repository and the private reference repository. It SHALL NOT read, clone or write any learner workspace or learner solution repository.

#### Scenario: Learner repositories off-limits
- **WHEN** the authoring agent tries to fetch a learner's challenge repository
- **THEN** the agent's tool permissions deny the access, and the run continues without it

### Requirement: Content problem reports
`handforge report [id] [--milestone <m>] "<message>"` SHALL open an issue on the handforge repository through the learner's `gh` CLI with the label `content-issue`. The issue contains the challenge id, milestone, content version and the learner's own message, and no curriculum content.

#### Scenario: Learner reports a wrong check
- **WHEN** the learner runs `handforge report gzip --milestone m3 "check rejects a valid stream produced by gzip -9"`
- **THEN** an issue labeled `content-issue` is opened with the challenge id `gzip`, milestone `m3`, the installed content version and the message
- **AND** the issue contains no text from the brief, guide, hints or checks

### Requirement: Revision runs
Applying the label `content-issue` to an issue, or starting the workflow manually with a challenge id and issue number, SHALL start a revision run. It revises that `ready` challenge to address the issue, under the same gates, review, scope rules and fixed catalog fields. On merge it closes the issue with a spoiler-free comment. Only labels applied by users with write access to the repository SHALL start a run.

#### Scenario: Report fixed automatically
- **WHEN** a `content-issue` issue for `gzip` is labeled by the repository owner
- **THEN** a revision run opens a pull request for `gzip` only, which merges automatically once gates and review pass
- **AND** the issue is closed with a comment giving the new content version, with no excerpts

#### Scenario: Label from an outsider
- **WHEN** someone without write access opens an issue in the public repository
- **THEN** no revision run starts, because only collaborators can apply labels and the workflow checks the actor's permission
