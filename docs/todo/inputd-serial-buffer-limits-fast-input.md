---
priority: low
date: 2026-12-31
trigger: a serial-console paste or fast-input test needs more than the current inputd buffer
---

# `inputd` retains at most 32 characters

`apps/inputd/src/mux.rs` sets `BUFFERED_CHAR_CAP` to 32. When no read is pending, faster serial input can fill that buffer and lose subsequent characters; a person pasting a long command into the PSX serial console can see the loss. The PSX harness waits for each echo acknowledgement for shell-command input, which avoids the retry race in tests but does not remove the guest-side limit; raw application quit keys bypass that wait.

Follow-up: measure the loss with a real paste, then choose a bounded buffering or backpressure policy. Any change to the input wire or buffer contract needs the maintainer's approval and a fresh architecture review.
