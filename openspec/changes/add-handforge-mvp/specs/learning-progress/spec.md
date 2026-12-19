# Spec Delta

## Purpose

Shows the learner where they stand and reinforces what they've learned through retrospectives and spaced repetition, so skills are kept rather than just checked off.

## ADDED Requirements

### Requirement: Status dashboard
`handforge` with no arguments, and `handforge status`, SHALL show:
- the active challenges, with milestone progress (local and verified) and hints used
- each active challenge's linked public repository and latest evaluation result
- the next release time, or why the release is held
- the number of quiz questions due
- the weekly streak
- the guard state
- any content-buffer or guard warnings

`--json` SHALL print the same data as JSON.

#### Scenario: Typical week
- **GIVEN** `http-server` is active with milestones `m1` and `m2` of four passed, and one hint used
- **WHEN** the learner runs `handforge`
- **THEN** the dashboard shows `http-server` at 2/4 milestones with 1 hint, its public repository URL and the short SHA and verdict of its latest evaluation
- **AND** it shows the date and time of the next release, the number of quiz questions due, the streak, and the guard state

#### Scenario: No repository linked
- **GIVEN** `http-server` is active and has no linked public repository
- **WHEN** the learner runs `handforge`
- **THEN** the dashboard shows a warning that the challenge cannot be submitted until a public repository is linked

### Requirement: Statistics
`handforge stats` SHALL show:
- the number of completed and skipped challenges
- the on-time rate, meaning the share of challenges completed within seven days of unlock
- the current and longest weekly streaks
- the number of hints used
- the number of hand-written completions
- the number of completions that can still be verified, and the number that no longer can
- topic coverage by skill area
- the difficulty of completed challenges over time

#### Scenario: On-time rate
- **WHEN** the learner completed four challenges, three of them within seven days of unlock
- **THEN** `handforge stats` shows an on-time rate of 75%

#### Scenario: Streak kept across a pause
- **GIVEN** a weekly streak of 5 and a two-week pause
- **WHEN** the learner completes a challenge in the first release week after the pause
- **THEN** the weekly streak becomes 6

#### Scenario: Streak broken
- **GIVEN** a weekly streak of 5
- **WHEN** a full release week passes without a pause and without any completion
- **THEN** the current weekly streak resets to 0, and the longest streak stays 5

### Requirement: Retrospective journal
When a challenge is completed, the CLI SHALL create `journal/<nn>-<slug>.md` from a template. The template prompts for what was built, what was learned, what was hard, how production systems differ, and what to optimize next. The CLI SHALL open the file in the learner's editor unless `--no-retro` is given.

#### Scenario: Retro created on completion
- **WHEN** the learner completes `gzip` as their fourth challenge
- **THEN** `journal/04-gzip.md` is created from the retrospective template and opened in `$EDITOR`

#### Scenario: Existing retro kept
- **WHEN** `journal/04-gzip.md` already exists and the challenge is completed again after an unskip
- **THEN** the existing file is not overwritten

### Requirement: Spaced-repetition quiz
`handforge quiz` SHALL show the review questions from completed challenges that are due. On request it SHALL reveal the model answer and let the learner grade their own recall. Questions SHALL be scheduled in Leitner boxes with intervals of 1, 3, 7, 14, 30 and 90 days. A missed question SHALL go back to the first box.

#### Scenario: Remembered answer
- **GIVEN** a question in the box with a 3-day interval
- **WHEN** the learner marks it as remembered
- **THEN** it moves to the box with a 7-day interval and is due again 7 days later

#### Scenario: Forgotten answer
- **GIVEN** a question in the box with a 14-day interval
- **WHEN** the learner marks it as forgotten
- **THEN** it moves to the 1-day box and is due again the next day

#### Scenario: Nothing due
- **WHEN** no questions are due
- **THEN** `handforge quiz` says so, shows when the next question is due, and exits with status zero

### Requirement: Progress export
`handforge export --json` SHALL print the learner's full derived progress: challenges with statuses and timestamps, linked repositories, evaluations with commit SHAs, milestone passes, hints, completion statements, statistics and quiz state. The format is versioned, for backup or for future syncing.

#### Scenario: Export
- **WHEN** the learner runs `handforge export --json`
- **THEN** the output is a JSON document with a `schema_version` field and an entry for every challenge the learner has unlocked
- **AND** each completed challenge's entry has its repository URL and evaluated commit SHA
