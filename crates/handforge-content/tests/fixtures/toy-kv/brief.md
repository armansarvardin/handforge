# Toy key-value store

> [!NOTE]
> This is a renderer test fixture about a toy key-value store. It is not a real challenge.

## At a glance

| Field | Value | Notes |
|:------|------:|:-----:|
| Difficulty | 2 / 5 | lorem |
| Core hours | 6 | ipsum dolor sit amet, consectetur adipiscing elit |

Lorem ipsum dolor sit amet, *consectetur* adipiscing elit, **sed do** eiusmod tempor
`incididunt` ut labore et dolore magna aliqua[^store]. Ut enim ad minim veniam, quis nostrud
exercitation ~~ullamco~~ laboris. Read the [first milestone](guide.md#milestone-1-parse-and-print),
the [requirements](#requirements) and [the upstream docs](https://example.com/docs).

![Store architecture](diagrams/architecture.svg)

## Requirements

- [x] Accept `SET` and `GET` commands
- [ ] Keep an append-only log
  - Lorem ipsum dolor sit amet
  - Consectetur adipiscing elit
- [ ] Answer within a deadline

1. Read a line.
2. Parse it.
3. Answer it.

> [!TIP]
> Duis aute irure dolor in reprehenderit in voluptate velit esse cillum dolore.

> [!WARNING]
> Excepteur sint occaecat cupidatat non proident.

> A plain quote: sunt in culpa qui officia deserunt mollit anim id est laborum.

```rust
/// A toy store. Only the shape is given here.
pub struct Store {
    // fields are up to you
}

impl Store {
    pub fn get(&self, key: &[u8]) -> Option<&[u8]> {
        todo!()
    }
}
```

Figure: Record layout on disk
```text
+----------+-----------+-------------+
| len: u32 | key bytes | value bytes |
+----------+-----------+-------------+
```

Edge cases: a #hash, a $dollar, an @at, \<angle>, [bracket], back\\slash, a/b//c, ~tilde,
= equals, + plus, - minus, 1. dot, \*literal stars\*, snake_case_name and `inline #code`.

---

Remote things stay remote: ![remote badge](https://example.com/badge.svg) and
<img src="https://example.com/pixel.png" alt="pixel">.

[^store]: Lorem ipsum footnote with a [link](https://example.com/footnote).
