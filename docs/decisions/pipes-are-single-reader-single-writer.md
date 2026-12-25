---
status: open
date: 2026-12-20
revisit-when: `tee`, fan-in or a daemon that serves several readers needs one pipe
---

## Question
May a pipe have several readers or writers?

## Chosen
No. `Create` declares one reader and one writer; a second parked read or write answers `Busy`. EOF is the declared writer closing.

## Alternatives
Reference-counted ends with EOF at zero writers.

## Consequences
Parking state is at most one read and one write per pipe. A pipeline needs nothing more. Reference counting would also need an attach step, which the marker-only wiring does not have.
