---
priority: normal
date: 2026-12-27
trigger: a roster app spins before its first syscall, or the IE=0 user-task window is revisited
---

# A user task runs with IE=0 until its first syscall

A `psx` user task runs with IE=0 from its first dispatch until its first
syscall hands IE back (`docs/rationale/mips-psx-machine-seams.md`); a task
that spins in that window cannot be preempted and stalls the single hart.
This is not a real-hardware-only case: it occurs on the pinned emulator
too — the M3 `threads` livelock (an IE=0 spin worker that froze scheduler
time, measured past 25,000,000 spins) is this hazard observed on the
emulator. Every roster app syscalls at entry or within its first loop
iteration, so the suite never meets it; the window is closed by convention,
not by the kernel. A permanent fix needs the kernel to preempt an IE=0
task, or user tasks to run with IE=1 from a safe entry.
