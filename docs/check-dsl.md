# Check DSL reference

Acceptance checks are TOML files in a challenge's content directory. The
harness (`crates/handforge-harness`) runs the learner's program as a black
box: it passes arguments, stdin, files, environment variables and TCP or HTTP
traffic, and compares what comes back. It never reads the learner's source.

```
<challenge>/
  challenge.toml      languages (build and run commands), milestones, bench file
  checks/m1.toml      one check file per milestone
  checks/m2.toml
  fixtures/           input files, expected outputs, static roots for servers
  bench.toml          optional benchmark workloads
```

Every code block below tagged `toml` is parsed by a test
(`dsl::tests::every_doc_example_parses`), so the examples stay valid.

## Contents

- [Files and errors](#files-and-errors)
- [Cases](#cases)
- [CLI cases](#cli-cases)
- [Matchers](#matchers)
- [Exit codes and output files](#exit-codes-and-output-files)
- [Server cases](#server-cases)
- [Steps](#steps)
- [Fixture upstreams](#fixture-upstreams)
- [Placeholders](#placeholders)
- [Probes](#probes)
- [Time limits](#time-limits)
- [Benchmarks (`bench.toml`)](#benchmarks-benchtoml)
- [What a failure report shows](#what-a-failure-report-shows)

## Files and errors

`challenge.toml` names the check file of each milestone and the commands that
build and run a solution in each language. The run command is resolved
against the learner's project directory; `{bin}` is the language's `bin` (the
challenge id when not given). Case arguments are appended to it.

```toml
# challenge.toml (excerpt)
bench = "bench.toml"

[languages.rust]
build = "cargo build --release"
run = "target/release/{bin}"
bin = "greet"
deps = { policy = "std-only", reason = "The point is to write the parser yourself." }

[languages.typescript]
build = "npm ci && npm run build"
run = "node dist/main.js"
deps = { policy = "allowlist", allow = ["typescript", "@types/node"], reason = "No parser libraries." }

[[milestones]]
id = "m1"
title = "Arguments"
core = true
checks = "checks/m1.toml"
```

Parsing is strict:

- Unknown fields are errors, so a typo never silently disables a check.
- Every error names the file and line: `checks/m2.toml:14: case "keep-alive":
  expect_http takes …`.
- Fixture files a case refers to must exist under `fixtures/`, and fixture
  paths may not be absolute or contain `..`.
- Case ids must be unique within a file and contain no whitespace.

The harness loads every selected check file before it builds anything, so a
content error is reported as such and never as a failure of the learner's
program.

## Cases

A check file is a list of `[[case]]` tables. Every case has:

| Field | Meaning |
| --- | --- |
| `id` | Required. Unique in the file, no whitespace. Shown in reports. |
| `explains` | One sentence on what the case verifies. Shown when it fails. |
| `guide` | The guide section to reread, such as `guide.md#milestone-2-status-codes`. Shown when it fails. |
| `timeout_ms` | The case's time limit (see [Time limits](#time-limits)). |
| `files` | Fixture files copied into the case's temporary directory: `"inputs/a.txt"` (same relative path) or `{ from = "inputs/a.txt", to = "a.txt" }`. Directories are copied recursively. |
| `env` | Extra environment variables for the program. Placeholders are substituted. |

A case is a **CLI case** (run the program once), a **steps case** (start a
server and run a script against it) or a **probe case** (start a server and
run a built-in probe against it). A case with `steps` or `probe` is a server
case; anything else is a CLI case.

Every case runs in a fresh temporary directory, which is the program's
working directory and is removed afterwards, together with every process the
program started.

## CLI cases

| Field | Meaning |
| --- | --- |
| `args` | Arguments after the run command. Placeholders are substituted. |
| `stdin` | Text written to stdin (placeholders substituted), then stdin is closed. |
| `stdin_hex` | Bytes written to stdin, as hex (spaces and `_` are ignored). |
| `stdin_file` | A fixture file written to stdin. |
| `expect.stdout`, `expect.stderr` | [Matchers](#matchers) for the output streams. Unchecked when absent. |
| `expect.exit` | The exit status: a code, `"nonzero"` or `"any"`. Defaults to `0`. |
| `expect.files` | Files the program must leave in its directory, each with a matcher. |

Without `stdin*` the program's stdin is empty (closed at once).

```toml
# checks/m1.toml
[[case]]
id = "greets-by-name"
explains = "The program greets the name given as its first argument."
guide = "guide.md#milestone-1-arguments"
args = ["Ada"]
expect.stdout = "Hello, Ada!\n"

[[case]]
id = "no-name-is-a-usage-error"
explains = "Without a name the program prints usage to stderr and exits with 2."
args = []
expect = { stderr = { regex = "(?i)usage" }, exit = 2 }
```

Input can come from stdin, from fixture files, or both:

```toml
[[case]]
id = "counts-lines-on-stdin"
args = ["-l"]
stdin = "one\ntwo\nthree\n"
expect.stdout = "3\n"

[[case]]
id = "binary-stdin"
args = ["--hex"]
stdin_hex = "de ad be ef"
expect.stdout = "deadbeef\n"

[[case]]
id = "reads-files-from-its-directory"
files = ["inputs/words.txt", { from = "inputs/big.txt", to = "data/big.txt" }]
args = ["words.txt", "data/big.txt"]
env = { NO_COLOR = "1" }
expect.stdout.lines_file = "expected/words.out"

[[case]]
id = "stdin-from-a-fixture"
stdin_file = "inputs/words.txt"
expect.stdout = { regex = '^\d+\n$' }
```

## Matchers

A matcher is a table with exactly one kind. A plain string is shorthand for
`exact`.

| Kind | Passes when |
| --- | --- |
| `exact = "…"` / `exact_file = "…"` | The output equals the text byte for byte. A failure that differs only in trailing whitespace says so. |
| `lines = "…"` / `lines_file = "…"` | The outputs are equal after trimming trailing whitespace from each line and dropping trailing empty lines. Add `unordered = true` to ignore line order. |
| `regex = "…"` | The regular expression matches somewhere in the output (Rust `regex` syntax). Anchor with `^` and `$`; `$` matches only at the very end unless you use `(?m)`. |
| `json = "…"` / `json_file = "…"` | The output is JSON equal to the expected value, ignoring whitespace and object key order; numbers compare by value (`1` equals `1.0`). Several whitespace-separated values (a JSON stream) compare one by one. |
| `bytes = "…"` / `bytes_file = "…"` | The output equals the bytes exactly. `bytes` is hex. A failure shows a hex dump diff and the first differing offset. |

`*_file` paths are relative to `fixtures/`. `exact` and `lines` text gets
[placeholders](#placeholders) substituted; `json`, `bytes` and file contents
do not.

```toml
[[case]]
id = "exact"
args = ["hello"]
expect.stdout = "hello\n"

[[case]]
id = "lines"
args = ["list"]
expect.stdout.lines = """
alpha
beta
"""

[[case]]
id = "lines-in-any-order"
args = ["list", "--parallel"]
expect.stdout = { lines = "alpha\nbeta\n", unordered = true }

[[case]]
id = "regex"
args = ["--version"]
expect.stdout.regex = '^\w+ \d+\.\d+\.\d+\n$'

[[case]]
id = "json-equivalent"
explains = "Key order and whitespace do not matter, values do."
args = ["dump"]
expect.stdout.json = '{"a": 1, "b": [2, 3]}'

[[case]]
id = "byte-exact"
args = ["encode"]
stdin = "hi"
expect.stdout.bytes = "68 69 0a"

[[case]]
id = "expected-output-from-fixtures"
args = ["render"]
expect.stdout.exact_file = "expected/render.txt"
expect.stderr.lines_file = "expected/render.err"
```

## Exit codes and output files

`expect.exit` is `0` unless given. `"nonzero"` accepts any non-zero exit code
but not death by a signal; `"any"` does not check. A program killed by a
signal is reported with the signal's name.

`expect.files` maps a path relative to the case directory to a matcher. The
file must exist when the program exits.

```toml
[[case]]
id = "writes-an-output-file"
args = ["copy", "in.txt", "out/copy.txt"]
files = [{ from = "inputs/in.txt", to = "in.txt" }]
expect.files."out/copy.txt" = { exact_file = "inputs/in.txt" }

[[case]]
id = "missing-input-fails"
args = ["copy", "missing.txt", "out.txt"]
expect.exit = "nonzero"
expect.stderr.regex = 'missing\.txt'

[[case]]
id = "help-exit-status-not-checked"
args = ["--help"]
expect = { exit = "any", stdout = { regex = "(?i)usage" } }

[[case]]
id = "prints-the-absolute-path"
args = ["resolve", "a.txt"]
files = [{ from = "inputs/in.txt", to = "a.txt" }]
expect.stdout = "{tmp}/a.txt\n"
```

## Server cases

A `[server]` block says how to start the program for steps and probe cases:

| Field | Meaning |
| --- | --- |
| `args` | Arguments after the run command. `{port}` is the port to listen on. |
| `env` | Extra environment variables. `PORT` is always set to the port as well. |
| `ready_timeout_ms` | How long the server may take to accept connections (default 5000). |

For every case the harness picks a free port, starts the server in a fresh
temporary directory, and polls `127.0.0.1:<port>` every 25 ms until it accepts
a connection. If the server exits first, the case fails with its exit status
and the end of its stderr; if it never listens, the case fails saying it did
not start listening on that port in time. After the case the server and all
its child processes are stopped (SIGTERM, then SIGKILL after 500 ms).

A case can override the block with `server = { … }`: `args` and
`ready_timeout_ms` replace the file's values, `env` is merged into them. A
case-level `server` also works in a file without a `[server]` block.

```toml
[server]
args = ["--port", "{port}", "--root", "{fixtures}/www"]
env = { LOG_LEVEL = "debug" }
ready_timeout_ms = 3000

[[case]]
id = "serves-index"
explains = "GET / returns the index page with status 200."
guide = "guide.md#milestone-1-serving-files"
steps = [
  { http = { path = "/", expect = { status = 200, headers = { "content-type" = { regex = "^text/html" } }, body = { exact_file = "www/index.html" } } } },
]

[[case]]
id = "missing-file-404"
explains = "A request for a file that does not exist gets 404 Not Found."
guide = "guide.md#milestone-2-status-codes"
steps = [
  { connect = "c1" },
  { send = { conn = "c1", data = "GET /missing.txt HTTP/1.1\r\nHost: localhost\r\n\r\n" } },
  { expect_http = { conn = "c1", status = 404 } },
]

[[case]]
id = "port-from-the-environment"
server = { args = ["--root", "{fixtures}/www"] }
steps = [
  { http = { path = "/", expect = { status = 200 } } },
]
```

## Steps

`steps` is an array of single-key tables, run in order. Connections are
named; `connect` opens one, and the others refer to it with `conn`.

| Step | Meaning |
| --- | --- |
| `{ connect = "c1" }` | Open a TCP connection to the server. |
| `{ send = { conn = "c1", data = "…" } }` | Send text (placeholders substituted). |
| `{ send_hex = { conn = "c1", data = "de ad" } }` | Send bytes given as hex. |
| `{ expect_bytes = { conn = "c1", hex = "…" } }` | Read exactly that many bytes and compare. `text = "…"` instead of `hex` gives the bytes as text. |
| `{ expect_line = { conn = "c1", exact = "…" } }` | Read one line (up to `\n`, with `\r\n` or `\n` stripped) and match it with `exact`, `regex` or `json`. |
| `{ expect_http = { conn = "c1", status = 200, headers = { … }, body = … } }` | Read one HTTP/1.x response (Content-Length, chunked or until close; 1xx responses are skipped) and check it. `no_body = true` for responses to `HEAD`. |
| `{ http = { method = "GET", path = "/", headers = { … }, body = "…", expect = { … } } }` | Send a well-formed HTTP/1.1 request and check the response. Without `conn` it uses a fresh connection with `Connection: close`; with `conn` it opens or reuses that keep-alive connection. `HEAD` implies `no_body`. |
| `{ sleep_ms = 100 }` | Wait. |
| `{ close = "c1" }` | Close the client side. |
| `{ expect_closed = "c1" }` | The server must close the connection within 1000 ms, or `{ conn = "c1", within_ms = 300 }`. |
| `{ parallel = [[ … ], [ … ]] }` | Run two or more branches of steps at the same time. Each connection belongs to one branch. |
| `{ expect_upstream = { upstream = "backend", requests = 2 } }` | The fixture upstream has received exactly that many requests so far. |

HTTP `expect` tables take `status`, `headers` (names are case-insensitive;
values are matchers or plain strings), `body` (a matcher or a plain string)
and `no_body`.

```toml
[server]
args = ["--port", "{port}"]

[[case]]
id = "keep-alive"
explains = "Two requests on one connection both get answers."
steps = [
  { http = { conn = "k", path = "/a.txt", expect = { status = 200, body = "A\n" } } },
  { http = { conn = "k", path = "/b.txt", expect = { status = 200, body = { regex = "^B" } } } },
]

[[case]]
id = "head-has-headers-but-no-body"
steps = [
  { http = { method = "HEAD", path = "/a.txt", expect = { status = 200, headers = { "Content-Length" = "2" } } } },
]

[[case]]
id = "post-with-a-body"
steps = [
  { http = { method = "POST", path = "/echo", headers = { "Content-Type" = "application/json" }, body = '{"n": 1}', expect = { status = 201, body = { json = '{"n": 1}' } } } },
]

[[case]]
id = "connection-close-is-honoured"
steps = [
  { connect = "c" },
  { send = { conn = "c", data = "GET /a.txt HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n" } },
  { expect_http = { conn = "c", status = 200 } },
  { expect_closed = { conn = "c", within_ms = 500 } },
]
```

A line protocol over raw TCP, with two clients at once:

```toml
[server]
args = ["--listen", "127.0.0.1:{port}"]

[[case]]
id = "ping"
steps = [
  { connect = "a" },
  { send = { conn = "a", data = "PING\n" } },
  { expect_line = { conn = "a", exact = "PONG" } },
  { send_hex = { conn = "a", data = "00 01 02" } },
  { expect_bytes = { conn = "a", text = "ERR binary\n" } },
  { close = "a" },
]

[[case]]
id = "a-slow-client-does-not-block-others"
steps = [
  { connect = "slow" },
  { connect = "fast" },
  { parallel = [
    [ { send = { conn = "slow", data = "WAIT 300\n" } }, { expect_line = { conn = "slow", regex = "^DONE" } } ],
    [ { send = { conn = "fast", data = "STATUS\n" } }, { expect_line = { conn = "fast", json = '{"ok": true}' } } ],
  ] },
]
```

## Fixture upstreams

Proxies and gateways need something to forward to. `[upstream.<name>]`
declares an in-process fixture service that the harness starts on a free
loopback port for every case of the file and stops afterwards:

| `service` | Behaviour |
| --- | --- |
| `echo_http` | Answers `200` with the body `"<METHOD> <target>\n"` followed by the request body. Adds `x-upstream: <name>` and echoes each request header as `x-echo-<lowercased name>`. `/status/<code>` answers with that status. |
| `slow_http` | Like `echo_http`, after `delay_ms` (default 1000). |
| `static_files` | Serves files under `root` (placeholders substituted; usually `{fixtures}/…`), `404` otherwise. |

Pass an upstream's address to the program with a placeholder:
`{upstream.backend}` is `127.0.0.1:<port>`, `{upstream.backend.port}`,
`{upstream.backend.host}` and `{upstream.backend.url}` (`http://127.0.0.1:<port>`)
are its parts. Each upstream counts the requests it received, which
`expect_upstream` and the `ratelimit.burst` probe check.

```toml
[upstream.backend]
service = "echo_http"

[upstream.slow]
service = "slow_http"
delay_ms = 2000

[upstream.files]
service = "static_files"
root = "{fixtures}/www"

[server]
args = ["--port", "{port}", "--upstream", "{upstream.backend.url}"]

[[case]]
id = "forwards-the-request"
explains = "The proxy forwards method, path and headers and returns the upstream's answer."
steps = [
  { expect_upstream = { upstream = "backend", requests = 0 } },
  { http = { path = "/hello?x=1", headers = { "X-Request-Id" = "42" }, expect = { status = 200, body = "GET /hello?x=1\n", headers = { "x-upstream" = "backend", "x-echo-x-request-id" = "42" } } } },
  { expect_upstream = { upstream = "backend", requests = 1 } },
]

[[case]]
id = "slow-upstream-times-out"
server = { args = ["--port", "{port}", "--upstream", "{upstream.slow.url}", "--upstream-timeout-ms", "500"] }
steps = [
  { http = { path = "/", expect = { status = 504 } } },
]

[[case]]
id = "static-upstream"
server = { args = ["--port", "{port}", "--upstream", "{upstream.files}"] }
steps = [
  { http = { path = "/index.html", expect = { status = 200, headers = { "x-upstream" = "files" } } } },
  { http = { path = "/nope", expect = { status = 404 } } },
]
```

Upstreams also start for CLI cases, so a CLI client can be checked against
them (`args = ["fetch", "{upstream.backend.url}/x"]`).

## Placeholders

| Placeholder | Value | Where |
| --- | --- | --- |
| `{port}` | The server's port. | Server cases only (`[server]`, steps, probes). |
| `{fixtures}` | Absolute path of the challenge's `fixtures/` directory. | Everywhere. |
| `{tmp}` | Absolute path of the case's temporary directory (the program's working directory). | Everywhere. |
| `{upstream.NAME}`, `.port`, `.host`, `.url` | A fixture upstream's address. | Wherever the file declares `NAME`. |
| `{client}` | The client index (0, 1, …). | Probe paths, headers and payloads. |

Placeholders are substituted in arguments, environment values, stdin text,
`send` data, HTTP paths, headers and bodies, and `exact` and `lines`
expectations. Any other text in braces, such as JSON or `\d{3}`, is left
alone. Using `{port}` in a CLI case or an undeclared upstream is an error.

## Probes

Some checks cannot be written as a script: many concurrent clients,
sustained load, binary or length-prefixed protocols, timing. A probe case
runs a built-in Rust probe with parameters from TOML:
`probe = { name = "…", … }` (or a `[case.probe]` table). Probes are generic
clients; none of them knows about a particular solution.

### `http.concurrent_get`

`clients` clients each send `requests_each` requests at the same time; every
response must have `status` (and `body`, when given).

| Parameter | Default | Meaning |
| --- | --- | --- |
| `clients` | 8 | Concurrent clients. |
| `requests_each` | 10 | Requests per client. |
| `path` | `"/"` | Request target; `{client}` is substituted. |
| `headers` | `{}` | Request headers. |
| `keep_alive` | `false` | One persistent connection per client instead of one per request. |
| `status` | 200 | Expected status. |
| `body` | none | Expected exact body. |

### `http.load` and `tcp.load`

Load generators: `clients` connections send requests back to back for the
duration and the probe reports `requests`, `errors`, `rps`, `p50_ms`,
`p95_ms`, `p99_ms`, `max_ms` and `mean_ms`. In a check file the probe passes
when at least one request succeeded and `errors <= max_errors`; thresholds
belong in [`bench.toml`](#benchmarks-benchtoml).

`http.load`: `clients` (32), `duration_s` or `duration_ms` (10 s),
`warmup_ms` (0, not measured), `path` (`"/"`), `method` (`"GET"`), `headers`,
`body`, `keep_alive` (`true`), `status` (200; other statuses are errors),
`max_errors` (0).

`tcp.load`: `clients` (16), `duration_s` or `duration_ms`, `warmup_ms`,
`setup` (an exchange run once per connection), `send` (text), `expect` (the
exact reply), `max_errors` (0).

### `tcp.concurrent`

Opens `clients` connections first, then every client runs `exchange`
(`repeat` times) at the same time. With `hold` (the default) each client keeps
its connection open until every client is done, so a server that handles one
connection at a time fails.

An exchange is a list of operations: `{ send = "…" }`, `{ send_hex = "…" }`,
`{ expect = "…" }` (exact bytes), `{ expect_hex = "…" }`,
`{ expect_line = "…" }` (one line, line ending stripped) and
`{ sleep_ms = 10 }`. `{client}` is substituted.

| Parameter | Default | Meaning |
| --- | --- | --- |
| `clients` | 10 | Concurrent connections. |
| `exchange` | required | Operations per round. |
| `repeat` | 1 | Rounds per client. |
| `hold` | `true` | Keep connections open until every client is done. |

```toml
[server]
args = ["--port", "{port}"]

[[case]]
id = "many-clients-at-once"
explains = "Thirty-two clients connected at the same time all get answers."
probe = { name = "tcp.concurrent", clients = 32, repeat = 3, exchange = [
  { send = "hello {client}\n" },
  { expect_line = "hello {client}" },
] }

[[case]]
id = "keeps-up-under-load"
probe = { name = "tcp.load", clients = 8, duration_ms = 2000, send = "PING\n", expect = "PONG\n" }

[[case]]
id = "concurrent-http"
probe = { name = "http.concurrent_get", clients = 16, requests_each = 5, path = "/a.txt", keep_alive = true, status = 200 }

[[case]]
id = "http-under-load"
probe = { name = "http.load", clients = 8, duration_ms = 1500, path = "/a.txt", max_errors = 0 }
```

### `memcached.text`

A client for the memcached text protocol. It frames requests and parses
`VALUE … END` blocks by byte count, which line steps cannot do for values
with line breaks. `ops` is a script; every op except `sleep_ms` takes an
optional `conn` (default `"main"`, opened on first use).

| `cmd` | Fields | Default `expect` |
| --- | --- | --- |
| `set`, `add`, `replace`, `append`, `prepend` | `key`, `value`, `flags` (0), `exptime` (0), `noreply` | `"STORED"` |
| `get`, `gets` | `key` or `keys`, `expect` (key → value; requested keys not listed must miss), `flags` (key → flags) | all miss |
| `delete` | `key`, `noreply` | `"DELETED"` |
| `incr`, `decr` | `key`, `by`, `expect` (required: the new value or `"NOT_FOUND"`) | |
| `touch` | `key`, `exptime` | `"TOUCHED"` |
| `flush_all` | `delay` | `"OK"` |
| `raw` | `send` (verbatim, include `\r\n`), `expect` (one line) or `expect_lines` | |
| `sleep_ms` | `ms` | |

```toml
[server]
args = ["--port", "{port}"]

[[case]]
id = "store-and-fetch"
probe = { name = "memcached.text", ops = [
  { cmd = "set", key = "greeting", value = "hello\r\nworld", flags = 7 },
  { cmd = "get", key = "greeting", expect = { greeting = "hello\r\nworld" }, flags = { greeting = 7 } },
  { cmd = "add", key = "greeting", value = "x", expect = "NOT_STORED" },
  { cmd = "get", keys = ["greeting", "missing"], expect = { greeting = "hello\r\nworld" }, conn = "second" },
  { cmd = "delete", key = "greeting" },
  { cmd = "get", key = "greeting" },
  { cmd = "raw", send = "bogus\r\n", expect = "ERROR" },
] }
```

### `ratelimit.burst`

Fires `requests` requests (`concurrency` at a time) and checks that the
limiter allows `allowed` (± `tolerance`) with `allowed_status` and rejects the
rest with `rejected_status`, all within `window_ms`.

| Parameter | Default | Meaning |
| --- | --- | --- |
| `requests` | required | Requests in the burst. |
| `allowed` | required | How many should be allowed. |
| `tolerance` | 0 | Accept `allowed ± tolerance`. |
| `path`, `method`, `headers` | `"/"`, `"GET"`, `{}` | The request (headers carry a key the limiter may key on). |
| `concurrency` | 1 | Parallel connections firing the burst. |
| `allowed_status`, `rejected_status` | 200, 429 | |
| `window_ms` | 1000 | The burst must finish within this time. |
| `upstream` | none | A fixture upstream that must receive exactly the allowed requests. |
| `retry_after` | `false` | Rejections must carry a `Retry-After` header. |
| `refill` | none | `{ wait_ms, requests, allowed_min }`: after waiting, at least `allowed_min` of `requests` more must be allowed. |

```toml
[upstream.backend]
service = "echo_http"

[server]
args = ["--port", "{port}", "--upstream", "{upstream.backend}", "--limit", "5", "--window-ms", "1000"]

[[case]]
id = "burst-is-limited"
explains = "Of ten quick requests, five reach the upstream and five get 429."
guide = "guide.md#milestone-1-fixed-window"
probe = { name = "ratelimit.burst", requests = 10, allowed = 5, upstream = "backend", retry_after = true, refill = { wait_ms = 1100, requests = 5, allowed_min = 5 } }
```

## Time limits

| Limit | Default |
| --- | --- |
| CLI case (`timeout_ms`) | 5000 ms |
| Steps case (`timeout_ms`, counted once the server listens) | 10000 ms |
| Probe case | the longer of 10000 ms and the probe's duration + 5000 ms; an explicit `timeout_ms` must be longer than the probe's duration |
| Server start (`ready_timeout_ms`) | 5000 ms |
| `expect_closed` | 1000 ms |

When a limit passes the program (and every process it started) is killed and
the case fails with a message that gives the limit.

```toml
[[case]]
id = "finishes-quickly"
args = ["big-input.txt"]
files = [{ from = "inputs/big.txt", to = "big-input.txt" }]
timeout_ms = 2000
expect.exit = 0
```

## Benchmarks (`bench.toml`)

`handforge bench` runs the workloads in the challenge's `bench` file. A bench
file has an optional `[server]` block and `[upstream.*]` services, like a
check file, and `[[workload]]` tables:

| Field | Meaning |
| --- | --- |
| `id` | Required, unique. |
| `milestone` | The performance milestone this workload gates. |
| `explains` | What the workload measures. |
| `probe` | `http.load` or `tcp.load`. |
| `threshold` | Required: `rps` (minimum throughput), `p50_ms`, `p95_ms`, `p99_ms`, `max_ms` (maximum latencies). |
| `files`, `env`, `server`, `timeout_ms` | As in cases. |
| anything else | A parameter of the probe (`clients`, `duration_s`, `path`, …). |

```toml
# bench.toml
[server]
args = ["--port", "{port}", "--root", "{fixtures}/www"]

[[workload]]
id = "small-files"
milestone = "m5"
explains = "Many clients fetching a small file over keep-alive connections."
probe = "http.load"
clients = 32
duration_s = 10
warmup_ms = 1000
path = "/small.txt"
threshold = { rps = 20000, p99_ms = 20 }

[[workload]]
id = "line-protocol"
probe = "tcp.load"
clients = 16
duration_s = 5
send = "PING\n"
expect = "PONG\n"
threshold = { rps = 50000, p50_ms = 1, p99_ms = 10 }
```

### `bench.scale`

Thresholds are written for a reference machine. The `bench.scale` setting
(default `1.0`, any positive number) adapts them to the learner's machine:

- throughput minimums are multiplied by the scale:
  effective `rps` = declared `rps` × scale;
- latency maximums are divided by the scale:
  effective `p99_ms` = declared `p99_ms` ÷ scale.

So on a machine half as fast, `bench.scale = 0.5` turns `rps = 50000` into
25,000 requests per second and `p99_ms = 20` into 40 ms. Error limits
(`max_errors`) are not scaled. The report states the scale and shows, for
each threshold, the measured value, the effective requirement and how it was
derived (`required ≥ 25000 (50000 × 0.5)`). A performance milestone passes
only when every workload tied to it meets its thresholds.

## What a failure report shows

For every failed case the report shows the case id, the `explains` sentence,
the input (command line, stdin, files, environment, the steps or the probe),
the step that failed and the request that was sent, the expected and actual
values with a diff truncated for large outputs, the end of the program's
stderr, and the `guide` section to reread. It never shows solution code.
`--json` prints the same information as JSON, with `status` set to `pass` or
`fail` for every case.
