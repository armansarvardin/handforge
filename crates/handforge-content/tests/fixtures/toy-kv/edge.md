# 1. Edge #cases & <markup> {#edge-top}

= not a heading, - not a list, + not an enum

1. still a list item though

- dash item with `code`
3. ordered from three
4. next

/ not a term: list

// not a comment, /* not a block comment */

Text right after a call: **bold**.next, *em*(paren), `code`;semicolon, ~~gone~~[bracket].

Smart "quotes" and 'apostrophes', ellipsis... en -- dash, em --- dash, -1 minus, a->b, a=>b.

Math-like $x^2$ and @label and <label> and #let x = 1 and \\ and \` and `` a`b ``.

Unicode: café, naïve, 日本語, emoji 🎉, arrows → ←.

Footnote twice[^twice] and again[^twice], and a long one[^long].

| Pipe \| in cell | `a\|b` | **bold** cell |
|---|:-:|--:|
| [link](https://example.com/a_b*c) | #hash | 1. dot |
| short row |

> [!TIP]
> A callout with a list:
>
> - one
> - two
>
> ```sh
> echo "quoted \"string\" and \\ backslash"
> ```

> [!caution]
> lower-case alert marker

## Duplicate

## Duplicate

### Café x²

See [the café](#café-x²).

Links: [dangling](#nowhere), [dup](#duplicate-1), [top](#edge-top), [other doc](review.md#q1),
[mail](mailto:someone@example.com), <https://example.com/auto>.

<details>
<summary>Raw HTML block</summary>

Inside details.

</details>

Inline <kbd>Ctrl</kbd>+<kbd>C</kbd> and a break<br>here.

Hard break with two spaces  
and a backslash\
too.

![](diagrams/missing.svg)

An inline image ![tiny](diagrams/flow.svg) in text.

[^twice]: Referenced twice.

[^long]: First paragraph of a long footnote.

    Second paragraph, indented, with `code`.
