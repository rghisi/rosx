---
priority: low
date: 2026-12-24
trigger: a daemon's sources compete often enough to show starvation in transfer time, or a new daemon needs a Selector that outlives one turn
---

# A persistent, fair Selector

Parked in `plans/usrlib-ipc-api.md`'s out-of-scope list; its Risks section names
the starvation: the migrated daemons rebuild the `Selector` per turn and it
serves sources in registration order, so a client flooding one source can starve
a later source — the hand-written loops could do the same. A persistent
`Selector` that keeps its sources across turns and treats them fairly is the
follow-up.
