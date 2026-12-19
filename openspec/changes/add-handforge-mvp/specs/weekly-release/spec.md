# Spec Delta

## Purpose

Delivers one new challenge per week on a predictable schedule and stops unfinished work from piling up. Practice stays steady without turning into a backlog.

## ADDED Requirements

### Requirement: First release at initialization
When a workspace is initialized, the first `ready` challenge in track order SHALL be unlocked immediately, so the learner can start the same day.

#### Scenario: Week 1 available right after init
- **WHEN** the learner runs `handforge init --yes` on 2027-01-02 at 10:00
- **THEN** challenge `jq-lite` is unlocked with an unlock time of 2027-01-02 10:00
- **AND** `handforge status` shows it as the active challenge

### Requirement: Weekly release slots
Release slots SHALL occur every week at the configured weekday and local time, by default Monday at 09:00 in the configured IANA time zone, which defaults to the system time zone. The first slot used SHALL be the earliest one at least five days after initialization.

#### Scenario: Init on a Saturday
- **GIVEN** the default schedule of Monday at 09:00
- **WHEN** the workspace is initialized on Saturday 2027-01-02 at 10:00
- **THEN** the first weekly release slot is Monday 2027-01-11 at 09:00, and the slots after it are 2027-01-18, 2027-01-25 and so on at 09:00

#### Scenario: Init on a Tuesday
- **GIVEN** the default schedule of Monday at 09:00
- **WHEN** the workspace is initialized on Tuesday 2027-01-05 at 10:00
- **THEN** the first weekly release slot is Monday 2027-01-11 at 09:00

### Requirement: Active challenge limit
A challenge is active if it is unlocked and neither completed nor skipped. At a slot, the next challenge SHALL unlock only if the number of active challenges is below `max_active`, which defaults to 2. Otherwise the release SHALL be held.

#### Scenario: Release held at the limit
- **GIVEN** `max_active = 2` and two active challenges
- **WHEN** a release slot passes
- **THEN** no challenge is unlocked
- **AND** `handforge status` shows that the next release is held until an active challenge is completed or skipped

#### Scenario: Release passes through below the limit
- **GIVEN** `max_active = 2` and one active challenge
- **WHEN** a release slot passes
- **THEN** the next ready challenge in track order is unlocked at that slot's time

### Requirement: Held release firing
A held release SHALL fire as soon as the number of active challenges drops below `max_active`. At most one release SHALL be held at a time. A slot that passes while a release is already held SHALL be forfeited, so missed weeks never pile up.

#### Scenario: Completing a challenge fires the held release
- **GIVEN** a release is held because two challenges are active
- **WHEN** the learner completes one of them on Wednesday
- **THEN** the next challenge is unlocked immediately on Wednesday

#### Scenario: Two slots pass while at the limit
- **GIVEN** two active challenges and `max_active = 2`
- **WHEN** two release slots pass and the learner then completes one challenge
- **THEN** exactly one new challenge is unlocked
- **AND** the second slot is recorded as forfeited

### Requirement: Content not ready
If the next challenge in track order is not `ready` in the installed content when its release is due, the release SHALL be held until ready content is installed. The status SHALL explain why.

#### Scenario: Next challenge still planned
- **GIVEN** the next challenge in track order has status `planned` in the installed content
- **WHEN** its release slot passes
- **THEN** no challenge is unlocked
- **AND** `handforge status` reports that the release is waiting for content and suggests `handforge update`

#### Scenario: Update makes the content ready
- **GIVEN** a release is held because the content is not ready
- **WHEN** the learner installs a content version in which that challenge is `ready`
- **THEN** the challenge is unlocked on the next command run, if the active limit allows

### Requirement: Early unlock
`handforge next --early` SHALL unlock the next ready challenge immediately when the number of active challenges is below `max_active`, and SHALL use up the next upcoming release slot. Bonus challenges unlocked with `handforge next --bonus <id>` SHALL count toward the active limit and SHALL NOT use up a slot.

#### Scenario: Pulling next week's challenge early
- **GIVEN** one active challenge and the next slot on Monday 2027-01-18
- **WHEN** the learner runs `handforge next --early` on Thursday 2027-01-14
- **THEN** the next challenge is unlocked on Thursday
- **AND** the Monday 2027-01-18 slot unlocks nothing, and the release after it happens on 2027-01-25

#### Scenario: Early unlock refused at the limit
- **GIVEN** two active challenges and `max_active = 2`
- **WHEN** the learner runs `handforge next --early`
- **THEN** the command refuses with a message to complete or skip an active challenge first, and exits non-zero

### Requirement: Pause and resume
`handforge pause --weeks <n>` or `handforge pause --until <date>` SHALL stop releases. Slots that fall inside a pause SHALL release nothing and SHALL NOT be held. `handforge resume` SHALL end the pause early, and a pause SHALL end automatically at its end date.

#### Scenario: Two-week vacation
- **GIVEN** the learner runs `handforge pause --weeks 2` on Saturday 2027-01-16
- **WHEN** the slots on 2027-01-18 and 2027-01-25 pass
- **THEN** no challenges are unlocked at those slots
- **AND** the next release happens on 2027-02-01 at 09:00

#### Scenario: Checks still work while paused
- **WHEN** the learner runs `handforge check` while releases are paused
- **THEN** checks run as usual and milestone results are recorded

### Requirement: Skipping a challenge
`handforge skip [id]` SHALL mark an active challenge as skipped, so it no longer counts toward the active limit. `handforge unskip <id>` SHALL make it active again, subject to the limit. Skipping a part of an arc SHALL warn that later parts build on it.

#### Scenario: Skip frees a slot
- **GIVEN** a release is held because two challenges are active
- **WHEN** the learner skips one of them
- **THEN** the held release fires and the next challenge is unlocked

#### Scenario: Skipping an arc part
- **WHEN** the learner skips `redis-protocol` (arc `redis`, part 1)
- **THEN** the command warns that later `redis` parts build on this project and asks for confirmation before skipping

### Requirement: Deterministic release computation
Release state SHALL be computed from the configuration, the recorded progress events and the current time. It SHALL NOT depend on when or how often commands ran. Every slot that has been processed SHALL be recorded with its outcome: unlocked, held, forfeited or paused.

#### Scenario: Machine off for three weeks
- **GIVEN** `max_active = 2`, one active challenge, and no command run during three release slots
- **WHEN** the learner runs any command after the third slot
- **THEN** the first slot unlocks the next challenge, the second slot is held, and the third slot is forfeited
- **AND** each outcome is recorded with its slot time

#### Scenario: Same inputs, same result
- **WHEN** the release state is computed twice from the same configuration, events and time
- **THEN** both results are identical

### Requirement: Time zones and daylight saving
Release slots SHALL be computed at the configured local wall-clock time in the configured IANA time zone. Daylight-saving transitions SHALL NOT move a release away from its configured local hour.

#### Scenario: Release across a DST change
- **GIVEN** the time zone `Europe/Berlin` and a release time of Monday at 09:00
- **WHEN** the slots on 2027-03-22 and 2027-03-29 are computed, with summer time starting on 2027-03-28
- **THEN** both slots fall at 09:00 local time: 08:00 UTC on 2027-03-22 and 07:00 UTC on 2027-03-29

### Requirement: Track completion
When every challenge in the track is completed or skipped and none remain to release, slots SHALL unlock nothing. The status SHALL show that the track is complete, with a summary of the learner's statistics.

#### Scenario: Last challenge completed
- **WHEN** the learner completes the final challenge of the track
- **THEN** `handforge status` shows "track complete" with totals for completed and skipped challenges
- **AND** later slots unlock nothing and send no release notifications
