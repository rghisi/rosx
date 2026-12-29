---
priority: low
date: 2026-12-29
trigger: a second task may want a line that a driver already holds, or interrupt grants are reworked
---

# `IrqSubscribe` has no owner

`IoAcquire` gives a window to one task. `IrqSubscribe` has no such rule: any task may call it, and `IrqClear`, on any line the port admits. Give a line one owner and release it when the task ends.
