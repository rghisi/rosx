---
status: open
date: 2026-12-15
revisit-when: a `conf` loop (a file that reaches itself) leaves a machine without a shell, or init gains a second recursive construct
---

## Question
Should init limit how deep `conf` steps nest, or detect a file that includes itself?

## Chosen
No guard. `run_conf` is a plain recursive function: a `conf` line in a conf file runs that file at that point. Nesting lets `/init.conf` be split into several files when it grows. The maintainer asked that loops be left to the user for now.

## Alternatives
A depth cap of about 8 with a logged refusal beyond it; a visited-path list that refuses a path already on the stack; refusing `conf` inside a conf file (rejected: it forbids the refactoring nesting exists for).

## Consequences
A file that reaches itself recurses until init's stack is exhausted. Init then dies before any `handoff`, so the boot ends with no shell, and the plan's closing `handoff rom:shell` cannot rescue it. The recovery is to repair the disk outside the guest. The cheapest later fix is the depth cap.
