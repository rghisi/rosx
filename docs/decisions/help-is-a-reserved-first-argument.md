---
status: decided
date: 2026-12-19
revisit-when: a user needs a file literally named "help" as the first argument of a file tool, or the shell grows a way to address it unambiguously
---

## Question
May `help` be the first argument of the file tools (`cp`, `rm`, `mkdir`, `rmdir`, `mount`, `format`, `ted`)?

## Chosen
No. `help` as the first argument prints the tool's help. A file named `help` must be named `./help` or by an absolute path.

## Alternatives
Reserving `help` only where the argument is unambiguous (for example only for `cp`, whose first argument is a path), or adding an escape like `--`.

## Consequences
The help check stays argument-only and holds no filesystem state, so it runs before any service connect. The file tools treat `help` as reserved; the docs and help text say so.
