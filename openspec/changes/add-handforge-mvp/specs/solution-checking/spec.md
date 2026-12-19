# Spec Delta

## Purpose

Verifies the learner's hand-written solution against each milestone's acceptance checks by treating the program as a black box. Feedback is precise but never shows how to implement the solution.

## ADDED Requirements

### Requirement: Check command
`handforge check` SHALL build the current challenge and run the checks for the first core milestone that hasn't passed. Checks for milestones that already passed SHALL run again as regression checks. `--milestone <id>` SHALL run one milestone and `--all` SHALL run every milestone, including stretch ones. The challenge is taken from the current directory or from `--challenge <id>`.

#### Scenario: Default milestone selection
- **GIVEN** milestones `m1` and `m2` have passed and `m3` is the next core milestone
- **WHEN** the learner runs `handforge check`
- **THEN** the checks for `m3` run, followed by regression checks for `m1` and `m2`
- **AND** the results are grouped by milestone

### Requirement: Build step
Before running checks, the CLI SHALL run the build command that the challenge declares for the project's language. If the build fails, the CLI SHALL show the compiler output, run no checks and record no milestone result.

#### Scenario: Compilation error
- **WHEN** the learner's Rust project does not compile
- **THEN** `handforge check` shows the compiler errors, runs no checks, and exits non-zero

### Requirement: Black-box execution
Checks SHALL interact with the learner's program only through command-line arguments, stdin, stdout, stderr, exit codes, files in an isolated temporary directory, TCP and HTTP. Checks SHALL NOT link against, inspect or parse the learner's source code.

#### Scenario: CLI case in isolation
- **WHEN** a CLI check case runs
- **THEN** the program runs in a fresh temporary directory with the case's arguments, stdin and input files
- **AND** its stdout, stderr, exit code and output files are compared with the case's expectations

#### Scenario: Any implementation language
- **WHEN** a TypeScript implementation that behaves correctly is checked against a suite written for a challenge that supports TypeScript
- **THEN** the same check suite passes without modification

### Requirement: Expectation matching
Check cases SHALL support exact, line-normalized, regular-expression, JSON-equivalent and byte-exact matching for output, and each case SHALL have a timeout. Line-normalized matching trims trailing whitespace and can ignore line order. JSON-equivalent matching ignores whitespace and the order of object keys.

#### Scenario: JSON-equivalent output
- **GIVEN** a case that expects the JSON `{"a":1,"b":[2,3]}` using JSON-equivalent matching
- **WHEN** the program prints `{ "b": [2, 3], "a": 1 }`
- **THEN** the case passes

#### Scenario: Case timeout
- **WHEN** the program does not exit within the case's timeout
- **THEN** the program is killed and the case fails with a timeout message giving the limit

### Requirement: Network checks
For a server challenge, the harness SHALL start the learner's program on a free port, passed as `{port}` in its arguments and as the `PORT` environment variable. It SHALL wait until the port accepts connections, then run scripted exchanges over one or more concurrent connections. When a check needs an upstream service, the harness SHALL start a fixture service and pass its address to the program.

#### Scenario: Server never starts listening
- **WHEN** the learner's server does not accept connections on the given port within the startup timeout
- **THEN** the case fails with a message that the server did not start listening on that port in time

#### Scenario: Proxy with a fixture upstream
- **WHEN** a rate-limiter check runs
- **THEN** the harness starts a fixture HTTP upstream, passes its address to the learner's proxy, and checks the responses the proxy forwards and the requests it rejects

### Requirement: Failure feedback
For each failed case, the CLI SHALL show:
- the case name and a sentence on what it verifies
- the input that was sent
- a diff of expected and actual output, truncated for large outputs
- the guide section to reread

Feedback SHALL NOT include solution code.

#### Scenario: Wrong status code
- **WHEN** a case expects HTTP status 404 for a missing file and the server returns 500
- **THEN** the report shows the request sent, the expected status 404, the actual status 500, what the case verifies, and a reference to the relevant guide section

### Requirement: Isolation and cleanup
Every process the harness spawns SHALL be terminated, and every temporary directory removed, after each case. This SHALL also happen after a timeout, a failure, or an interruption by the learner.

#### Scenario: Interrupted check run
- **WHEN** the learner presses Ctrl-C while a server check is running
- **THEN** the learner's server process and every fixture process are terminated before the CLI exits
- **AND** no ports remain bound by those processes

### Requirement: Dependency policy enforcement
Before running checks, the CLI SHALL compare the project's direct third-party dependencies with the challenge's policy for that language. If a dependency violates the policy, the CLI SHALL fail with its name and the reason for the restriction, and run no checks. Path dependencies on the learner's own earlier challenge projects in the workspace SHALL always be allowed.

#### Scenario: Forbidden crate
- **GIVEN** the `jq-lite` policy is `std-only`
- **WHEN** the learner's `Cargo.toml` depends on `serde_json`
- **THEN** `handforge check` fails with a policy violation naming `serde_json` and the reason, and runs no checks

#### Scenario: Reusing an earlier challenge
- **WHEN** the `git-internals` project has a path dependency on the learner's own `challenges/04-gzip` crate
- **THEN** the dependency policy check accepts it

### Requirement: Milestone results recorded
When every check of a milestone passes, the CLI SHALL record a milestone-passed event the first time that happens. A later regression SHALL be shown as a warning and SHALL NOT revoke the recorded pass.

#### Scenario: First pass
- **WHEN** all checks of `m1` pass for the first time
- **THEN** a milestone-passed event for `m1` is appended to the progress log
- **AND** running the same passing checks again adds no new milestone-passed event

#### Scenario: Regression
- **GIVEN** `m1` passed earlier
- **WHEN** a later run fails one of `m1`'s checks
- **THEN** the output warns about a regression in `m1`, and `m1` stays recorded as passed

### Requirement: Arc regression
For arc part `n`, the checks SHALL include the core checks of every earlier part of the same arc.

#### Scenario: Part two breaks part one
- **WHEN** the learner runs `handforge check` for `redis-data-persistence` and a `redis-protocol` core check fails
- **THEN** the output reports the failure under the heading "regression: redis-protocol"

### Requirement: Benchmarks
`handforge bench` SHALL run the challenge's declared workloads and report throughput and p50, p95 and p99 latency. It SHALL compare the results with the declared thresholds multiplied by the configured `bench.scale`, and append the results to the benchmark history. A performance milestone SHALL pass only when its thresholds are met.

#### Scenario: Throughput below threshold
- **GIVEN** a performance milestone requiring 50,000 operations per second with `bench.scale = 1.0`
- **WHEN** the learner's server reaches 32,000 operations per second
- **THEN** the milestone does not pass, and the report shows the measured and required values

#### Scenario: Slower machine
- **GIVEN** `bench.scale = 0.5`
- **WHEN** a 50,000 operations per second threshold is evaluated
- **THEN** the effective threshold is 25,000 operations per second, and the report states the scale used

### Requirement: Completion
`handforge complete [id]` SHALL succeed only when every core milestone of the challenge has a recorded pass. It SHALL then record a completion event and continue with the completion attestation and the retrospective.

#### Scenario: Core milestone missing
- **WHEN** the learner runs `handforge complete` while core milestone `m3` has not passed
- **THEN** the command refuses, lists `m3` as the remaining milestone, and exits non-zero

#### Scenario: All core milestones passed
- **WHEN** every core milestone has passed and the learner runs `handforge complete`
- **THEN** a completion event is recorded and the challenge is no longer active

### Requirement: Machine-readable results
`handforge check --json` and `handforge bench --json` SHALL print results as JSON with per-case status, timings and failure details. The exit status SHALL be zero only when every selected case passes.

#### Scenario: JSON check output
- **WHEN** the learner runs `handforge check --json` and one case fails
- **THEN** the output is a JSON document listing each case with `status` set to `pass` or `fail`
- **AND** the process exits non-zero
