# Spec Delta

## Purpose

Defines what a challenge package contains and the quality bar its content must meet. Every weekly task is a well-explained, illustrated guide to building a real-world system that teaches without handing over a solution.

## ADDED Requirements

### Requirement: Challenge package layout
Each challenge SHALL be a directory named after its id. It SHALL contain `challenge.toml`, `brief.md`, `guide.md`, `review.md`, a `hints/` directory, a `checks/` directory, a `starters/<language>/` template for each supported language, and a `diagrams/` directory. A challenge with status `planned` SHALL require only `challenge.toml`.

#### Scenario: Ready challenge missing its guide
- **WHEN** the content linter validates a challenge with status `ready` that has no `guide.md`
- **THEN** the linter reports an error naming the challenge and the missing file
- **AND** the linter exits with a non-zero status

#### Scenario: Planned challenge with only a manifest
- **WHEN** the content linter validates a challenge with status `planned` whose directory contains only `challenge.toml`
- **THEN** the linter reports no errors for that challenge

### Requirement: Challenge manifest fields
`challenge.toml` SHALL declare:
- a stable kebab-case `id` and a `title`
- `status` (`planned`, `draft` or `ready`)
- `difficulty` from 1 to 5
- estimated core and stretch hours
- `kind` (`systems`, `frontend` or `fullstack`)
- supported languages, with build and run commands for each
- topic ids and at least one core skill area
- the `real_world_system` it mirrors
- prerequisites, an optional arc id and part number, the check-harness kinds the challenge needs, and an oracle declaration

#### Scenario: Difficulty out of range
- **WHEN** a manifest declares `difficulty = 7`
- **THEN** the linter reports that difficulty must be between 1 and 5, naming the file

#### Scenario: Unknown topic id
- **WHEN** a manifest references a topic id that is not defined in the track's topic taxonomy
- **THEN** the linter reports the unknown topic id and the manifest path

#### Scenario: Duplicate challenge id
- **WHEN** two challenge directories in the same track declare the same `id`
- **THEN** the linter reports a duplicate-id error listing both paths

#### Scenario: Missing real-world system
- **WHEN** a `ready` challenge manifest omits `real_world_system`
- **THEN** the linter reports an error, because every challenge must build a working version of a real production system

### Requirement: Milestones
A challenge SHALL define one or more ordered milestones. Each milestone has a unique id, a title, a `core` or `stretch` flag, and a reference to its check file in `checks/`. At least one milestone SHALL be core, and all core milestones SHALL come before any stretch milestone.

#### Scenario: No core milestone
- **WHEN** a `ready` challenge defines only stretch milestones
- **THEN** the linter reports that at least one core milestone is required

#### Scenario: Missing check file
- **WHEN** a milestone references `checks/m2.toml` and that file does not exist
- **THEN** the linter reports the milestone id and the missing check file

### Requirement: Brief structure
`brief.md` SHALL contain these second-level sections, in this order: At a glance, The story, What you will build, Topics covered, In production, Requirements, Examples, Milestones, Constraints, Stretch goals, Interview angle, Further reading.

#### Scenario: Missing section
- **WHEN** a `ready` brief has no `## In production` section
- **THEN** the linter reports the missing section name with the file path

#### Scenario: Sections out of order
- **WHEN** a `ready` brief places `## Examples` before `## Requirements`
- **THEN** the linter reports a section-order error naming both sections

### Requirement: Real-world production usage
The In production section SHALL describe at least two real systems or companies that use the system or technique being built. Each one SHALL have a sentence on how it is used in production and a link to a public source.

#### Scenario: Only one production example
- **WHEN** the In production section lists a single example
- **THEN** the linter reports that at least two production examples are required

#### Scenario: Production example without a source
- **WHEN** a production example has no hyperlink
- **THEN** the linter reports the example and requires a public source link

### Requirement: Topics covered section
The Topics covered section SHALL list every topic id declared in the manifest, with its display name and one sentence on why it matters. It SHALL NOT list topics that are not declared in the manifest.

#### Scenario: Topic list mismatch
- **WHEN** the manifest declares `networking/tcp` but the Topics covered section does not mention it
- **THEN** the linter reports the missing topic and the section's line number

### Requirement: Concrete examples
The Examples section SHALL contain at least two `### Example` subsections. Each SHALL contain at least one code block showing the exact input and the expected output or behavior of the finished program.

#### Scenario: Example without a code block
- **WHEN** an `### Example 2` subsection contains only prose
- **THEN** the linter reports that the example needs a code block with exact input and output

### Requirement: Interview angle
The Interview angle section SHALL contain a `### System design` subsection and an `### Algorithms and trade-offs` subsection. Each SHALL have at least one question, with at least three questions in total, all connected to what the challenge builds.

#### Scenario: Too few interview questions
- **WHEN** the Interview angle section contains two questions in total
- **THEN** the linter reports that at least three interview questions are required

### Requirement: Guide structure
`guide.md` SHALL contain one `## Milestone <n>: <title>` section per milestone, in milestone order. Each milestone section SHALL include Concepts, Design sketch, Step by step, Pitfalls, and Verify subsections. The Verify subsection names the `handforge check` command for that milestone.

#### Scenario: Missing Pitfalls subsection
- **WHEN** the guide's section for milestone `m2` has no `### Pitfalls` subsection
- **THEN** the linter reports the missing subsection and the milestone id

### Requirement: Illustrations
The brief SHALL include at least one architecture figure, and the guide SHALL include at least one figure for each core milestone. A figure SHALL be either an image from `diagrams/` or a `text` code block that comes right after a line starting with `Figure:`.

#### Scenario: Brief without a figure
- **WHEN** a `ready` brief contains no image and no captioned text figure
- **THEN** the linter reports that an architecture figure is required

#### Scenario: Broken image reference
- **WHEN** a document references `diagrams/ring.svg` and that file does not exist
- **THEN** the linter reports the broken reference with the file and line number

### Requirement: Diagram sources and renders
Every diagram source in `diagrams/` (Mermaid `.mmd` or Graphviz `.dot`) SHALL have a committed SVG render with the same base name. The author tooling SHALL provide a command that regenerates every render.

#### Scenario: Source without a render
- **WHEN** `diagrams/flow.mmd` exists without `diagrams/flow.svg`
- **THEN** the linter reports the missing render and suggests the regenerate command

### Requirement: Implementation-free content
Briefs, guides, hints, review answers and starter templates SHALL NOT contain solution code. Rust and TypeScript code blocks and starter files SHALL contain only types, traits, interfaces, signatures, protocol data, and calls that show how the program is used. Every function body SHALL be only a placeholder: `todo!()`, `unimplemented!()` or `throw new Error("todo")`.

#### Scenario: Rust block with an implemented function
- **WHEN** a guide contains a `rust` code block that defines a function whose body contains statements other than a placeholder
- **THEN** the linter reports an implementation-free violation with the file, line number and function name

#### Scenario: Signature-only block accepted
- **WHEN** a `rust` code block defines a struct, a trait, and a function whose body is `todo!()`
- **THEN** the linter accepts the block

#### Scenario: Unparseable code block
- **WHEN** a `rust` code block cannot be parsed
- **THEN** the linter reports an error asking the author to fix the snippet or mark it as `text` or `pseudo`

#### Scenario: Pseudocode allowed
- **WHEN** a guide contains a `pseudo` code block describing an algorithm step by step
- **THEN** the linter accepts the block

### Requirement: Progressive hints
Each core milestone SHALL have between one and three hint files in `hints/`, ordered from a conceptual nudge to a detailed approach. Hints SHALL follow the implementation-free rule.

#### Scenario: Core milestone without hints
- **WHEN** a `ready` challenge has a core milestone with no hint files
- **THEN** the linter reports the milestone id and requires at least one hint

#### Scenario: Too many hints
- **WHEN** a milestone has four hint files
- **THEN** the linter reports that at most three hints are allowed per milestone

### Requirement: Review questions
`review.md` SHALL contain at least five questions, each with a model answer. Together the questions SHALL cover the challenge's declared topics. They are used for self-review after completion and for spaced repetition.

#### Scenario: Too few review questions
- **WHEN** `review.md` contains three questions
- **THEN** the linter reports that at least five review questions are required

### Requirement: Dependency policy declaration
For each supported language, the manifest SHALL declare either `std-only` or an allowlist of third-party packages the solution may depend on. Each restriction SHALL have a short reason that is shown to the learner.

#### Scenario: Missing policy for a supported language
- **WHEN** a manifest supports `rust` but declares no dependency policy for `rust`
- **THEN** the linter reports the missing policy

### Requirement: Draft content lint
For challenges with status `draft`, the linter SHALL report content-quality findings as warnings, not errors. Manifest validity and the implementation-free rule SHALL still be errors.

#### Scenario: Draft with missing sections
- **WHEN** a `draft` challenge's brief is missing the Interview angle section
- **THEN** the linter reports a warning and exits with status zero if there are no other errors

#### Scenario: Draft with solution code
- **WHEN** a `draft` challenge's guide contains an implemented Rust function
- **THEN** the linter reports an error and exits non-zero

### Requirement: Content lint command
The CLI SHALL provide `handforge author lint [path]`. It validates a track and all its challenges, prints every finding with a rule id, file path and line number where they apply, and exits non-zero if there is at least one error. `--json` SHALL print the findings as machine-readable JSON.

#### Scenario: Clean track
- **WHEN** an author runs `handforge author lint curriculum/systems` on a track with no findings
- **THEN** the command prints a summary of the challenges it checked and exits with status zero

#### Scenario: JSON findings
- **WHEN** an author runs `handforge author lint --json` on a track with findings
- **THEN** the command prints a JSON array where each finding has `rule`, `severity`, `path`, `line` and `message`

### Requirement: Check suites proven passable
Before a challenge is published as `ready`, its core checks SHALL be proven passable by its declared oracle. The oracle is either a widely available external implementation of the same protocol or format, or a reference solution stored outside the public repository.

#### Scenario: Ready challenge without an oracle
- **WHEN** a `ready` manifest declares no oracle
- **THEN** the linter reports that an oracle is required

#### Scenario: Oracle fails a core check
- **WHEN** the content release pipeline runs a challenge's core checks against its oracle and one check fails
- **THEN** the pipeline fails and does not publish a content bundle
