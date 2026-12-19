# Spec Delta

## Purpose

Delivers curriculum content to the learner's machine as versioned bundles. Bundles can be updated separately from the CLI, work offline, and never disturb existing progress.

## ADDED Requirements

### Requirement: Content sources
The configured content source SHALL be either the official release channel, which is the default, or a local directory such as a checkout of the repository's `curriculum/` tree. A global `--content <path>` option SHALL override the configured source for a single command.

#### Scenario: Local directory source
- **GIVEN** `content.source = "path"` and `content.path` pointing to a local `curriculum/` checkout
- **WHEN** the learner runs any command
- **THEN** content is read from that directory, and no network access is attempted

### Requirement: Content bundles
Each content release SHALL be published as a GitHub Release asset. The bundle contains the track manifests, topics, every challenge's documents, diagrams, PDFs, checks and starters, and an `llms.txt` notice at its root. It also contains a manifest with the content schema version, the content version, and a SHA-256 checksum for every file.

#### Scenario: Content release pipeline
- **WHEN** a maintainer pushes a `content-v<version>` tag
- **THEN** CI lints the curriculum, checks ready challenges against their oracles, renders the PDFs, builds the bundle, and publishes it as a release asset

#### Scenario: Lint failure blocks publishing
- **WHEN** the curriculum has a lint error at the time of a content tag
- **THEN** CI fails and no bundle is published

### Requirement: Update command
`handforge update` SHALL download the newest bundle compatible with this CLI and verify every checksum. It SHALL install the bundle atomically, keep the previous version so that `handforge update --rollback` can restore it, and summarize what changed. For locked challenges the summary shows only titles.

#### Scenario: Successful update
- **WHEN** a newer compatible bundle exists and the learner runs `handforge update`
- **THEN** the new bundle is installed and becomes the active content
- **AND** the output lists the challenges that were added or changed, with titles only for locked ones

#### Scenario: Checksum mismatch
- **WHEN** a downloaded file's SHA-256 does not match the bundle manifest
- **THEN** the update is aborted, the previously installed content stays active and unchanged, and the command exits non-zero

#### Scenario: Rollback
- **WHEN** the learner runs `handforge update --rollback`
- **THEN** the previously installed content version becomes active again

### Requirement: Schema compatibility
The CLI SHALL declare the range of content schema versions it supports. It SHALL NOT install a bundle outside that range, and SHALL tell the learner to upgrade the CLI.

#### Scenario: Bundle too new
- **WHEN** the newest bundle declares a content schema version higher than this CLI supports
- **THEN** `handforge update` installs the newest compatible bundle, if there is one, and reports that a newer CLI is needed for the latest content

### Requirement: First content install
If no content is installed and the source is the release channel, `handforge init` SHALL download the latest compatible bundle. If that isn't possible and no local source is configured, `init` SHALL fail with instructions to retry online or to pass `--content <path>`.

#### Scenario: Init offline without content
- **WHEN** the learner runs `handforge init --yes` offline, with no installed content and no local source
- **THEN** the command fails before creating the workspace, explaining how to retry online or use `--content <path>`

### Requirement: Offline operation
Once content is installed, every command SHALL work without network access, except `handforge update`, `handforge submit`, `handforge verify`, the `handforge repo` commands that contact the remote, `handforge report`, and the GitHub integration. The automatic update check in `handforge tick` is the one exception that still runs offline: it fails quietly.

#### Scenario: Weekly loop offline
- **WHEN** the learner runs `status`, `open`, `start`, `check`, `hint`, `complete` and `quiz` without network access
- **THEN** each command completes normally using the installed content

#### Scenario: Submitting while offline
- **WHEN** the learner runs `handforge submit` without network access
- **THEN** the command explains that evaluation needs to fetch the public repository, and exits non-zero without recording an evaluation

### Requirement: Updates never disturb progress
A content update SHALL NOT change which challenges are completed, unlocked, active or skipped. Changed checks SHALL NOT revoke milestone passes already recorded. Documents in the workspace SHALL be refreshed only when the learner runs `handforge start --refresh-docs`.

#### Scenario: Checks changed after a pass
- **GIVEN** milestone `m2` of `gzip` passed under content version 0.1.0
- **WHEN** content version 0.2.0 changes the `m2` checks and the learner runs `handforge check`
- **THEN** `m2` stays recorded as passed, and any new failures are shown as regressions

#### Scenario: Workspace documents untouched
- **WHEN** an update changes the guide of a started challenge
- **THEN** the guide in that challenge's `docs/` directory is unchanged
- **AND** `handforge status` notes that refreshed documents are available through `handforge start --refresh-docs`

### Requirement: Automatic content updates
When `content.auto_update = true`, which is the default, `handforge tick` SHALL check for a newer compatible bundle at most once every 24 hours. It SHALL install the bundle with the same verification and atomic switch-over as `handforge update`. A failed check or install SHALL be logged, SHALL leave the installed content unchanged, and SHALL NOT fail `tick`.

#### Scenario: New content arrives before the release
- **GIVEN** the content pipeline published a new bundle on Sunday
- **WHEN** `tick` runs on Sunday evening and its last check was more than 24 hours ago
- **THEN** the new bundle is installed, so the challenge due on Monday is ready when its slot comes

#### Scenario: Offline tick
- **WHEN** `tick` runs without network access and an update check is due
- **THEN** the check failure is logged, releases are processed with the installed content, and `tick` exits with status zero

#### Scenario: Auto-update disabled
- **WHEN** `content.auto_update = false`
- **THEN** `tick` never contacts the network, and content changes only through `handforge update`
