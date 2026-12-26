---
status: decided
date: 2026-12-26
revisit-when: a test needs an image that a committed fixture cannot hold
---

# ISO test images are mastered once by `xorriso` and committed

## Question

What produces the images that prove `rxiso` reads real ISO9660 volumes?

## Chosen

`xorriso`, run by hand through `fs/iso9660/fixtures/generate.sh`, as `fs/partition/fixtures` does. The images are committed. The maintainer approved this.

## Alternatives

- `xorriso` at test time: one more host package for developers and CI.
- An image writer of our own: a reader and a writer by one author can share one wrong reading of the format.

## Consequences

Build, test and CI need no new tool. A change to an image needs `xorriso` and a new binary in history. An integration test that runs a program patches it into a placeholder.
