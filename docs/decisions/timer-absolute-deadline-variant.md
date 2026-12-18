---
status: open
date: 2026-12-17
revisit-when: a daemon recomputes a deadline from a stored timestamp on every wake and drift shows, or a second consumer needs an absolute `TimerStart` variant
---

## Question
Should `TimerStart` take an absolute deadline in system-time milliseconds instead of a relative delay?

## Chosen
Relative milliseconds: `TimerStart(ms)` on syscall number 1 has the arguments `Sleep` had, so `Syscall::sleep(ms)` is start plus wait with no conversion. A daemon that works in absolute time already carries `now_ms` and computes `deadline - now` itself.

## Alternatives
An absolute deadline (no drift across a slow wake, no `now()` call before the start); a second syscall number for the absolute form; both forms behind a flag argument.

## Consequences
A daemon that arms a timer after a long-running step arms it late by the step's duration. `ipd` is immune: each ARP retry is "one second after the last attempt", and the stack core measures that itself. `TimerManager` already keys by absolute deadline, so adding the absolute form later is a decode change and one syscall number.
