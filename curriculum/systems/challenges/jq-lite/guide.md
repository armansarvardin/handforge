# Guide

This guide walks through the week one milestone at a time. Each section explains the ideas, sketches the data you will need, suggests an order of work, and lists the mistakes people usually make. It never gives you the code: the design decisions are part of the exercise.

Two habits will pay off all week:

- **Unit-test the parser directly.** `cargo test` with small `#[test]` functions that feed a byte string to your JSON parser and assert on the value or the error position is much faster to iterate on than the whole program. Write one test per grammar rule and one per error case in the brief.
- **Run the checks often.** `handforge check --milestone m1` runs the acceptance checks for one milestone; a failing case shows its input, the expected and actual output, and the guide section to reread.

## Milestone 1: Parse and pretty-print JSON

### Concepts

**A grammar, and a parser that mirrors it.** JSON's grammar fits on one page of RFC 8259. A *value* is an object, an array, a string, a number or one of three literals; objects and arrays contain values again. A recursive-descent parser has one function per rule: the function for *value* looks at the next character and decides which rule applies, and the functions for *array* and *object* call the one for *value* for each element. The call stack holds the nesting for you.

**One character of lookahead.** In JSON, the first character of a value always tells you which kind it is: `{`, `[`, `"`, `-` or a digit, `t`, `f`, `n`. So the parser only ever needs to *peek* at the next character before deciding, and *consume* it once it has decided. A reader with exactly those two operations is the foundation of both parsers you write this week.

**Bytes, characters and UTF-8.** Stdin is bytes. JSON text is Unicode, encoded as UTF-8: one byte for ASCII, two to four bytes for everything else, with the lead byte telling you the length and every following byte of the form `10xxxxxx`. If your reader decodes characters itself, it knows exactly where every character starts, which milestone 2 needs. Read RFC 3629 section 4 before you start: not every byte sequence that looks right is valid.

**Escapes and surrogate pairs.** Inside strings, JSON has short escapes (`\n`, `\"` …) and `\uXXXX`, which names a UTF-16 code unit. Characters above U+FFFF, such as emoji, need two of them: a high surrogate (D800–DBFF) then a low surrogate (DC00–DFFF), which combine into one code point. The arithmetic is in RFC 8259 section 7 and on Wikipedia's UTF-16 page.

**A stream of values.** jq's input is not one document but any number of values in a row. The parser's interface should therefore be "give me the next value, or tell me there are none left", and the main loop asks for values until the input runs out.

**Printing is a tree walk too.** The pretty printer visits the same structure the parser built: scalars print directly, containers print their children one level deeper. Indentation is a function of depth.

### Design sketch

![JSON grammar: a value is an object (braces around comma-separated members, each a string key, a colon and a value), an array (brackets around comma-separated values), a string, a number or a literal; the first character decides which.](diagrams/json-grammar.svg)

Things to decide before writing code:

- **The value type.** An enum with one variant per JSON type. Objects must remember insertion order, so a `Vec` of key–value pairs works; a `HashMap` does not. Numbers are `f64`.
- **The reader.** It owns the input bytes and a current offset, and offers "peek the next character" and "consume it". From milestone 2 on, it also tracks the line and column. Keep it separate from the JSON grammar: the filter lexer in milestone 3 can reuse it.
- **The parser.** One method per grammar rule, each starting at the first character of its rule and leaving the reader just past the end of it.
- **The printer.** A function from a value and a layout (compact, or indented by n spaces) to text.

Invariants worth writing down: after parsing a value, nothing beyond it has been consumed except whitespace you chose to skip; numbers are stored by value, not as text; an object never holds the same key twice.

### Step by step

1. Set up the binary so that `jq-lite .` and `jq-lite -c .` parse their arguments, read all of stdin into a byte buffer, and exit 0. Decide how you reject unknown options (exit 2).
2. Write the reader: decode one UTF-8 character at the current offset, peek and consume. For now you may treat invalid UTF-8 as a generic error; milestone 2 makes it precise.
3. Parse the literals and numbers. Follow the number grammar from the brief exactly; once you know where a number token ends, Rust's `str::parse::<f64>` can turn the text into a value.
4. Parse strings, with all the escapes, including surrogate pairs.
5. Parse arrays and objects. Handle the empty container first, then "value, then either `,` and another value or the closing bracket". Decide what happens with duplicate keys.
6. Wrap it in "next value from the stream", skipping whitespace before each value and returning "no more values" at the end.
7. Write the printer, compact first (it has no layout decisions), then pretty. Get string escaping right: which characters must be escaped on output, and which must not be.
8. Run the checks, then add unit tests for each case that failed before you fixed it.

### Pitfalls

- **Escaping `/` on output.** JSON allows `\/` on input, but jq prints a plain `/`.
- **Upper-case hex.** Input escapes may use either case; output must use lower-case (`\u001f`).
- **`1.0` printed as `1.0`, or `1e2` printed as `1e2`.** Values with an integer value print as integers. But don't print every number through an integer: `-12.5` must survive.
- **Assuming a trailing newline.** Inputs often end without one, and `[1][2]` has no whitespace at all.
- **Sorting keys.** Object members keep their input order unless `-S` is given (milestone 6).
- **Empty containers.** The pretty layout of `[]` and `{}` is a special case: no line break inside.
- **Forgetting to flush.** If you wrap stdout in a `BufWriter` and leave with `std::process::exit`, buffered output is lost. Flush first, or return an `ExitCode` from `main`.

### Verify

Run `handforge check --milestone m1`. Passing means your program round-trips nested values, both layouts, every escape, surrogate pairs and raw UTF-8, numbers by value, duplicate keys and key order, empty input, and rejects unknown options with status 2.

## Milestone 2: Report malformed input precisely

### Concepts

**Where an error is.** A parser detects an error at the first character that cannot continue a valid text: in `{"a": 1,}`, everything up to and including the comma could still become valid JSON, and the `}` cannot. That character's position is the most useful thing to report, and the brief requires it exactly. If the input ends while a value is still open, the error is "at the end": the position just past the last character.

**Line and column.** Keep them as you consume characters, not by recounting from the start when an error happens. A line feed ends the current line; the next character is column 1 of the next line. Columns count characters, so a reader that decodes UTF-8 itself gets this right for free, and one that counts bytes does not.

**Delimiters.** In a stream, `1 2` is two values, but `12` is one and `01` is an error. A number or literal therefore has to be followed by something that can legally come next: whitespace, punctuation, a quote, or the end.

**Strict UTF-8.** A valid UTF-8 sequence has the right number of continuation bytes, uses the shortest possible encoding (no *overlong* forms such as `C0 AF` for `/`), and never encodes a surrogate code point (ED A0 80 would be U+D800). Each lead byte restricts the range of the byte after it; RFC 3629 section 4 has the table.

**Exit codes are part of the interface.** Scripts branch on them. `2` for malformed input lets a caller tell "your JSON is broken" apart from "your filter failed on this data" (5).

Figure: how the reader's position advances, and where three different errors in the same input are reported.

```text
input bytes   [  "  c  a  f  C3 A9  "  :     t  r  u  }
characters    [  "  c  a  f  é      "  :  ␠  t  r  u  }
column        1  2  3  4  5  6      7  8  9  10 11 12 13
                                                      ^
                          `tru` cannot continue with `}`: line 1, column 13

line 1:  [ 1 ,  2 ] ⏎          ⏎ is column 7 of line 1
line 2:  { " a " :  1 , ⏎
line 3:  ␠ " b " ␠ 2 }         the 2 is line 3, column 6
              (a `:` was required here)

input "abc" without a newline:  "  a  b  c  <end>
                                1  2  3  4  5      unterminated: column 5
```

### Design sketch

- **A position type** (line, column) and **an error type** that carries a message and a position, with a `Display` that ends in `at line L, column C`. You will reuse both in milestone 3.
- **The reader owns the position.** Every successful "consume" advances it; "peek" never does. An error constructed *before* consuming the offending character therefore carries the right position automatically.
- **UTF-8 errors come from the reader**, at the offset of the lead byte, because only the reader sees bytes.
- **Surrogate errors need a remembered position**: by the time you know a high surrogate has no partner, the reader has moved past it. Note where its backslash was before you start the escape.

### Step by step

1. Add the line and column to the reader and make every consume advance them. Write a unit test that consumes a multi-line, multi-byte string and checks the final position.
2. Go through every place your parser can fail and make it fail *before* consuming the character it rejects. Each error should use the reader's current position, so the rule from the brief falls out of the structure.
3. Make the UTF-8 decoder strict: check continuation bytes, overlong forms and encoded surrogates, per lead byte.
4. Add the delimiter rule after numbers and literals.
5. Handle the surrogate rules: a high surrogate must be followed directly by `\u` and a low surrogate; a low surrogate alone is an error; both are reported at the remembered backslash.
6. Print the error line exactly as specified, after the outputs of earlier values, and exit with 2.
7. Turn every example position in the brief into a unit test.

### Pitfalls

- **Off-by-one at the end.** The end-of-input position is *one past* the last character: column 5 for `"abc`, and line 2, column 1 when the input ends with a newline.
- **Counting the newline on the wrong line.** A raw line feed inside a string is reported on the line it ends, not the next one.
- **Reporting the start of the token.** `[01]` fails at the `1`, not at the `0`; `[tru]` fails at the `]`.
- **Byte columns.** `{"café": tru}` fails at column 13, not 14.
- **`std::process::exit` without flushing** loses the values that were printed before the error.
- **Validating UTF-8 for the whole input up front** reports the error before earlier values are printed. Decode lazily, or remember where the bad byte was and fail only when the parser reaches it.

### Verify

Run `handforge check --milestone m2`. Passing means every malformed input in the suite fails with status 2 and one stderr line whose line and column are exact, and values before the error are still printed.

## Milestone 3: Paths and pipes

### Concepts

**A second language, the same tools.** The filter is a small programming language with its own tokens (`.name`, `|`, `,`, `[`, string literals …) and its own grammar. The lexer reads characters and produces tokens, each with the position where it starts; the parser reads tokens and builds a tree. The string and number literals in filters use JSON's own syntax, so your reader can do that work again.

**Generators.** The central idea of jq: a filter maps *one* input to *zero or more* outputs. `.a` has one output, `.[]` has as many outputs as there are elements, `empty` (milestone 4) has none. Composition follows from that: `f | g` runs `g` on each output of `f` and concatenates the results; `f, g` concatenates the outputs of both on the same input. Once you think of every filter this way, the evaluator is a short recursive function over the tree.

**Precedence.** `.a, .b | .x` means `(.a, .b) | .x`: `|` binds loosest, then `,`. In a hand-written parser, each precedence level is one function that calls the next tighter level for its operands. Suffixes (`.name`, `[i]`, `[]`) bind tightest and apply to whatever term they follow.

**Null-tolerant indexing.** jq is lenient about absence (`.missing` is `null`, and `null | .a` is `null`) and strict about types (`5 | .a` is an error). Keep those two cases apart.

**Errors at two different times.** A syntax error is found before any input is read (exit 3). A runtime error happens while one input is being processed (exit 5); it abandons that input but not the stream.

Figure: the tree for `.a, .b | .x` and how outputs flow through it on the input `{"a": {"x": 1}, "b": {"x": 2}}`.

```text
                pipe
               /    \
          comma      index "x"
         /     \        (runs once per output of the left side)
   index "a"  index "b"
       |          |
   {"x": 1}   {"x": 2}     outputs of the comma, in order
       \         /
        .x on each  ──►  1, 2
```

### Design sketch

- **Tokens** carry a kind (with the name, string or number where relevant) and a start position. Decide whether `.name` is one token or a `.` followed by a name; the brief requires no space after the dot, which makes it one token naturally.
- **The tree** has a variant per form in the brief's table: identity, literal, index (a target and a key filter), iterate, pipe, comma. Grouping needs no variant of its own.
- **The evaluator** takes a tree and one input and returns that input's outputs, or a runtime error message. Returning a `Vec` is the simplest choice; a callback or an iterator is the jq-like one. Both pass the checks.
- **Errors.** Syntax errors reuse the positioned error type from milestone 2. Runtime errors are just messages.

### Step by step

1. Write the lexer over the filter string, reusing your reader for positions, strings and numbers. Decide how a lexical error (a character that starts no token) is reported, keeping in mind that the parser should report whichever error comes first in the text.
2. Write the parser, one function per precedence level: pipe, comma, then terms with their suffixes. Make it fail on leftover tokens: `.foo bar` is not a filter.
3. Make `.[ … ]` take any filter, so that `.[0, 2]` and `.[-1]` work. A leading `-` on a number literal is enough for negative indexes.
4. Write the evaluator, one case at a time: identity and literals, indexing with all the `null` rules, iteration, pipe, comma.
5. Wire up the runtime-error path: print the message, remember that an error happened, move on to the next input, and exit 5 at the end.
6. Wire up the syntax-error path: print the positioned message and exit 3 before reading stdin.

### Pitfalls

- **Precedence upside down.** If `.a, .b | .x` prints `{"x":1}` and then `2`, the comma is binding looser than the pipe.
- **Evaluating the index on the wrong input.** In `.a[.i]` the key filter `.i` runs on the same input as `.a`, not on the result of `.a`.
- **`.[]` on `null`.** Indexing `null` gives `null`, but iterating it is an error.
- **Negative indexes past the start.** `.[-10]` on a three-element array is `null`, not a panic.
- **Stopping the stream on the first runtime error.** Only that input is abandoned.
- **Syntax error positions at the end.** A filter that stops too early, like `.a |`, is reported just past its last character, the same rule as JSON.

### Verify

Run `handforge check --milestone m3`. Passing means paths, iteration, pipes, commas, grouping and literals evaluate like jq; type errors exit 5 with jq's messages and don't stop the stream; and broken filters exit 3 with the exact position.

## Milestone 4: Compare and select

### Concepts

**A total order over all values.** jq can compare any two values, not just two numbers: types are ranked (`null < false < true <` numbers `<` strings `<` arrays `<` objects), and values of the same type compare by the rules in requirement 20. With one ordering function, all six comparison operators and `==` follow. Equality is "neither is less than the other", which is why `1 == 1.0` and key order in objects doesn't matter.

**Truthiness.** Conditions are not booleans: only `false` and `null` are falsy. `0`, `""` and `[]` are true.

**Short circuit.** `and` and `or` evaluate their right side only when the left side doesn't decide the result, which matters as soon as the right side could fail.

**Generators meet operators.** When operands produce several outputs, a binary operator runs once per combination. The order is part of jq's semantics: comparisons (and arithmetic in milestone 5) loop over the right operand on the outside; `and`/`or` loop over the left operand on the outside, because they may skip the right one.

**Builtins and arity.** jq identifies a function by name *and* number of arguments: `select/1` exists, `select/0` does not. Resolving names when you parse means a typo fails fast, with exit 3.

**Collecting.** `[f]` turns a generator back into one value: an array of every output of `f`. It is the bridge between "many outputs" and "one value".

Figure: the precedence ladder after this milestone, loosest at the top, and the loop order of `[(1,2) == (1,2)]`.

```text
loosest   f | g             right-associative
          f , g
          f or g
          f and g
          f == g  f < g …   non-associative: 1 < 2 < 3 is an error
tightest  term with suffixes: .a  [i]  []  ( … )  [ … ]  literals  names

[(1,2) == (1,2)]
   right = 1:  left 1 → true    left 2 → false
   right = 2:  left 1 → false   left 2 → true
   ⇒ [true, false, false, true]
```

### Design sketch

- **An ordering function** over two values returning `std::cmp::Ordering`, written once and used by every comparison and by `keys`. Rust's `String` ordering is already code-point order; floats need `partial_cmp`.
- **Tree variants** for comparison (one variant with an operator field is tidier than six), `and`, `or`, array construction and builtin calls. A builtin call knows its builtin and its argument filters.
- **Builtins as data.** A small table from (name, arity) to a builtin keeps the parser's name resolution and the evaluator's dispatch in sync.

### Step by step

1. Write the ordering function and its unit tests, type rank first, then each type's own rule.
2. Add the comparison level to the parser between `and` and the terms, making sure a second comparison operator after the first one is left for the caller to reject.
3. Add `and` and `or` levels, `and` binding tighter.
4. Evaluate comparisons over all pairs of outputs in the specified order, and `and`/`or` with short-circuiting.
5. Add `true`, `false` and `null` as literals and the builtins `not`, `length`, `keys`, `empty` and `select(f)`. Unknown names, or known names with the wrong number of arguments, fail at parse time.
6. Add array construction, including the empty array.

### Pitfalls

- **Byte length instead of character length.** `"héllo" | length` is 5.
- **`length` of a number.** It is the absolute value, so `-3.5 | length` is `3.5`.
- **`keys` in input order.** `keys` sorts; iterating with `.[]` does not.
- **Comparing objects member by member in input order.** Compare the sorted key lists first, then values in sorted key order.
- **Evaluating the right side of `and` too early.** `false and .foo` on a number must not fail.
- **`select` that outputs a boolean.** `select(f)` outputs its *input*, not the condition.

### Verify

Run `handforge check --milestone m4`. Passing means every comparison follows jq's total order, truthiness and short-circuiting are right, the builtins behave like jq's on every type, outputs come in jq's order when operands produce several values, and unknown functions are rejected with exit 3.

## Milestone 5: Build new values

### Concepts

**Constructing objects.** `{a: f, b: g}` is a generator too: with several outputs for the values, you get one object per combination, the first key varying slowest. The shorthand `{name}` means `{name: .name}`.

**Arithmetic, jq style.** `+` is overloaded by type: numbers add, strings and arrays concatenate, objects merge with the right side winning, and `null` is the identity on either side. `-` on arrays removes elements. Every other combination is a type error that names both values.

**Alternatives.** `a // b` is jq's "default value" operator: the truthy outputs of `a`, or `b` when there are none. It is how `.config.port // 8080` works.

**New precedence levels.** `//` sits just above `,`; `+ -` and `* /` sit just below the suffixes. Each new level is one more function in a precedence-climbing parser. Watch `-`: at the start of a term it negates, after a term it subtracts.

### Design sketch

Figure: where the new levels go.

```text
|   ,   //   or   and   == < …   + -   * /   suffixes
            ^ new                     ^ new  ^ new
```

An object construction node holds a list of (key, value filter) pairs. Arithmetic can share the comparison node with a wider operator type.

### Step by step

1. Add `//`, `+ -` and `* /` levels to the parser, each with its associativity.
2. Evaluate arithmetic type by type, with the error messages from the brief.
3. Parse object construction: keys as names or strings, an optional `: value`, entries separated by commas.
4. Build the cartesian product of the value outputs in the specified order.
5. Add `map(f)`.

### Pitfalls

- **`.a -1`** is subtraction, not `.a` followed by the literal `-1`.
- **Dividing by zero** is an error, not infinity.
- **Object values swallowing the next entry.** In `{a: 1, b: 2}` the comma ends the value.

### Verify

Run `handforge check --milestone m5`. Passing means object construction, arithmetic, `//` and `map` agree with jq on every case in the suite.

## Milestone 6: Output options

### Concepts

Output options are where a tool meets its users' scripts. `-r` exists because shell pipelines want `ada`, not `"ada"`. `-S` exists because diffs and caches want a canonical form. `-n` turns jq into a JSON generator that needs no input.

### Design sketch

Figure: the printer's settings after this milestone.

```text
layout:    compact | indent n spaces (1..7) | tab      (--indent 0 = compact)
sort keys: yes | no                                   (applies at every depth)
raw:       yes | no                                   (top-level strings only)
```

### Step by step

1. Generalize the layout to spaces of any width and tabs.
2. Add key sorting to the printer, at every depth.
3. Add raw output for top-level strings.
4. Add `-n`, skipping stdin entirely.
5. Accept combined short flags such as `-rc`.

### Pitfalls

- **Raw output inside containers.** `-r` only affects a result that is itself a string.
- **Sorting only the top level.** `-S` applies to nested objects too.

### Verify

Run `handforge check --milestone m6`. Passing means every option and combination in the suite prints exactly what jq prints.
