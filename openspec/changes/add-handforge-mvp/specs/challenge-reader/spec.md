# Spec Delta

## Purpose

Lets the learner read released challenge material comfortably in the terminal, a browser or a PDF, with illustrations intact. Future challenges and hints the learner hasn't asked for stay hidden.

## ADDED Requirements

### Requirement: Opening documents
`handforge open [brief|guide|review] [--challenge <id>] [--viewer <terminal|html|pdf|markdown>]` SHALL open the chosen document. The defaults are the brief, the oldest active challenge, and the viewer set in the configuration. With `markdown`, the source file opens in the learner's editor.

#### Scenario: Default open
- **WHEN** the learner runs `handforge open` with `http-server` as the oldest active challenge and viewer `terminal`
- **THEN** the `http-server` brief is shown in the terminal

#### Scenario: Viewer override
- **WHEN** the learner runs `handforge open guide --viewer pdf`
- **THEN** the PDF of the guide opens in the system's default PDF viewer

### Requirement: Terminal rendering
The terminal viewer SHALL render headings, emphasis, lists, tables, callouts and syntax-highlighted code blocks, and page through long documents. Image figures SHALL show their caption and the path to the SVG file. Text figures SHALL be shown inline.

#### Scenario: Figure in the terminal
- **WHEN** a guide containing an SVG figure is shown in the terminal
- **THEN** the figure's caption and the absolute path of its SVG file are displayed where the figure appears

### Requirement: HTML rendering
The HTML viewer SHALL produce a single self-contained HTML document with SVG diagrams embedded, a readable stylesheet and a print stylesheet, and open it in the default browser. The document SHALL load no remote resources.

#### Scenario: Offline HTML
- **WHEN** the learner opens a brief with `--viewer html` while offline
- **THEN** the page shows all text and diagrams
- **AND** the HTML contains no references to remote scripts, stylesheets, fonts or images

### Requirement: PDF documents
Each ready challenge SHALL provide PDFs of its brief and guide with diagrams embedded. Hints and review answers SHALL be left out. Installed PDFs come from the content bundle. `handforge author render` SHALL produce them locally when the PDF toolchain is installed. If a PDF is unavailable, the CLI SHALL explain why and offer HTML instead.

#### Scenario: PDF from the bundle
- **WHEN** the learner runs `handforge open brief --viewer pdf` for a ready challenge
- **THEN** the prebuilt PDF from the installed content opens, with the brief's diagrams included

#### Scenario: PDF missing
- **WHEN** the PDF for a document is missing and the PDF toolchain is not installed
- **THEN** the CLI explains that the PDF is unavailable, suggests `--viewer html`, and exits non-zero

### Requirement: Spoiler protection
No command SHALL display the brief, guide, hints, checks or review of a challenge that isn't unlocked. For locked challenges the roadmap SHALL show only the title, tier, difficulty, topics, real-world system, status and projected release date.

#### Scenario: Opening a locked challenge
- **WHEN** the learner runs `handforge open --challenge raft-election` before it is unlocked
- **THEN** the command refuses, shows the projected release date, and exits non-zero

### Requirement: Progressive hints
`handforge hint [--milestone <id>]` SHALL reveal the next unrevealed hint for the milestone, which defaults to the current milestone, after the learner confirms. It SHALL record a hint-revealed event. `handforge hint --list` SHALL show the hints already revealed without revealing a new one.

#### Scenario: First hint
- **WHEN** the learner runs `handforge hint` for milestone `m2`, has revealed no hints yet, and confirms
- **THEN** hint 1 of `m2` is shown and a hint-revealed event is recorded

#### Scenario: No more hints
- **WHEN** every hint for `m2` has been revealed and the learner runs `handforge hint`
- **THEN** the CLI says that no hints remain, points to the guide's Pitfalls section for `m2`, and records nothing

### Requirement: Review answers after completion
Before a challenge is completed, `handforge open review` SHALL show only the review questions. The model answers SHALL become visible only after the challenge is completed.

#### Scenario: Review before completion
- **WHEN** the learner opens the review of an active challenge
- **THEN** the questions are shown without answers, with a note that the answers unlock on completion

### Requirement: Roadmap
`handforge roadmap` SHALL list the track grouped by tier. Each challenge's status is one of: completed, active, skipped, held, upcoming, planned or bonus. Upcoming challenges SHALL show their projected release dates. `--json` SHALL print the same data as JSON.

#### Scenario: Projected dates
- **GIVEN** one active challenge, `max_active = 2`, and weekly Monday slots
- **WHEN** the learner runs `handforge roadmap`
- **THEN** the next three upcoming challenges show projected release dates on the next three Mondays, assuming the learner keeps finishing on time
