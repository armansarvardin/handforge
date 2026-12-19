# Spec Delta

## Purpose

Defines how challenges are organized into a track that starts easy and grows into production-scale systems. The track stays focused on system design, algorithms and optimization, and always has ready content ahead of the learner.

## ADDED Requirements

### Requirement: Track manifest
A track SHALL be defined by a `track.toml` that declares the track id, title, and ordered tiers. Each tier SHALL have an id, a title, and an ordered list of challenge ids. The track SHALL also have a `topics.toml` taxonomy. The order of challenges across tiers defines the release order.

#### Scenario: Track references a missing challenge
- **WHEN** `track.toml` lists the challenge id `dns-resolver` and no challenge directory declares that id
- **THEN** the linter reports an error naming the missing id and its tier

#### Scenario: Challenge not listed in the track
- **WHEN** a challenge directory exists whose id is not listed in `track.toml`
- **THEN** the linter reports a warning that the challenge is not reachable

### Requirement: Gradual difficulty
The first challenge of a track SHALL have difficulty 1. No challenge SHALL have a difficulty more than one above the highest difficulty of all challenges before it.

#### Scenario: Difficulty jump
- **WHEN** the highest difficulty among challenges 1–8 is 3 and challenge 9 declares difficulty 5
- **THEN** the linter reports a difficulty-progression error for challenge 9

#### Scenario: Easier challenge after a harder one
- **WHEN** challenge 5 declares difficulty 2 after challenge 4 declared difficulty 3
- **THEN** the linter accepts the order

### Requirement: Prerequisite ordering
Every prerequisite of a challenge SHALL appear earlier in the track order.

#### Scenario: Prerequisite placed later
- **WHEN** `git-internals` lists `gzip` as a prerequisite and `gzip` appears after `git-internals` in the track
- **THEN** the linter reports a prerequisite-order error naming both challenges

### Requirement: Multi-week arcs
Challenges that share an arc id SHALL appear one after another in the track. Their part numbers SHALL start at 1 and go up by one. Every part after the first SHALL build on the same learner project as the earlier parts.

#### Scenario: Arc parts not consecutive
- **WHEN** `redis-protocol` (arc `redis`, part 1) and `redis-data-persistence` (arc `redis`, part 2) have another challenge between them
- **THEN** the linter reports that arc `redis` must be consecutive

#### Scenario: Parts out of sequence
- **WHEN** an arc's parts appear in the order 1, 3, 2
- **THEN** the linter reports an arc part-sequence error

### Requirement: Systems-first mix
Challenges whose kind is `frontend` or `fullstack` SHALL make up no more than 10% of a track's challenges. Every challenge SHALL declare at least one core skill area: `algorithms-and-data-structures`, `system-design` or `performance`.

#### Scenario: Too many frontend challenges
- **WHEN** a 52-challenge track contains 6 challenges of kind `frontend` or `fullstack`
- **THEN** the linter reports that the frontend share of 11.5% exceeds the 10% limit

#### Scenario: Missing core skill area
- **WHEN** a challenge declares no core skill area
- **THEN** the linter reports an error naming the challenge

### Requirement: Topic taxonomy
`topics.toml` SHALL define hierarchical topic ids (for example `storage/lsm-tree`), each with a display name and a core skill area. Topic ids SHALL be unique. Statistics and topic-coverage reports SHALL group topics by skill area.

#### Scenario: Duplicate topic id
- **WHEN** `topics.toml` defines `networking/tcp` twice
- **THEN** the linter reports a duplicate-topic error

### Requirement: Default track catalog
The default track `systems` SHALL contain 52 weekly challenges in five tiers: Foundations; Networked systems; Algorithms at scale; Storage engines and databases; Distributed systems and orchestration. Each catalog entry SHALL have at least a `planned` manifest, and the first six challenges SHALL be `ready` in the first content release.

#### Scenario: Full catalog visible
- **WHEN** the learner runs `handforge roadmap` with the first content release installed
- **THEN** 52 challenges are listed, grouped under the five tiers in track order

#### Scenario: First six ready
- **WHEN** the first content release is linted
- **THEN** challenges `jq-lite`, `grep-regex`, `memcached-lite`, `gzip`, `http-server` and `rate-limiter` have status `ready` and pass lint without errors

### Requirement: Ready-content buffer
The CLI SHALL warn the learner when fewer than three `ready` challenges remain after the most recently unlocked challenge in the installed content. The warning SHALL suggest running `handforge update`.

#### Scenario: Buffer running low
- **WHEN** the learner has unlocked challenge 5 and only challenge 6 is `ready` after it
- **THEN** `handforge status` shows a warning that fewer than three ready challenges remain and suggests `handforge update`

### Requirement: Stable identity under track evolution
Challenges SHALL be identified by id, not by position. Adding, reordering or removing challenges in a later content version SHALL NOT change the learner's completed, unlocked or skipped challenges. A challenge inserted before the learner's position SHALL be offered as an optional bonus challenge, not released automatically.

#### Scenario: Challenge inserted before the learner's position
- **WHEN** a content update inserts a new challenge at position 3 and the learner has already unlocked challenge 7
- **THEN** the learner's completed and unlocked challenges are unchanged
- **AND** the new challenge appears in `handforge roadmap` as an optional bonus challenge that the learner can unlock with `handforge next --bonus <id>`
