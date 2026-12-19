# Authoring rubric

The content pipeline's independent review grades every authored or revised challenge against this rubric (design D20). The review runs in a fresh agent context with the `handforge-review-challenge` skill, after every gate in `handforge author gate` has passed. It writes a JSON verdict that `handforge author verify-review` checks against [`review-verdict.schema.json`](review-verdict.schema.json).

The gates already prove what a machine can prove: lint at `ready`, the oracle, failing checks against the starter, rendering and bundling. The review judges what they can't: whether the challenge teaches well and is right.

## How to review

1. Read the catalog entry (`challenge.toml`) and the challenge's place in the track: the challenges before it, and the earlier parts of its arc.
2. Read `brief.md`, `guide.md`, `hints/`, `review.md`, `checks/`, `bench.toml` (if any), the diagrams and the starter, in that order.
3. Score each criterion from 1 to 5 using the anchors below. Score what is in the files, not what the author intended.
4. List every problem as an issue: the criterion, a severity, the file (relative to the challenge directory), the line if you can, a description, and optionally a suggestion.
5. Write `verdict.json`. Never paste challenge text into chat, pull requests or issues; the verdict file goes only to the authoring agent.

## Criteria

### `correctness`: technical correctness

Every statement about algorithms, protocols, complexity and production behavior is true, and the specification is complete enough to implement unambiguously.

- **5**: Precise and correct throughout; edge cases are specified.
- **3**: Correct, with minor imprecision that won't mislead.
- **1**: A wrong claim, an inconsistent specification, or a requirement that can't be met.

### `clarity`: clarity

A learner at this point in the track can follow the brief and the guide without outside help. Terms are defined before use, and figures illustrate the hard parts.

- **5**: Clear, well ordered, well illustrated.
- **3**: Understandable, with some dense or out-of-order passages.
- **1**: Confusing or missing explanations of what to build.

### `difficulty_fit`: fit with the difficulty curve

The work matches the declared difficulty and hours, and builds on what earlier challenges taught. Arc parts build on the earlier parts.

- **5**: Right size; core and stretch are split sensibly.
- **3**: Somewhat too big or too small for its slot.
- **1**: Far beyond, or far below, its difficulty; depends on things the track hasn't covered.

### `production_examples`: real production examples

The "In production" section names real systems that use the technique, with accurate descriptions and working links, and the interview angle reflects real interview questions.

- **5**: Specific, accurate, sourced examples.
- **3**: Real but generic examples.
- **1**: Invented, wrong or missing examples.

### `no_hidden_solution`: no solution hidden in prose

The content explains, illustrates and specifies, but never implements. Prose, pseudocode, tables and figures must not spell out an implementation step by step so that the learner only transcribes it. (Code blocks and starters are already checked by lint.)

- **5**: The learner designs and writes every part themselves.
- **3**: A passage is more prescriptive than needed.
- **1**: Any part of a core milestone can be transcribed rather than written.

### `hint_progression`: hints that build up gradually

Each core milestone has hints that go from a nudge to a near-answer without giving the code. Earlier hints never spoil later ones.

- **5**: Each hint adds one useful step.
- **3**: Hints help, but jump too far or repeat each other.
- **1**: The first hint gives the answer away, or the hints don't help.

### `examples_match_checks`: examples that match the checks

Every example in the brief and the guide agrees with what the checks expect: formats, error messages, exit codes and edge cases. Each check case's `explains` and `guide` link point to the right place.

- **5**: Examples and checks agree exactly.
- **3**: Minor mismatches in wording or formatting that a learner would resolve.
- **1**: An example contradicts a check.

## Severities

- **`blocker`**: must be fixed before the challenge ships (a wrong claim, a contradiction between an example and a check, a hidden solution).
- **`major`**: should be fixed in this attempt; it noticeably hurts learning.
- **`minor`**: worth fixing, but not on its own a reason to fail.

## The verdict

```json
{
  "schema": 1,
  "challenge": "<id>",
  "verdict": "pass",
  "scores": {
    "correctness": 5,
    "clarity": 4,
    "difficulty_fit": 4,
    "production_examples": 4,
    "no_hidden_solution": 5,
    "hint_progression": 4,
    "examples_match_checks": 5
  },
  "issues": [
    { "criterion": "clarity", "severity": "minor", "file": "guide.md", "line": 42, "description": "…", "suggestion": "…" }
  ],
  "summary": "…"
}
```

The rules that `handforge author verify-review <file> --challenge <id>` enforces on top of the schema:

- A `pass` verdict needs every score at **3 or more** and **no blocker** issues.
- A `fail` verdict lists **at least one issue**, so the author knows what to fix.
- The verdict names the challenge under review.

A file that is not valid JSON, does not match the schema, or breaks these rules counts as a failed review. `verify-review` exits 0 only for a valid passing verdict, and prints only counts and scores, never issue text.
