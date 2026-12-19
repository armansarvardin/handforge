# Build your own jq: JSON parser, printer and query engine

## At a glance

You build `jq-lite`, a command-line JSON processor in the spirit of [jq](https://jqlang.github.io/jq/). It reads a stream of JSON values from stdin, reports malformed input at the exact line and column, pretty-prints what it reads, and runs a small query language of paths, pipes, comparisons and `select` over every value. It is the first and gentlest week of the track, so it is also the week to settle your Rust testing habits: unit tests for the parser, and `handforge check` for the program as a whole.

- **Difficulty:** 1 of 5
- **Hours:** about 8 for the core milestones, about 4 more for the stretch milestones
- **Prerequisites:** none. You need to be comfortable with Rust enums, `match`, `Result` and `Vec`.

## The story

JSON is how most services talk to each other. Every API response, Kubernetes manifest, cloud audit log and package lock file is JSON, and engineers spend a surprising part of their day pulling one field out of a 2 MB response. `jq` became the standard tool for this: `curl … | jq '.items[] | select(.status == "failed") | .id'` is the kind of one-liner people write during an incident.

A tool like this lives or dies by two things. First, it must be strict and precise about its input. When a 40,000-line config file has a trailing comma on line 31,877, "invalid JSON" is useless and "line 31877, column 14" saves the afternoon. Second, its query language must be small and composable: a few ideas (paths, pipes, generators that produce zero or more results) that combine into everything else.

Behind both sits one of the oldest techniques in computing: a lexer that turns characters into tokens, and a recursive-descent parser that turns tokens into a tree, one function per grammar rule. You will write two of them this week, one for JSON and one for the filter language, and they will share more code than you expect.

## What you will build

A single binary, `jq-lite`, that runs as `jq-lite [options] [filter]` with JSON on stdin and results on stdout:

- a **UTF-8 reader** that decodes the input bytes itself and always knows the current line and column;
- a **JSON parser** that reads one value at a time from a stream of values, and rejects anything RFC 8259 does not allow, at an exact position;
- a **printer** with jq's pretty layout and a compact mode;
- a **filter lexer and parser** for paths (`.a.b[0]`, `.[]`), pipes, commas, literals, comparisons, `and`/`or`, `select`, `length`, `keys` and array construction;
- an **evaluator** in which every filter maps one input to zero or more outputs.

![Architecture: the filter argument goes through a lexer and parser to an AST; stdin bytes go through a UTF-8 reader and a JSON parser to values; the evaluator applies the AST to each value and the printer writes results to stdout. Parse errors exit 2, syntax errors exit 3 and runtime errors exit 5, each with a message on stderr.](diagrams/architecture.svg)

The stretch milestones add object construction, arithmetic, `//` and `map`, and the output options `-r`, `-S`, `-n`, `--tab` and `--indent`.

## Topics covered

- **Lexing and tokenizing** (`parsing/lexing`): the filter language is lexed into tokens such as `.name`, `==`, `//` and string literals, and JSON numbers and literals are token-level grammars of their own.
- **Recursive-descent parsing** (`parsing/recursive-descent`): JSON's grammar maps one-to-one onto mutually recursive functions, and the filter language adds operator precedence on top.
- **Error positions and reporting** (`parsing/error-reporting`): every parse and syntax error names the exact line and column of the offending character, and the exit status says which kind of error it was.
- **UTF-8 decoding** (`text/utf-8`): you decode the input bytes, reject invalid and overlong sequences, combine `\u` surrogate pairs, and count columns in characters rather than bytes.

## In production

- **jq** is the reference point for this whole week: a C program with a JSON parser, a pretty printer and a lazy, generator-based filter language. Its manual describes the language you implement a subset of. [jq manual](https://jqlang.github.io/jq/manual/)
- **serde_json**, the JSON library behind most of the Rust ecosystem, reports every syntax error with a line and a column, exactly as you will. [serde_json::Error](https://docs.rs/serde_json/latest/serde_json/struct.Error.html)
- **kubectl** has its own small path language for pulling fields out of API objects (`kubectl get pods -o jsonpath='{.items[*].metadata.name}'`). [kubectl JSONPath support](https://kubernetes.io/docs/reference/kubectl/jsonpath/)
- **The AWS CLI** filters every response client-side with JMESPath through its `--query` option, another path-and-filter language over JSON. [Filtering AWS CLI output](https://docs.aws.amazon.com/cli/latest/userguide/cli-usage-filter.html)
- **jaq** and **gojq** are reimplementations of jq in Rust and Go. Their READMEs list where they deliberately differ from jq, which is a good lesson in how much a language's corner cases matter. [jaq](https://github.com/01mf02/jaq), [gojq](https://github.com/itchyny/gojq)

## Requirements

**Command line**

1. The program runs as `jq-lite [options] [filter]`. Options come before the filter. Without a filter it behaves as if given `.`.
2. Core options: `-c` (compact output). An unknown option is a usage error: a message on stderr and exit status 2.
3. Exit status: 0 on success; 2 for a usage error or malformed input; 3 for a filter that does not parse (nothing is read or printed); 5 when at least one input raised a runtime error. (Real jq 1.7 returns the status of the *last* input only, so `1 {"a": 2}` with `.a` exits 0 there. Here it exits 5.)

**Reading JSON (milestones 1 and 2)**

4. Stdin is a stream of zero or more JSON values ([RFC 8259](https://www.rfc-editor.org/rfc/rfc8259)) with optional whitespace (space, tab, line feed, carriage return) between and around them. Empty input, or input of only whitespace, prints nothing and exits 0.
5. Whitespace between two values is only needed when the boundary would otherwise be ambiguous: `[1][2]` and `"a""b"` are two values each. A number or a literal (`true`, `false`, `null`) must be followed by whitespace, one of `[ ] { } , : "`, or the end of the input.
6. The input must be valid UTF-8: no invalid bytes, truncated sequences, overlong encodings or encoded surrogates (U+D800 to U+DFFF).
7. Strings may not contain raw control characters (U+0000 to U+001F). The escapes are `\" \\ \/ \b \f \n \r \t` and `\uXXXX` (hex digits in either case). A `\u` high surrogate (D800–DBFF) must be followed directly by a `\u` low surrogate (DC00–DFFF), and the pair is one character. Any unpaired surrogate escape is an error.
8. Numbers follow JSON's grammar: an optional `-`, then `0` or a digit 1–9 followed by digits, then optionally `.` and at least one digit, then optionally `e` or `E`, an optional sign and at least one digit. Store them as 64-bit floats.
9. Object members keep their input order. If a key repeats, the last value wins and the key keeps the position of its first occurrence.
10. Each value is processed and its results printed before the next value is read, so values before a parse error are printed.

**Errors in the input (milestone 2)**

11. Malformed input prints exactly one line to stderr, `jq-lite: parse error: <description> at line <L>, column <C>`, and the program exits with status 2. The description is yours to word; the position is not.
12. The position is that of the first character that cannot continue a valid JSON text at that point: the `}` in `{"a": 1,}`, the `2` in `[1 2]`, the `1` in `01`, the raw tab in a string, the `x` in `"\x"`, the `G` in `"\u12G4"`. For an unpaired surrogate it is the backslash of the unpaired escape (the high one, when a high surrogate is followed by something other than a low one). For invalid UTF-8 it is the first byte of the invalid sequence. When the input ends early, it is the position just past the last character.
13. Lines and columns count from 1. A line feed ends a line; the line feed itself is the last character of its line. Columns count characters (Unicode code points), not bytes, so `é` and `😀` are one column each and a tab is one column.

**Printing (milestone 1)**

14. Each result is printed followed by a newline. Pretty output (the default) puts each array element and object member on its own line, indented by two spaces per level, with `": "` between a key and its value and `,` at the end of every line but the last. Empty arrays and objects print as `[]` and `{}`. `-c` prints with no whitespace at all.
15. Strings are printed with `"` and `\` escaped, `\b \f \n \r \t` for those control characters, `\u00xx` with lower-case hex for the other control characters and U+007F, and every other character as raw UTF-8. `/` is not escaped.
16. Numbers with an integer value print as plain integers (`100`, not `1e2` or `100.0`). Other numbers print in any form that reads back to the same 64-bit float; the checks compare those by value.

**Filters (milestones 3 and 4)**

17. Filters are made of the forms below. Every filter takes one input and produces zero or more outputs; the program runs the filter on each input value and prints every output.

    | Form | Meaning |
    |---|---|
    | `.` | the input itself |
    | `.name`, `."any key"`, `.["any key"]` | the value at that key; `null` if missing |
    | `.[i]` | the element at index i; negative counts from the end; `null` out of range |
    | `.[f]` | index by every output of `f`, which runs on the same input as the path |
    | `.[]` | every element of an array, or every value of an object in input order |
    | `f.name`, `f[i]`, `f[]`, `f."key"` | the same suffixes applied to each output of `f` |
    | `f \| g` | run `g` on every output of `f` |
    | `f, g` | all outputs of `f`, then all outputs of `g` |
    | `( f )` | grouping |
    | `1`, `-2.5`, `"text"`, `true`, `false`, `null` | a literal; string literals use JSON's escapes |
    | `f == g`, `!=`, `<`, `<=`, `>`, `>=` | compare, in jq's total order (requirement 20) |
    | `f and g`, `f or g` | boolean logic on truthiness |
    | `[f]`, `[]` | an array of every output of `f`; the empty array |
    | `not`, `length`, `keys`, `empty`, `select(f)` | builtins (requirement 21) |

18. Precedence, lowest first: `|`, then `,`, then `or`, then `and`, then the comparisons, then suffixes. `|` is right-associative, `,`, `or` and `and` are left-associative, and comparisons do not chain (`1 < 2 < 3` is a syntax error). Names are `[A-Za-z_][A-Za-z0-9_]*`, and `.name` has no space after the dot. Whitespace between tokens is ignored.
19. Indexing: `null` indexed by a key or a number gives `null`. Indexing any other value with the wrong kind of key is a runtime error (`Cannot index number with string "foo"`, `Cannot index object with number`), and so is `.[]` on anything but an array or an object (`Cannot iterate over null`, `Cannot iterate over string ("abc")`). The checks match only the start of these messages.
20. Comparison: values of different types order as `null < false < true <` numbers `<` strings `<` arrays `<` objects. Numbers compare numerically, strings by code point, arrays element by element (a prefix sorts first), and objects first by their sorted lists of keys, then by their values in sorted key order. `==` is equality in this order, so `1 == 1.0` and key order doesn't matter.
21. Only `false` and `null` are falsy. `and` and `or` output booleans and don't evaluate their right side when the left side decides. `not` negates its input's truthiness. `select(f)` outputs its input once for every truthy output of `f`. `empty` outputs nothing. `length` is 0 for `null`, the absolute value of a number, the number of code points of a string and the size of an array or object; a boolean has no length (`boolean (true) has no length`). `keys` gives an object's keys sorted by code point, or an array's indexes; other values have no keys (`number (5) has no keys`).
22. When the operands of a comparison produce several outputs, the comparison runs once per pair, with the right operand in the outer loop: `[(1,2) == (1,2)]` is `[true,false,false,true]`. `and` and `or` loop over the left operand in the outer loop and evaluate the right operand only for left outputs that don't decide the result.
23. A name that is not a builtin with that number of arguments is a syntax error with exit status 3, worded `<name>/<arity> is not defined` (`foo/0 is not defined`).
24. A filter that does not parse prints one line, `jq-lite: syntax error: <description> at line <L>, column <C>`, and exits with status 3. The position is the first character of the token where parsing failed, the offending character for a lexical error (a character that starts no token, a bad escape), or the position just past the end of the filter when it ends too early. Lines and columns are counted as in requirement 13.
25. A runtime error prints `jq-lite: error: <message>` on stderr and abandons the current input; the program moves on to the next input and exits with status 5 at the end. Whether outputs that the same input produced before the error are printed is up to you; the checks don't depend on it.

## Examples

### Example 1: pretty-printing

```console
$ echo '{"a": [], "b": {}, "c": [{}]}' | jq-lite .
{
  "a": [],
  "b": {},
  "c": [
    {}
  ]
}
$ echo '{"z": 1, "a": 2, "m": 3}' | jq-lite -c .
{"z":1,"a":2,"m":3}
```

### Example 2: an exact error position

The third line of the input is ` "b" 2}`: the `2` in column 6 is where a `:` should be. The first value was complete, so it is printed first.

```console
$ printf '[1, 2]\n{"a": 1,\n "b" 2}\n' | jq-lite .
[
  1,
  2
]
jq-lite: parse error: expected `:` at line 3, column 6
$ echo $?
2
```

Your description may be worded differently; the `at line 3, column 6` part must match exactly.

### Example 3: paths and pipes

```console
$ echo '{"user": {"name": "Ada", "langs": ["rust", "ocaml", "c"]}}' | jq-lite '.user.langs[]'
"rust"
"ocaml"
"c"
$ echo '{"a": {"x": 1}, "b": {"x": 2}}' | jq-lite '.a, .b | .x'
1
2
```

### Example 4: select and collect

```console
$ echo '[{"name": "ada", "age": 36}, {"name": "alan", "age": 41}, {"name": "grace", "age": 28}]' \
    | jq-lite -c '[.[] | select(.age < 40) | .name]'
["ada","grace"]
```

### Example 5: a runtime error does not stop the stream

```console
$ echo '1 {"a": 2}' | jq-lite .a
jq-lite: error: Cannot index number with string "a"
2
$ echo $?
5
```

## Milestones

1. **Parse and pretty-print JSON** (core): read a stream of JSON values from stdin and print each one, pretty or compact, with correct string escapes and UTF-8.
2. **Report malformed input precisely** (core): reject every kind of malformed input at its exact line and column, with exit status 2.
3. **Paths and pipes** (core): parse filters and evaluate paths, iteration, `|`, `,` and literals, with runtime errors (exit 5) and positioned syntax errors (exit 3).
4. **Compare and select** (core): comparisons in jq's total order, `and`/`or`/`not`, `select`, `length`, `keys`, `empty` and array construction.
5. **Build new values** (stretch): object construction, arithmetic, `//` and `map`.
6. **Output options** (stretch): `-r`, `-S`, `-n`, `--tab`, `--indent n` and combined short flags.

## Constraints

- **Rust, standard library only.** The point of the week is to write the lexer, the parsers and the printer yourself; `serde_json`, `nom` or a jq crate would do the interesting part for you. The standard library's `str::from_utf8` is allowed, but writing the UTF-8 decoder yourself is a better use of the hour.
- Input comes only from stdin; jq-lite reads no files. Reading the whole of stdin before parsing is fine.
- Each check case must finish within 5 seconds. The inputs are small; there are no performance requirements in the core.
- Out of scope: jq's variables (`$x`), function definitions, `reduce`, `..`, string interpolation, `@` formats, assignment operators, `?`, and reading files named on the command line.

## Stretch goals

- **Milestone 5: Build new values.** `{key: f, "quoted": g, name}` (a bare `name` is short for `name: .name`; values stop at `,` and `}`, so use parentheses for more), producing one object per combination of value outputs with the first key varying slowest. `+` adds numbers, joins strings and arrays, merges objects (right side wins) and treats `null` as its identity. `-` subtracts numbers and removes elements from arrays; `*` and `/` work on numbers only, and dividing by zero is an error. Real jq also defines `*` and `/` for some non-numbers; you don't need to. `a // b` outputs the truthy outputs of `a`, or the outputs of `b` if there are none. `map(f)` is `[.[] | f]`. The new precedence, lowest first, is `|`, `,`, `//` (right-associative), `or`, `and`, comparisons, `+ -`, `* /`, suffixes. As with comparisons, arithmetic over several outputs runs the right operand in the outer loop. Type errors read `object ({}) and number (1) cannot be subtracted`.
- **Milestone 6: Output options.** `-r` prints top-level string results without quotes or escapes. `-S` sorts the keys of every object at every depth. `-n` runs the filter once on `null` and doesn't read stdin. `--tab` indents with tabs, and `--indent n` with n spaces (0 to 7; 0 prints like `-c`). Short flags combine (`-rc`).
- Not checked: a nesting-depth limit, so that `[[[[…]]]]` a million levels deep gives an error instead of a stack overflow (jq 1.7 refuses input nested more than 256 levels deep); `.foo?` to suppress errors; streaming evaluation that prints each output as soon as it exists.

## Interview angle

### System design

- A log pipeline ships 5 TB of newline-delimited JSON a day and a team wants `jq`-style filters on it. Where does parsing cost go, and what changes if you only need two fields from each record?
- How would you design error reporting for a config-file parser used by thousands of engineers? What position information do you keep, and what does it cost?
- Your service accepts JSON from untrusted clients. Which inputs would you worry about (deep nesting, huge numbers, duplicate keys, invalid UTF-8), and where would you enforce limits?

### Algorithms and trade-offs

- Why does a recursive-descent parser for JSON need only one character of lookahead? Which JSON token needs the most care?
- Compare an evaluator that returns a `Vec` of outputs with one that yields outputs lazily. When does the difference matter, and which jq programs depend on laziness?
- How do you handle operator precedence in a hand-written parser: one function per level, or precedence climbing (Pratt parsing)? What does each cost when you add a new operator?
- What is a UTF-16 surrogate pair, why does JSON need them at all, and what should a parser do with an unpaired one?

## Further reading

- [RFC 8259: The JavaScript Object Notation (JSON) Data Interchange Format](https://www.rfc-editor.org/rfc/rfc8259), short and worth reading in full.
- [RFC 3629: UTF-8](https://www.rfc-editor.org/rfc/rfc3629), section 4 in particular for the valid byte sequences.
- Nicolas Seriot, [Parsing JSON is a Minefield](https://seriot.ch/projects/parsing_json.html), and its test suite [JSONTestSuite](https://github.com/nst/JSONTestSuite).
- Robert Nystrom, [Crafting Interpreters](https://craftinginterpreters.com/), chapters 4 (scanning) to 6 (parsing expressions).
- Aleksey Kladov, [Simple but Powerful Pratt Parsing](https://matklad.github.io/2020/04/13/simple-but-powerful-pratt-parsing.html).
- Daniel Lemire and Geoff Langdale, [Parsing Gigabytes of JSON per Second](https://arxiv.org/abs/1902.08318), for where a JSON parser goes after this week.
