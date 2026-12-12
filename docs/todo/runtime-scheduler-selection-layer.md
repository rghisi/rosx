---
priority: low
date: 2026-12-12
trigger: a need to choose the scheduling algorithm at boot or at runtime again
---

# Runtime scheduler selection layer

## Today

`plans/static-dispatch-platform-v2.md` S2 fixes the scheduling algorithm at compile time (`Platform::Algorithm`) and deletes `KConfig.scheduler_factory`.

## Fix direction

A static layer: one `SchedulingAlgorithm` implementor that holds an enum or a `Box<dyn SchedulingAlgorithm>` and routes to it, used as `Platform::Algorithm` when runtime choice is wanted. It keeps the cost of dynamic dispatch confined to that one type.

## Done when

A kernel can choose between at least two algorithms at boot without changing the generic scheduler, and the choice has a test.

Re-created from the PR #216 branch text.