---
priority: normal
date: 2026-12-29
trigger: the next psx suite failure whose sessions time out with empty output, or a host whose /dev/shm fills across suite runs
---

# The pinned PCSX-Redux leaks one 8 MiB `/dev/shm` file per session

The emulator mmaps the PSX working RAM as `/dev/shm/pcsx-redux-wram-<pid>`
(8 MiB, `MAP_SHARED` on a tmpfs file). A gracefully exited session
unlinks it; a session the harness kills — test end or a timeout — leaves
the file behind. On a host with a small `/dev/shm`, those leftovers
accumulate across runs: on 2026-12-29 a 3.6 GiB tmpfs held 383 leaked
files (2.9 GiB) from four days of psx runs, while one clean full-suite
run leaked 17 of them. Once the tmpfs is full, a new session's `mmap`
succeeds but the first touch raises `SIGBUS` (`BUS_ADRERR`) — strace
shows it directly. The integration suite reads this as boot-wait
timeouts with empty captured output
(`plans/irq-lines-per-port-impl.md`, V, 2026-12-29: 11 failures, then
every run failing, all cleared by deleting the stale files).

Workaround until fixed: delete the stale `/dev/shm/pcsx-redux-wram-*`
files (they belong to dead PIDs) before a psx run. Candidate fix: the
psx runner removes stale per-pid wram files in `prepare`, before the
first session of a run.
