# Spec Delta

## Purpose

Tells the learner when a new weekly challenge is released, on the desktop and optionally as a GitHub issue, so they don't have to remember to check.

## ADDED Requirements

### Requirement: Background release processing
`handforge notify install` SHALL install and enable a systemd user timer. The timer runs `handforge tick` every hour and catches up on missed runs after the machine was off. `handforge notify uninstall` SHALL remove the timer, and `handforge notify status` SHALL report whether it is installed and when it last ran.

#### Scenario: Install timer
- **WHEN** the learner runs `handforge notify install` on Linux with systemd
- **THEN** a user timer and service for `handforge tick` are installed and enabled
- **AND** `handforge notify status` reports the timer as active with its next run time

#### Scenario: Uninstall timer
- **WHEN** the learner runs `handforge notify uninstall`
- **THEN** the timer and service are disabled and their unit files removed

### Requirement: Tick processing
`handforge tick` SHALL process due releases and send one notification for each newly unlocked challenge. It SHALL record that the notification was sent, so no unlock is ever announced twice.

#### Scenario: Tick runs twice
- **GIVEN** a release slot passed and the next challenge was unlocked by `tick`
- **WHEN** `tick` runs again an hour later
- **THEN** no second notification is sent for that challenge

#### Scenario: Unlock happened during another command
- **WHEN** a challenge was unlocked while the learner ran `handforge status`, and `tick` runs afterwards
- **THEN** `tick` sends the notification for that unlock once

### Requirement: Desktop notification content
A release notification SHALL show the title "Week <n>: <challenge title>". Its body SHALL give the difficulty, the estimated core hours, the real-world system, and the command `handforge open`. If no desktop notification service is available, `tick` SHALL log the release and exit with status zero.

#### Scenario: Release notification
- **WHEN** `memcached-lite` is unlocked as the learner's third challenge
- **THEN** a desktop notification titled "Week 3: Build your own memcached" is shown, with its difficulty, estimated hours, the system "memcached", and the command `handforge open`

#### Scenario: No notification service
- **WHEN** `tick` runs and no desktop notification service is reachable
- **THEN** the release is still recorded, a log line is written, and `tick` exits with status zero

### Requirement: Held and pause notifications
The CLI SHALL notify the learner once when a release is held because of the active limit, once when it is held because content isn't ready, and once on the day a pause ends.

#### Scenario: Release held at the limit
- **WHEN** a release slot is held because two challenges are active
- **THEN** one notification says that the release is waiting until an active challenge is completed or skipped
- **AND** no further notification is sent for the same held release

### Requirement: GitHub issue integration
When `notifications.github = true`, the workspace has a GitHub remote and the `gh` CLI is authenticated, every unlock SHALL open an issue in the workspace repository. The issue holds the challenge summary, the milestone checklist and labels. Completing the challenge SHALL close the issue with a comment. A GitHub failure SHALL NOT block a release.

#### Scenario: Issue opened on unlock
- **WHEN** `http-server` is unlocked with GitHub integration enabled
- **THEN** an issue titled "Week 5: Build your own HTTP/1.1 server" is created in the workspace repository, with a checklist of the challenge's milestones and the label `handforge`

#### Scenario: Issue closed on completion
- **WHEN** the learner completes `http-server`
- **THEN** the matching issue is closed with a comment giving the completion date, a link to the evaluated commit in the public repository, and the path of the retrospective file

#### Scenario: gh not authenticated
- **WHEN** an unlock happens with GitHub integration enabled but `gh` is not authenticated
- **THEN** the unlock is recorded, a warning explains how to authenticate `gh`, and the issue is created on a later run once `gh` is authenticated

### Requirement: Test notification
`handforge notify test` SHALL send a sample release notification through every enabled channel and report whether each one succeeded.

#### Scenario: Test desktop channel
- **WHEN** the learner runs `handforge notify test` with only desktop notifications enabled
- **THEN** a sample notification is shown, and the command reports that the desktop channel succeeded
