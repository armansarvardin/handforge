# Review questions

### Q1: Why can a JSON parser get away with a single character of lookahead?

**Answer:** Every kind of JSON value starts with a distinct character: `{` for an object, `[` for an array, `"` for a string, `-` or a digit for a number, and `t`, `f`, `n` for the three literals. After a value, the only legal continuations inside a container are `,` and the closing bracket. So at every decision point one peeked character determines the grammar rule, and the parser never has to backtrack. That is what makes JSON so cheap to parse by hand, and why a recursive-descent parser for it is just one function per rule.

### Q2: In `{"a": 1,}`, why is the error reported at the `}` and not at the comma?

**Answer:** Up to and including the comma, the text is still a valid prefix of some JSON document: `{"a": 1, "b": 2}` starts the same way. The `}` is the first character that no valid document could have at that point, because after a comma inside an object only a string key may follow. Reporting the first character that cannot continue a valid prefix is precise, easy to implement (fail before consuming), and the position a human needs.

### Q3: What is an overlong UTF-8 encoding, and why must a decoder reject it?

**Answer:** It is a multi-byte sequence for a code point that has a shorter encoding, such as `C0 AF` for `/` (U+002F, normally the single byte `2F`). UTF-8 allows only the shortest form, so every character has exactly one encoding. Accepting overlong forms breaks that, and it has been a real security hole: filters that searched for `/` or `..` in the byte stream were bypassed by overlong slashes that a later, lenient decoder turned back into `/`. A strict decoder checks the allowed range of the second byte for each lead byte.

### Q4: Why does JSON need surrogate pairs at all, and what makes one unpaired?

**Answer:** `\uXXXX` names one 16-bit UTF-16 code unit, a decision inherited from JavaScript, so it can only reach code points up to U+FFFF directly. Characters above that, such as emoji, are written as two escapes: a high surrogate in D800–DBFF followed by a low surrogate in DC00–DFFF, which together encode one code point. A high surrogate without a low one right after it, or a low surrogate on its own, encodes no character at all. jq-lite rejects it; other parsers replace it with U+FFFD, and RFC 8259 leaves the behaviour to the implementation.

### Q5: What does it mean that every jq filter is a generator, and how do `|` and `,` follow from it?

**Answer:** A filter maps one input to zero or more outputs: `.a` has one, `.[]` one per element, `empty` none, `select(f)` zero or more. `f | g` runs `g` on each output of `f` and concatenates the results, like a flat-map. `f, g` runs both on the same input and concatenates their outputs. Because everything has the same shape, the operators compose freely, and constructs like `[f]` (collect all outputs) and `select` (keep or drop) are small additions instead of special cases.

### Q6: Why does `.a, .b | .x` mean `(.a, .b) | .x`, and how does a recursive-descent parser encode that?

**Answer:** In jq the pipe has the lowest precedence of all operators, lower than the comma, so a pipe splits the filter first and each side may contain commas. A hand-written parser encodes precedence as a chain of functions, loosest first: the pipe function parses its operands by calling the comma function, which parses its operands by calling the next tighter level, down to terms. The loosest operator ends up at the root of the tree.

### Q7: Why is `1 == 1.0` true in jq, and why are `{"a": 1, "b": 2}` and `{"b": 2, "a": 1}` equal?

**Answer:** Equality is defined through jq's total order: two values are equal when neither sorts before the other. Numbers compare by numeric value, and both literals denote the same 64-bit float. Objects compare by their sorted key lists and then by values in sorted key order, so input order plays no part. A consequence worth remembering: comparing values with `==` and printing them are different operations, since the printer does preserve key order.

### Q8: What is the difference between a syntax error and a runtime error in jq-lite, and why do they have different exit codes?

**Answer:** A syntax error is found while parsing the filter, before any input is read: the program is meaningless, so nothing runs and the exit status is 3, with an exact position in the filter. A runtime error depends on the data: `.a` is fine on objects and fails on numbers. It abandons only the current input, the stream continues, and the exit status at the end is 5. Distinct codes let a script tell "I wrote a bad filter" (3) from "the data didn't have the shape I expected" (5) from "the input isn't JSON" (2).
