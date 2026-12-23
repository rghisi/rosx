---
status: open
date: 2026-12-20
revisit-when: a built-in moves out of the shell task, or a use case needs `ls` as a pipeline source
---

## Question
May a shell built-in be a pipeline stage?

## Chosen
No. Built-ins run inside the shell task, and a blocking write into a full pipe would freeze the shell and defeat `^C`. A built-in in a multi-stage line prints `Built-in cannot be piped: <name>` and nothing starts.

## Alternatives
Swapping the shell's own stdio around a built-in, with the built-in running last in the pipeline.

## Consequences
`ls` cannot feed `wc` yet. External programs (`ps`, `mem`, `cat`) cover the first uses.
