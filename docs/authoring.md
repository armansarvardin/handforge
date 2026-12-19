# Authoring handforge challenges

This guide is for people who write curriculum content: the challenge packages in `curriculum/<track>/challenges/`. It covers the package layout, the section templates, figures, hints, the oracle policy, spoiler etiquette, and every rule that `handforge author lint` enforces.

Learners solve challenges by hand. Content may explain, illustrate and specify, but it must never implement. The linter enforces this for code blocks and starters, and reviewers enforce it for prose.

## Workflow

```console
$ handforge author new consistent-hashing     # scaffold a draft challenge with TODO placeholders
$ handforge author lint curriculum/systems    # lint the whole track
$ handforge author lint curriculum/systems --json
$ handforge author render curriculum/systems  # brief.pdf and guide.pdf for each ready challenge (needs typst)
$ handforge author diagrams curriculum/systems # render diagrams/*.mmd, *.dot and *.typ to the .svg next to them
$ handforge author oracle http-server         # run the core checks against the declared oracle
$ handforge author oracle --ready             # the same for every ready challenge (the release check)
$ handforge author gate --local               # every gate of the content pipeline, on your working tree
$ handforge author plan                       # which planned challenges the pipeline writes next
$ handforge author plan --revise gzip --issue 12  # a revision run for a content-issue issue
$ handforge author pr-body --challenge gzip --gate gate.json  # the spoiler-free pull request table
$ handforge author capabilities               # the check-harness kinds this handforge can run
```

`author diagrams` uses the Mermaid CLI (`mmdc`, or the command in `HANDFORGE_MMDC`, such as `npx -y @mermaid-js/mermaid-cli`), Graphviz `dot` and Typst. `--check` renders into a temporary directory to prove the sources compile, without touching the committed SVGs.

`author render` writes `brief.pdf` and `guide.pdf` next to the Markdown of every ready challenge (or of the one challenge directory you pass), using `templates/typst/challenge.typ`. Hints and the review are never rendered to PDF. The PDFs are not committed: the content release workflow renders them before it builds the bundle. Pass `--out <dir>` to write them elsewhere, and `--deny-warnings` to fail on Typst warnings. Install [typst](https://github.com/typst/typst#installation) 0.15 or later.

`author lint` prints one finding per line in the form `rule path:line message`, then a summary. It exits with code 0 when there are no errors (warnings are allowed), 1 when there is at least one error, and 2 on usage errors such as a path that is not a track.

A challenge moves through three statuses:

| Status | Meaning | What lint checks |
|---|---|---|
| `planned` | A slot in the track with only `challenge.toml`. | Manifest validity and track structure. |
| `draft` | Being written. | Everything, but content-quality rules are warnings. Validity rules, including the implementation-free rule, stay errors. |
| `ready` | Published to learners. | Everything, as errors. Its core checks must also pass against its oracle in the content release pipeline. |

Each rule below is marked with its class:

- **Validity**: always an error.
- **Quality**: an error for `ready` challenges, a warning for `draft` challenges.
- **Advice**: always a warning.

## Package layout

```text
challenges/<id>/
├── challenge.toml        # manifest
├── brief.md              # what to build and why
├── guide.md              # how to approach it, milestone by milestone
├── review.md             # spaced-repetition questions with answers
├── hints/<milestone>-<n>.md
├── checks/<milestone>.toml
├── bench.toml            # optional performance workloads
├── diagrams/             # *.mmd / *.dot / *.typ sources and their committed *.svg renders
├── fixtures/             # data files the checks copy into each case's directory
└── starters/<language>/  # a compilable skeleton with placeholders only
```

Nothing else belongs in a challenge directory. In particular, source code outside `starters/` fails the content pipeline's scope gate.

The directory name must equal the manifest `id`, which is kebab-case. The track lists ids in `track.toml` and defines topic ids in `topics.toml`.

## Manifest

```toml
schema = 1
id = "consistent-hashing"
title = "Build a consistent-hashing ring"
status = "draft"
difficulty = 2                    # 1..=5, at most one above everything before it
hours = { core = 8, stretch = 4 }
kind = "systems"                  # systems | frontend | fullstack
real_world_system = "Amazon Dynamo"
skill_areas = ["system-design"]   # algorithms-and-data-structures | system-design | performance
topics = ["distributed/consistent-hashing"]
prerequisites = []
harness = ["cli"]                 # cli | tcp | http | udp | browser | sim
oracle = { kind = "reference" }   # or { kind = "external", command = "...", requires = ["..."] }

[languages.rust]
build = "cargo build --release --quiet"
run = "target/release/{bin}"
deps = { policy = "std-only", reason = "Write the ring yourself." }

[[milestones]]
id = "m1"
title = "Place keys on the ring"
core = true
checks = "checks/m1.toml"
```

Milestones are ordered. All core milestones come first, then stretch milestones.

## Section templates

### brief.md

The brief has these second-level sections, in this order:

1. `## At a glance`: two or three sentences, plus difficulty, hours and prerequisites.
2. `## The story`: the production problem that motivates the system.
3. `## What you will build`: scope and the architecture figure.
4. `## Topics covered`: one list item per manifest topic, written as `` **Name** (`topic/id`): why it matters here ``.
5. `## In production`: at least two real systems that use the idea. Each one is a list item with a link to a public source (docs, paper, engineering blog).
6. `## Requirements`: numbered, testable requirements.
7. `## Examples`: at least two `### Example <n>: <title>` subsections, each with a code block showing exact input and output (`console`, `resp`, `http`, `text` …).
8. `## Milestones`: the milestone list with one line per milestone.
9. `## Constraints`: the dependency policy, resource limits and protocols.
10. `## Stretch goals`
11. `## Interview angle`: `### System design` and `### Algorithms and trade-offs`, with at least three questions in total.
12. `## Further reading`

### guide.md

One `## Milestone <n>: <title>` section per milestone, in manifest order. Each section has these subsections:

- `### Concepts`: the theory needed for this milestone.
- `### Design sketch`: data structures and their invariants. Core milestones need a figure here.
- `### Step by step`: an ordered plan of what to decide and build, not code that builds it.
- `### Pitfalls`: the bugs people usually hit.
- `### Verify`: the exact `handforge check --milestone <id>` command and what passing means.

### review.md

At least five questions, each written like this:

```markdown
### Q1: Why does adding a node move only about 1/n of the keys?

**Answer:** …
```

Answers may explain and use pseudocode. They follow the same implementation-free rule as everything else.

## Figures

- Every brief needs at least one architecture figure, and every core milestone section of the guide needs at least one figure.
- A figure is either an image (`![Alt text](diagrams/ring.svg)`) or a paragraph starting with `Figure:` followed by a ```` ```text ```` block holding an ASCII diagram. The ASCII form renders the same in the terminal, HTML and PDF.
- Diagram sources (`.mmd`, `.dot`, `.typ`) live in `diagrams/` next to a committed `.svg` render with the same base name. Run `handforge author diagrams` to regenerate renders. Readers never need the diagram tools installed.
- Write alt text that describes what the figure shows. Terminal readers see the alt text and the path.

## Writing hints

Hints are files named `hints/<milestone>-<n>.md` with `n` = 1, 2, 3. Each core milestone has one to three hints, and they escalate:

1. **Nudge**: point at the concept or the question to ask ("What happens to keys between two nodes when one leaves?").
2. **Direction**: name the technique or the data structure, and why it fits.
3. **Shape**: describe the algorithm step by step in prose or pseudocode, together with its invariants and edge cases.

Even the last hint is not an implementation. A learner who reveals all three hints still writes every line of code. Revealing a hint is recorded in progress, so make each hint worth the cost.

## Oracle policy

A `ready` challenge declares an oracle that proves its core checks are passable:

- `{ kind = "external", command = "...", requires = ["redis-server"] }`: a widely available implementation of the same protocol or format, such as `redis-server`, `gzip` or `nginx`. This is preferred where one exists.
- `{ kind = "reference" }`: a reference solution kept in the private `handforge-reference` repository, never in this one. Only maintainers and the content pipeline can read it.

The content release pipeline runs every core check of every `ready` challenge against its oracle. A failing check blocks the release. Use `reference_for = ["m3"]` on an external oracle when some milestones need the reference solution instead; an entry can also name single cases (`"m3/evicts-oldest"`).

`handforge author oracle <id>` runs the core checks against the oracle and prints milestone and case ids only. `--details` prints the full failure reports, which quote check content. `handforge author oracle --ready` does the same for every ready challenge in the track; `content.yml` runs it before each content release.

- **External.** `command` replaces the solution's run command, and the case arguments follow it. `{fixtures}` is substituted. For server suites, an optional `server` command starts the server instead, with `{port}` substituted; the check file's `[server]` arguments are then ignored. Every executable in `requires` must be on `PATH`.
- **Reference.** The reference solution lives at `<checkout>/<track id>/<challenge id>/` in the `handforge-reference` checkout. It is a project like a learner's repository, built and run with the manifest's `languages.rust` commands (or the first language) and held to the same dependency policy. The checkout is `--reference <dir>`, else `$HANDFORGE_REFERENCE`, else `../handforge-reference` next to this repository. Every file of a reference solution starts with a comment containing `HANDFORGE-REFERENCE`; the scope gate rejects any public file that contains the marker.

## Content pipeline gates

`handforge author gate [--base <ref>] [--local] [--challenge <id>] [--json]` runs the gates that decide whether an authoring change can merge. None of them uses AI.

| Gate | Passes when |
|---|---|
| `scope` | The change touches only the directories of the challenges it writes and adds entries to `topics.toml`. The catalog fields (`id`, `title`, `difficulty`, `kind`, `arc`, `real_world_system`) are unchanged, the status becomes `ready`, and there are no reference-solution files. A change outside `curriculum/<track>/` also sets `needs_maintainer`. |
| `harness` | This handforge supports every harness kind the challenge declares. |
| `lint` | `author lint` reports 0 errors with the challenge linted as `ready`. |
| `oracle` | Every core check passes against the declared oracle. |
| `starter` | Every core milestone has at least one check that fails against the unmodified starter, and the starter builds. |
| `render` | The diagram sources and the brief and guide PDFs render. |
| `bundle` | A dry-run content bundle builds. |

The base is the merge base of `--base` (default `origin/main`) and `HEAD`. With `--local`, uncommitted and untracked files count too, and a gate whose tool is missing (Typst, `mmdc`, `dot`) is skipped instead of failed. Each gate prints a spoiler-free summary (counts, ids and gate names), which is what pull request descriptions show, and a list of problems for the author. `--details` also prints the failing check reports.

The pipeline runs these gates twice: in its own authoring loop, as feedback for the agent, and as the acceptance check in `content-gates.yml`, a separate job built from `main`. See [content-pipeline.md](content-pipeline.md).

## Spoiler etiquette

Maintainers are learners too.

- Never paste brief, guide, hint, check, review or reference text into chat, issues, pull request descriptions or commit messages. Report only file names, lint results and oracle results.
- Commit messages say what changed structurally ("add m3 checks", "fix figure path"), not what the content says.
- Review content in the files themselves, not in summaries.
- Agents follow [`AGENTS.md`](../AGENTS.md) and [`llms.txt`](../llms.txt).

## Implementation-free code

Code blocks tagged `rust`/`rs` are parsed with `syn`, and blocks tagged `ts`, `typescript`, `tsx`, `js`, `javascript`, `jsx` or `mjs` are parsed with `oxc`. Starters are checked the same way. The following are allowed:

- types, structs, enums, traits, interfaces, type aliases and constants
- signatures without bodies, and bodies that are a single placeholder: `todo!()`, `unimplemented!()` (optionally with a message), or `throw new Error("todo…")`
- usage snippets that only bind values and call functions, without control flow

Anything else in a function body, a closure or a `macro_rules!` definition is reported as `code/implementation`. Pseudocode goes in ```` ```text ```` or ```` ```pseudo ```` blocks, which are not parsed. Data and protocol blocks (`console`, `json`, `toml`, `resp`, `http`, `hex` …) are not parsed either.

## Rules

### Track

#### `track/missing`

*Validity.* The track root has no `track.toml`, or the file cannot be parsed. Lint the directory that contains `track.toml`, such as `curriculum/systems`.

#### `track/missing-challenge`

*Validity.* `track.toml` lists a challenge id that no challenge directory declares. The message names the id and its tier. Run `handforge author new <id>` or fix the typo.

#### `track/unreachable-challenge`

*Advice.* A challenge directory exists but its id is not listed in `track.toml`, so no learner will ever get it.

#### `track/duplicate-entry`

*Validity.* A challenge id appears more than once in `track.toml`.

#### `track/first-difficulty`

*Validity.* The first challenge of the track must have difficulty 1.

#### `track/difficulty-jump`

*Validity.* A challenge's difficulty is more than one above the highest difficulty that comes before it. Difficulty rises gradually. It may drop back down to give learners a breather.

#### `track/unknown-prerequisite`

*Validity.* A prerequisite names a challenge that is not in the track.

#### `track/prerequisite-order`

*Validity.* A prerequisite comes later in the track than the challenge that needs it.

#### `track/arc-not-consecutive`

*Validity.* Challenges that share an arc id (a multi-week project, such as a key-value store that later gains replication) must be consecutive in track order.

#### `track/arc-part-sequence`

*Validity.* An arc's parts must be numbered 1, 2, 3 … in track order.

#### `track/frontend-share`

*Validity.* `frontend` and `fullstack` challenges make up more than 10% of the track. The curriculum is mostly about systems.

### Topics

#### `topics/missing`

*Validity.* The track has no `topics.toml`, or the file cannot be parsed.

#### `topics/duplicate`

*Validity.* `topics.toml` defines the same topic id twice.

#### `topics/invalid-id`

*Validity.* A topic id must be lowercase and hierarchical, made of kebab-case segments joined by `/`, such as `storage/lsm-tree`.

### Manifest

#### `manifest/invalid`

*Validity.* `challenge.toml` cannot be parsed: a syntax error, an unknown field or a value of the wrong type. The message includes the parser's location.

#### `manifest/schema`

*Validity.* The manifest declares a `schema` version this handforge does not support. Upgrade handforge, or fix the number.

#### `manifest/invalid-id`

*Validity.* The challenge id is not kebab-case (lowercase ASCII letters, digits and single hyphens).

#### `manifest/id-mismatch`

*Validity.* The directory name differs from the manifest `id`.

#### `manifest/duplicate-id`

*Validity.* Two challenge directories declare the same id. The message lists both paths.

#### `manifest/difficulty-range`

*Validity.* `difficulty` must be between 1 and 5.

#### `manifest/unknown-topic`

*Validity.* A topic id is not defined in the track's `topics.toml`. Add it there or fix the id.

#### `manifest/no-skill-area`

*Validity.* `skill_areas` is empty. Every challenge trains at least one core skill area: algorithms and data structures, system design, or performance.

#### `manifest/unknown-harness`

*Validity.* A `harness` kind is not one of `cli`, `tcp`, `http`, `udp`, `browser` or `sim`.

#### `manifest/arc-part`

*Validity.* An arc `part` number must be 1 or more.

#### `manifest/missing-real-world-system`

*Quality.* The manifest does not name the production system the challenge mirrors (`real_world_system`).

#### `manifest/missing-hours`

*Quality.* The manifest has no `hours = { core = …, stretch = … }` estimate. Learners plan their week with it.

#### `manifest/no-language`

*Quality.* The manifest has no `[languages.<lang>]` table with build and run commands.

#### `manifest/unknown-language`

*Validity.* A language is not one of `rust` or `typescript`.

#### `manifest/missing-dependency-policy`

*Quality.* A supported language has no `deps` policy. Use `{ policy = "std-only", reason = "…" }` or `{ policy = "allowlist", allow = ["…"], reason = "…" }`. The reason tells the learner why the restriction exists.

#### `manifest/missing-oracle`

*Quality.* The manifest declares no `oracle`. See [Oracle policy](#oracle-policy).

#### `manifest/no-milestones`

*Quality.* The challenge defines no `[[milestones]]`.

#### `manifest/no-core-milestone`

*Quality.* At least one milestone must be `core = true`. Completing a challenge means passing every core milestone.

#### `manifest/stretch-before-core`

*Validity.* All core milestones must come before any stretch milestone.

#### `manifest/duplicate-milestone`

*Validity.* Two milestones share an id.

#### `manifest/missing-check-file`

*Quality.* A milestone's `checks` file does not exist. The message names the milestone.

#### `manifest/missing-bench-file`

*Quality.* The manifest's `bench` file does not exist.

### Checks

#### `checks/invalid`

*Quality.* A milestone's check file or the `bench` file does not parse as the check DSL. The finding gives the file, the line and the parser's message: an unknown field, a fixture that does not exist under `fixtures/`, or a check file without any `[[case]]` (which would let the milestone pass without checking anything). See `docs/check-dsl.md`.

### Layout

#### `layout/missing-file`

*Quality.* A required file or directory is missing: `brief.md`, `guide.md`, `review.md`, `hints/`, `checks/`, `diagrams/`, or `starters/<lang>/` for each supported language. The message names the challenge and the file.

### Brief

#### `brief/missing-section`

*Quality.* `brief.md` lacks one of the twelve required `##` sections. See [brief.md](#briefmd).

#### `brief/section-order`

*Quality.* The brief's sections are out of order. The message names the two sections involved.

#### `brief/production-examples`

*Quality.* `## In production` needs at least two real production examples as list items.

#### `brief/production-source`

*Quality.* A production example has no link to a public source. The message names the example.

#### `brief/topic-missing`

*Quality.* `## Topics covered` does not mention a topic declared in the manifest. Mention each topic id in backticks.

#### `brief/topic-extra`

*Quality.* `## Topics covered` mentions a topic id that the manifest does not declare.

#### `brief/examples-count`

*Quality.* `## Examples` needs at least two `### Example <n>: <title>` subsections.

#### `brief/example-code-block`

*Quality.* An example has no code block with its exact input and output.

#### `brief/interview-subsections`

*Quality.* `## Interview angle` needs both `### System design` and `### Algorithms and trade-offs`.

#### `brief/interview-questions`

*Quality.* `## Interview angle` needs at least three questions (list items) in total.

#### `brief/architecture-figure`

*Quality.* The brief has no figure. See [Figures](#figures).

### Guide

#### `guide/missing-milestone`

*Quality.* `guide.md` has no `## Milestone <n>: <title>` section for a milestone.

#### `guide/milestone-order`

*Quality.* The guide's milestone sections are not in manifest order.

#### `guide/missing-subsection`

*Quality.* A milestone section lacks Concepts, Design sketch, Step by step, Pitfalls or Verify. The message names the milestone.

#### `guide/verify-command`

*Quality.* A Verify subsection does not contain `handforge check` together with its milestone id.

#### `guide/milestone-figure`

*Quality.* A core milestone section has no figure.

### Figures and diagrams

#### `figure/broken-reference`

*Quality.* A document references an image that does not exist. The message gives the path and the line.

#### `diagram/missing-render`

*Quality.* A diagram source in `diagrams/` has no `.svg` with the same base name. Run `handforge author diagrams` and commit the result.

### Code

#### `code/implementation`

*Validity, also for drafts.* A code block, hint, review answer or starter contains solution code. The message names the function and the line. Replace the body with a placeholder, or move the explanation to prose or pseudocode. See [Implementation-free code](#implementation-free-code).

#### `code/unparseable`

*Validity.* A Rust or TypeScript block cannot be parsed, so the linter cannot prove it is implementation-free. Fix the syntax, or retag the block as `text` or `pseudo` if it is pseudocode.

#### `code/unsupported-language`

*Validity.* A code block uses a programming language the linter cannot check (for example `python` or `go`). Use Rust or TypeScript for code, or `text`/`pseudo` for pseudocode.

#### `code/missing-language`

*Quality.* A fenced code block has no language tag. Tag it, using `text` if it is plain text.

### Hints

#### `hints/missing`

*Quality.* A core milestone has no hint files.

#### `hints/too-many`

*Validity.* A milestone has more than three hint files.

#### `hints/unknown-milestone`

*Quality.* A hint file names a milestone that does not exist, or its name is not `<milestone>-<n>.md`.

#### `hints/numbering`

*Quality.* A milestone's hint files are not numbered 1, 2, 3 without gaps.

### Review

#### `review/too-few-questions`

*Quality.* `review.md` has fewer than five `### Q<n>: …` questions.

#### `review/missing-answer`

*Quality.* A review question has no `**Answer:**` paragraph.
