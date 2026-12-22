---
status: open
date: 2026-12-20
revisit-when: a pipe end is held by a task the shell did not launch, a background pipeline is seen hanging after a stage was killed, or `TaskLifecycle` grows a general death-notification seam
---

## Question
How does `kpiped` learn that a task holding a pipe end died, so the peer sees EOF or `BrokenPipe` instead of waiting forever?

## Chosen
A shell backstop. The shell holds every stage's completion future; when a stage completes or is killed it sends `Close` for that stage's two ends, and once more for every link when the pipeline is over. Apps also detach their own ends on exit and on panic. `kpiped` additionally closes an end when a reply to it fails with `ConnectionNotFound`.

## Alternatives
A lifecycle hook: `kpiped` is notified from the discard step on both death paths and closes the dead task's ends. It is exact and needs no shell cooperation, but it adds a new seam into `TaskLifecycle` and lock-ordering risk next to the future registry.

## Consequences
A hard-killed stage in a background pipeline can leave its neighbour parked until the next prompt boundary. A shell that dies mid-pipeline leaks its pipe slots; the table cap bounds the damage.
