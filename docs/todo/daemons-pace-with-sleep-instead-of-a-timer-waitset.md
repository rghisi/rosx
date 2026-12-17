---
priority: normal
date: 2026-12-17
trigger: the next change to the main loop of `ne2kd`, `ps2d`, `inputd`, `blockd`, `atad` or `pcid`, or the first daemon that needs a deadline while it also waits on IPC
---

# Daemons that pace with `Syscall::sleep` can wait on a timer instead

`plans/waitable-timer.md` makes a timer a waitable future and moves `ipd` onto it. The other
daemons keep `Syscall::sleep(RETRY_DELAY_MS)` / `IDLE_DELAY_MS` on their error and idle
branches, which blocks the whole task for the delay. Each one that also has a deadline to
honour (a poll interval beside a waitset) can attach a timer to the waitset it already owns.

Not worth a sweep: move a daemon when its loop is open for another reason. `ipd`'s loop is
the reference.
