---
status: open
date: 2026-12-26
revisit-when: the maintainer reviews `plans/iso9660-engine.md`, before its M0
---

# ISO test images are mastered by `xorriso`

## Question

What produces the images that prove `rxiso` reads real ISO9660 volumes?

## Chosen

Proposed, not yet approved: `xorriso` as a host tool for tests only, installed in CI beside `mtools`.

## Alternatives

- An image writer of our own: no new tool, but a reader and a writer by one author can share one wrong reading of the format.
- A committed binary image: no tool, but hard to review and to change.

## Consequences

One more host package for developers and CI. Nothing shipped depends on it.
