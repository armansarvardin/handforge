# Guide

```rust
pub struct Store { slots: Vec<Option<(String, String)>> }
impl Store {
    pub fn new(capacity: usize) -> Self { todo!() }
}
```

## Milestone 1: Store and fetch

### Concepts

Hashing.

### Design sketch

Figure: Slots

```text
[ a | - | b ]
```

### Step by step

1. Think.

### Pitfalls

- Collisions.

### Verify

Run `handforge check --milestone m1`.

## Milestone 2: Go faster

### Concepts

Caches.

### Design sketch

Later.

### Step by step

1. Measure.

### Pitfalls

- Premature optimization.

### Verify

Run `handforge check --milestone m2`.
