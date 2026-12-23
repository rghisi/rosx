---
priority: normal
date: 2026-12-23
trigger: two tasks of one program write to the same pipe and one of them loses its output
---

# stdio-swallows-busy-when-two-tasks-share-a-pipe

When a full ring parks one `Write`, `PipeTable::write` answers a second task's `Write` with `ERROR_BUSY` (`kernel/src/kpiped.rs`); `usrlib::stdio::write_bytes` maps that answer to `StdioError::Protocol`, and `print`/`write` discard the error, so the second task silently loses its output. Confirmed from the code in review round 3, not run. Per-call connections made concurrent writers possible without making `Busy` observable. A fix needs the stdio write entry to report the error (the console path cannot fail, which is why the entry swallows), or a parked queue per pipe so a second writer waits instead of being refused.
