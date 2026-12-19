# Build a toy key-value store

## At a glance

A tiny store.

## The story

Once upon a time.

## What you will build

![Architecture](diagrams/arch.svg)

## Topics covered

- **Hash tables** (`storage/hash-table`): the core structure.
- **TCP sockets** (`networking/tcp`): how clients connect.

## In production

- **Acme** caches sessions with it. [Acme blog](https://example.com/acme)
- **Globex** stores feature flags. [Globex docs](https://example.com/globex)

## Requirements

1. Store values.

## Examples

### Example 1: Set

```console
$ toy-kv set a 1
OK
```

### Example 2: Get

```console
$ toy-kv get a
1
```

## Milestones

- m1, m2.

## Constraints

Std only.

## Stretch goals

Go faster.

## Interview angle

### System design

- How would you shard it?

### Algorithms and trade-offs

- Open addressing or chaining?
- What load factor would you pick?

## Further reading

- [A paper](https://example.com/paper)
