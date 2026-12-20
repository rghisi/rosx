---
priority: normal
date: 2026-12-20
trigger: the riscv64 integration suite times out waiting for input-driven output again
---

# The riscv64 integration console stalls on the first command after boot

While chasing the CRLF race in `ipc_vfs` (fixed in the harness by
normalizing the firmware console's CRLF at the `UartStdio` boundary),
one of 30 local runs failed differently: the guest booted, the shell
prompt appeared, the harness sent `vfs\n`, the transcript ended at
`rose> vf` — the shell echoed `v` and `f`, then nothing for 180 s.

The family was caught three more times later the same day, after the
uartd clear-path fix (`94f0867`): the `ctrl_c` suite (baseline `ps`
mark 3884), a `ctrl_c` single-case loop (1 of 8, mark 3880), and the
`ipc_vfs` suite (the `vfs` command, transcript ending at a fully
echoed `rose> vfs`). Every observation shares one trait: the first
command after boot. Two harness details fit every tail: `send_line`
acks each character until its echo arrives, but Enter (`\n`) is
fire-and-forget — a drop there leaves the shell holding the line
forever — and the transcripts end cleanly, with no panic, no
`[UARTD]` line and an empty QEMU stderr.

The fix's own log lines rule the fix out: none of the failure
transcripts carries an `[UARTD] event message refused` or
`event did not decode` line, so the new anomaly path never ran; the
stall happens on the happy path, byte-identical to the code that
passed the same suites an hour earlier. The rate, though, is higher
than the pre-fix ~1/30 (two consecutive suite failures), and the
only guest delta is that fix — so either host state moved, or a
latent timing race now wins more often under the new code layout.
One kernel hole was checked and ruled out for this signature:
`deliver_irq_event` ignores a failed delivery while `dispatch_via`
keeps the line masked, so a congested event mailbox would strand
input — but `MAILBOX_DEPTH` is 32 and acked sequential keystrokes
cannot fill it. The hole is still real for an event flood.

Half-attributed: the review's second round found a guest path that
fits the `rose> vf` signature exactly: the old `serve` loop drained
and cleared only when the event message arrived and decoded to
`UART0_IRQ` — a failed fetch or a decode mismatch skipped `irq_clear`,
and the kernel keeps a level line masked until the driver clears it,
so input stops after the first keystrokes. `94f0867` closes that path:
every dispatched event drains and clears, and both anomaly paths log
their own cause, so a recurrence names the path or rules it out.
(The queued-mailbox delivery itself is sound: a byte arriving during
the event-consume gap re-fires the line after the unmask instead of
being lost.) Still not ruled out: a QEMU `-chardev stdio` stdin drop
(the un-acked `\n` above is one instance of it), the harness output
reader dying (`Err(_) => break`), or a guest output path stalling
after the echo.

Work: when it recurs, first read the transcript for the `[UARTD]`
anomaly lines `94f0867` added; then capture which side stalled — have
the guest answer a second, independent channel (a kernel-side counter
over the console or kstatsd), or run QEMU with `-d int`/chardev
tracing — and attribute before fixing. It has never been seen in CI;
the riscv integration job has run this suite many times without it.
