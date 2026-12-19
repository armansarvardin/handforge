# Spec Delta

## Purpose

Judges completion by what the learner actually published. handforge fetches the learner's public solution repository at a pushed commit, builds it from a clean checkout, and runs the full acceptance suite, so every completion points to public code anyone can verify.

## ADDED Requirements

### Requirement: Public solution repository per challenge
Each started challenge SHALL be linked to one public git repository. An arc shares one repository. A link may name a subdirectory for learners who keep several challenges in one repository. `handforge repo link <url> [--path <dir>]` and `handforge start --repo <url>` SHALL link an existing repository and record a repo-linked event.

#### Scenario: Linking an existing repository
- **WHEN** the learner runs `handforge repo link https://github.com/alice/my-jq` inside `challenges/01-jq-lite/`
- **THEN** `jq-lite` is linked to that repository and a repo-linked event is recorded
- **AND** `handforge repo status` shows the URL and the path `.`

#### Scenario: Arc parts share the repository
- **GIVEN** `redis-protocol` is linked to `https://github.com/alice/handforge-redis`
- **WHEN** the learner starts `redis-data-persistence`
- **THEN** the new part is linked to the same repository without asking

### Requirement: Creating the public repository
`handforge start --create-repo` and `handforge repo create` SHALL create a public GitHub repository through the learner's authenticated `gh` CLI. It is named with the configured prefix plus the challenge or arc id, for example `handforge-jq-lite`. The command SHALL set it as the challenge repository's `origin` and link it. In interactive mode, the learner SHALL confirm before the repository is created.

#### Scenario: Create on start
- **WHEN** the learner runs `handforge start --create-repo` for `jq-lite`, `gh` is authenticated as `alice`, and the learner confirms
- **THEN** the public repository `alice/handforge-jq-lite` is created and set as `origin` of `challenges/01-jq-lite/`
- **AND** the challenge is linked to `https://github.com/alice/handforge-jq-lite`

#### Scenario: gh not available
- **WHEN** the learner runs `handforge repo create` and `gh` is not installed or not authenticated
- **THEN** the command explains how to create a public repository by hand and link it with `handforge repo link`, and exits non-zero

### Requirement: Repositories must be public
Before linking a repository and before every evaluation, handforge SHALL check that the repository can be fetched anonymously over HTTPS, with no stored credentials, no SSH keys and no prompts. If it can't, handforge SHALL refuse with a message that challenge repositories must be public.

#### Scenario: Private repository refused
- **WHEN** the learner tries to link a repository that needs authentication to fetch
- **THEN** the command refuses with a message that challenge repositories must be public, and records nothing

#### Scenario: Repository made private later
- **GIVEN** `gzip` is linked to a repository that has since been made private
- **WHEN** the learner runs `handforge submit gzip`
- **THEN** the evaluation fails before building, with the same must-be-public message

#### Scenario: SSH remote normalized
- **WHEN** the learner links `git@github.com:alice/my-jq.git`
- **THEN** handforge stores and checks the anonymous HTTPS URL `https://github.com/alice/my-jq.git`

### Requirement: Submit command
`handforge submit [id] [--ref <ref>] [--push]` SHALL turn the ref into a full commit SHA. The ref defaults to `HEAD` of the challenge's local repository. The command checks that the commit is reachable from a branch or tag on the public remote and then evaluates it. `--push` SHALL push the current branch to `origin` first. Without `--push`, handforge SHALL NOT push.

#### Scenario: Unpushed commits
- **WHEN** the learner runs `handforge submit` and local `HEAD` is 2 commits ahead of `origin`
- **THEN** the command refuses before evaluating
- **AND** it reports that 2 commits are not on the public remote, suggests `git push` or `handforge submit --push`, and exits non-zero

#### Scenario: Uncommitted changes
- **WHEN** the learner runs `handforge submit` with uncommitted changes in the challenge repository
- **THEN** the command warns that uncommitted changes are not part of the evaluation, and evaluates the pushed commit

#### Scenario: Submitting a specific tag
- **WHEN** the learner runs `handforge submit --ref v1.0` and the tag `v1.0` exists on the public remote
- **THEN** the commit that `v1.0` points to is evaluated

### Requirement: Clean evaluation from the fetched commit
An evaluation SHALL fetch the commit from the public remote and extract only its tracked files into a new temporary directory. It SHALL then build there with the challenge's build command, enforce the dependency policy, and run every milestone's checks plus the arc regression checks. It SHALL NOT use the learner's local working tree, build artifacts or untracked files.

#### Scenario: Build depends on an untracked file
- **GIVEN** the local build only works because of a file that was never committed
- **WHEN** the learner runs `handforge submit`
- **THEN** the evaluation build fails, even though `handforge check` passes locally
- **AND** the report says that the build failed from a clean checkout of the pushed commit

#### Scenario: Build time limit
- **WHEN** building the fetched commit takes longer than the evaluation build limit, 10 minutes by default
- **THEN** the build is stopped and the evaluation fails with a build-timeout message

### Requirement: Evaluation results recorded
Each evaluation SHALL be recorded as an event with:
- the repository URL, path and full commit SHA
- the content version
- each milestone's outcome (pass or fail)
- benchmark results for performance milestones
- the overall verdict

Milestones that pass in an evaluation SHALL count as verified passes.

#### Scenario: Partial pass
- **WHEN** an evaluation passes core milestones `m1` and `m2` and fails `m3`
- **THEN** an evaluation event is recorded with commit SHA, per-milestone outcomes and the verdict `incomplete`
- **AND** `m1` and `m2` are shown as verified in `handforge status`

### Requirement: Evaluation report
After an evaluation, the CLI SHALL print:
- the repository URL and short commit SHA
- the content version
- a pass/fail table by milestone
- the failure details used by `handforge check`
- the benchmark results

`--json` SHALL print the same data as JSON. The exit status SHALL be zero only when every core milestone passes.

#### Scenario: Report for a passing submission
- **WHEN** every core milestone passes in an evaluation of commit `3f2a9c1`
- **THEN** the report shows the repository URL, `3f2a9c1`, every core milestone as passed, and any stretch milestones as passed or not yet passed
- **AND** the command exits with status zero

### Requirement: Completion requires a passing evaluation
A challenge SHALL be completed only on the basis of an evaluation in which every core milestone passed. When `handforge submit` produces such a result, it SHALL offer to complete the challenge. `handforge complete` SHALL use the latest passing evaluation. The completion records the evaluated repository URL and commit SHA.

#### Scenario: Local checks pass but nothing evaluated
- **GIVEN** every core milestone passes with local `handforge check`, but no evaluation has passed
- **WHEN** the learner runs `handforge complete`
- **THEN** the command refuses, explains that completion needs a passing `handforge submit` from the public repository, and exits non-zero

#### Scenario: Complete after a passing submission
- **WHEN** `handforge submit` passes every core milestone and the learner accepts the offer to complete
- **THEN** the completion is recorded with the repository URL and commit SHA
- **AND** the completion statement and the retrospective follow

### Requirement: Re-verification of completed work
`handforge verify [id | --all]` SHALL re-evaluate completed challenges at their recorded commits with the installed content version. It SHALL report each result without revoking completions. A repository that can no longer be reached SHALL be reported as unverifiable.

#### Scenario: Repository deleted
- **GIVEN** `gzip` was completed at a recorded commit and its repository has since been deleted
- **WHEN** the learner runs `handforge verify gzip`
- **THEN** the result is reported as unverifiable because the repository is unreachable
- **AND** the completion stays recorded, marked unverifiable in `handforge stats`

#### Scenario: Newer checks after a content update
- **WHEN** `handforge verify --all` runs after a content update that added check cases
- **THEN** each completed challenge is evaluated at its recorded commit against the new checks, and newly failing cases are reported without changing any completion

### Requirement: Notice files in solution repositories
An evaluation SHALL check that the evaluated commit contains `llms.txt` and `AGENTS.md` with the handforge notice for human-only work. If either is missing, the evaluation SHALL warn and suggest `handforge repo guard`. A missing notice SHALL NOT change the verdict.

#### Scenario: Notice missing
- **WHEN** an evaluated commit has no `llms.txt`
- **THEN** the report includes a warning that the public repository does not tell AI agents the challenge is human-only, and suggests `handforge repo guard`
