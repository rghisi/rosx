---
status: decided
date: 2026-12-22
revisit-when: a connection records its server task, or user space gets isolation that makes a data token a security boundary
---

## Question
Who can release an IPC data object, now that a reader can release it (`plans/ipc-bug-fixes.md`)?

## Chosen
The writer, and any task that the read rule lets read the object. One predicate serves both.

## Alternatives
Record the server task on the connection or the reader on the object, and allow only that task (rejected for now: more kernel state, and a task that can read a token can read first and then release). Keep writer-only release and evict old replies in each server, with a new acknowledgement from `ipd` (rejected: a wire change and policy repeated in each daemon).

## Consequences
An object the server wrote can be released only by the connection's client. An object the client wrote can be released by any task that holds its token, because the kernel does not know the server task.
