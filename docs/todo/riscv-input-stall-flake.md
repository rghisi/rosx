---
priority: normal
date: 2026-12-20
trigger: an integration suite times out waiting for input-driven output again (the sixth sighting was on x86_32, the thirteenth on riscv32)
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

A fifth sighting arrived during the third review round, on the FDT
fix (`8ecdbbc`): the `ipc_bulk` suite timed out after 180 s waiting
for `BULK Done` with a completely empty output tail — not even the
`bulk` line echoed, and this one was not the first command after boot
(the `/srv/echo` service had already run). The full-suite rerun
against the same kernel passed 143/0, so the tail stays empty and the
failure stays unreproduced; the empty-tail variant widens the family
beyond the echoed-command tails above.

A sixth sighting arrived during the fifth review round, on x86_32:
`vfs_hdd_flow`'s `register_format_and_carve_directories_on_the_hard_disk_volume`
timed out after 60 s waiting for `rose>` after a mid-sequence mark —
deep into a run of commands, with an empty output tail and an empty
stderr. Two facts narrow it. First, the shape: `send_text` echo-acks
every character and would have panicked before the wait if an echo
had been missing, so the failing wait is the helper's second phase —
the command's reply arrived, the prompt after it never did. Second,
the platform: x86_32 injects keys over the QEMU monitor and reads
output from the debugcon, a different injection and output path than
riscv64's stdio UART pair — the shared suspects are the guest shell
and kernel, or QEMU itself, not either arch's input driver. The new
`qemu registers:` block attributed it on the spot: the guest was
alive and idle (`HLT=1`, `EIP` in kernel text, `A20=1`, `CPL=0`), so
the side that stalled is the guest's, not the harness's. The single
case then passed 3/3 on rerun against the same kernel, and the
clean-tree full-suite rerun passed 147/0 — the sighting stays
unattributed, and the family is no longer riscv-only. A note from the
2026-12-25 review of PR #249 reopens the attribution: the timeout was
a `vfs_hdd_flow` wait for `rose>` after a mid-sequence mark, and that
suite's `run()` helper re-marked after the reply wait — a prompt that
arrived with the reply sat behind the new mark and the wait could never
find it. An empty tail is consistent with that harness race, so it does
not prove the prompt never arrived. The helper now waits for the prompt
from the command's own mark.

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

Third review round A/B (the reviewer's request): the same `ctrl_c`
test (five cases, one fresh QEMU boot per invocation) ran 8 then 32
times per kernel, back-to-back, in one quiet host state — old kernel
`a4455a7` (pre-`94f0867`, its own ROM resolved from the ELF path)
first, then the round's kernel `8ecdbbc`, same harness binary both
times. Counts: old 40/40 passed, new 40/40 passed — zero stalls on
either kernel. Neither side reproduces the elevated rate in this host
state, so the decision rule's premise (a rate to attribute) is gone:
the difference between rounds tracks the host state, not the guest,
and the original 1/30 sighting predates `94f0867` outright. The A/B
removes `94f0867` from the candidate list as a rate amplifier — with
the honest caveat that 0-in-40 bounds the current rate near zero but
does not prove it zero, and the fifth sighting above shows the family
is still alive. The stall stays open work below.

A seventh sighting arrived in CI on 2026-12-23 — the first one there:
run 51422071330 (head `b7e5ffe3` of PR #245), attempt 1, job
158892938793, the `Integration Tests (riscv64)` job failed; the rerun
(attempt 2) passed. The failing case is
`rom_is_released_once_after_the_boot_plan`: it sends `mem` as the first
command after boot and times out after 60 s waiting for `uptime:`
after mark 3803; the captured tail ends at the echoed `mem` line and
nothing after. No `[UARTD]` line in the log. The `qemu registers:`
block shows `pc` and `sepc` at `0x8020049e` and `scause` at
`0x8000000000000005` — the last trap is the supervisor timer
interrupt (`CAUSE_S_TIMER` in `arch/riscv/riscv-generic-kernel/src/trap.rs`;
`scause` records the last trap's cause, and the external cause is
`0x8000000000000009`). Read
against this build's symbol map, `0x8020049e` is `Riscv64Cpu::halt +
4` — the instruction after `wfi`, the same `pc` the local snapshots
above showed — so by the rule below this is a live idle guest with the
input path suspect, not a dead one. The signature — no output after
the first command after boot — matches the file's first cluster of
sightings.

Work: when it recurs, first read the `qemu registers:` block the harness
appends to the panic-path timeouts — `QemuSession::expect_output` and
`expect_output_since` panic with it, and a polling caller that wants the
dump on its terminal failure opts in with `wait_until_since_or_dump`
(the bare `wait_until_since` stays dump-free because several tests use
it as a normal poll step). `QemuSession` sends `info registers` over
the monitor and reuses the open connection, because a QEMU monitor
socket serves one client at a time and a second connection is accepted
but never answered. What the block carries was verified on purpose —
a deliberate 5 s timeout on a booted riscv64 guest, two snapshots,
captured in the impl log's fifth-round section: QEMU 10.2.1's riscv64
HMP reply carries `pc`, the GPRs, the FP registers and the machine and
supervisor CSRs (`scause`, `sepc`, `stvec`, `mstatus`, `satp`, …), and
the x86_64 reply carries `RIP`, the GPRs, `CR0`–`CR4` and the `HLT`
flag — far more than `pc` alone, so no `-d int` round is needed for
first attribution. The measured caveat: both riscv64 snapshots showed
the same `pc` (`0x8020049e`, `Cpu::halt + 4`, the instruction after
`wfi`) — a constant `pc` is what a live idle guest looks like, with
`scause` showing the last trap was the supervisor timer interrupt. So the
attribution reads `pc` against the kernel's symbol map plus the
interrupt state: a `pc` inside a known idle symbol under an empty tail
means a live guest with the input path suspect; a `pc` outside any
symbol, or an unreachable monitor, means the guest itself. Then read
the transcript for the `[UARTD]` anomaly
lines `94f0867` added; then capture which side stalled — have the guest
answer a second, independent channel (a kernel-side counter over the
console or kstatsd), or run QEMU with `-d int`/chardev tracing — and
attribute before fixing. Until the seventh sighting above it had never been seen
in CI; the riscv integration job had run this suite many times without
one.

An eighth sighting arrived on 2026-12-24 in PR #249's third review
round, locally (`v3-verify`, head `cc96fd85`):
`shell_single_shots_share_one_session` timed out after 30 s waiting for
the prompt. The panic path's verbatim output:

```text
thread 'shell_single_shots_share_one_session' (2878429) panicked at tests-integration/src/qemu.rs:303:13:
timed out after 30s waiting for output containing "rose>" after mark 4441
captured output tail:
qemu stderr tail:
qemu registers:
 pc       000000008020049e
 sepc     000000008020049e
 scause   8000000000000005
```

The registers match the seventh sighting's signature exactly — `pc` and
`sepc` both at `Riscv64Cpu::halt + 4`, `scause` the supervisor timer —
so by the rule below this is the live idle guest with the input path
suspect, and the failure is this family's, not a trap. The empty tail
fits the fifth and sixth sightings. The single-target rerun against the
same kernel passed in 1.29 s, and the full-suite rerun (`v4-verify`)
passed 390/0 with the riscv64 phase green.

A same-day review of PR #249 found a harness race that can also explain
this sighting, so the input path possibly never stalled: the first case
of `shell_single_shots` waited for the `mem` report lines, then re-marked
and waited for `rose>` from that new mark — if the prompt arrived with
the report, the second wait could never find it, and the guest looks
live and idle with an empty tail, which is exactly what was captured. An
empty tail does not prove the prompt never arrived. That wait, and the
same-shaped waits in `boot_and_exit_status`, `ps_listing` and the
hdd-flow `run()` helpers, now take the prompt from the command's own
mark. Until this case fails again on the fixed harness, treat the eighth
sighting as unattributed between an input stall and this race.

A ninth sighting arrived on 2026-12-26 locally, in PR #254's plan V
step (`verify-v`, head `d2061eb1`): `ctrl_c_cases_share_one_session`
timed out after 30 s waiting for `rose>` after mark 3803; the captured
tail ends at the echoed `ps` line, the stderr tail is empty, and the
`qemu registers:` block shows `pc` and `sepc` at `0x8020049e` and
`scause` at `8000000000000005` — the same signature as the seventh and
eighth sightings, so by the rule above this is the live idle guest with
the input path suspect, and the failure is this family's, not a trap.
The x86_64 and x86_32 verify stages were fully green (the new `iso_flow`
case included); the single-target rerun (`ctrl-c-rv64-rerun`) against
the same kernel passed in 2.91 s, and per the `xtask-verify` rule only a
second failure would be real — but the aborted run left the boot-test
stage without a verdict and its own verdict FAIL, so the whole `verify`
was rerun once on the clean tree at the final head (`verify-v2`, PASS at
`a9d45a05`) and that run is the merge evidence.

Three more sightings arrived on 2026-12-27 during PR #257's plan steps, all
riscv64, all on the first suite run after a kernel rebuild, and all initially
misclassified as the `xtask-verify` skill's slow-first-boot shape — which is a
`RESET FAILURE ... never ended at a prompt` and is not what any of the three
showed. Two of the three had the family's signature on tape: the boot finished,
the prompt appeared, and the transcript ended at a partially echoed command.
The third's record kept only the timeout and a healthy register dump — the
tenth sighting below says exactly what it shows.

The tenth sighting was M0's baseline run: `kstats_mem`'s
`load_run_kill_cycles_do_not_erode_used_memory` timed out after 30 s waiting
for `uptime:`. The test's first wait is the prompt, and that one passed: the
guest had booted, the test sent `mem`, and the report never arrived. The QEMU
register dump showed a healthy supervisor-timer trap, not a crash. No
transcript tail was recorded for this sighting — the second review round asked
which record shows the partial echo, and for M0 the answer is none: the impl
log's gate entry kept only the timeout and the register dump. What the record
supports is the timeout class — input-driven output never arrived — and the
family's input-loss mechanism fits: on the riscv ports `send_line` waits for no
echo at all (`UartKeys` is `Delivery::Direct` in
`tests-integration/src/console/uart.rs`, and `send_key_acked` then only sends),
so the guest can lose any character or the Enter.
The single-target rerun passed 2/2 in 1.50 s and the full-suite rerun passed
190/0.

The eleventh was M3's first riscv64 run: `a_waitset_wakes_on_two_timers_and_an_ipc_future_in_completion_order`
timed out after 60 s waiting for `waitset complete: 3 rounds ok`, the output
tail ending at a partial echo. The single-target rerun passed in 0.97 s and
the full-suite rerun passed 190/0.

The twelfth was M4's first riscv64 run: `mmio_probe`'s
`the_pooled_range_held_by_a_driver_answers_busy_on_x86` timed out after 60 s
waiting for the pool-refusal needle, the captured tail ending at a partial
echo of the typed `mmio 0x1f0 0x8`; the register dump showed a live guest
serving timer interrupts (`scause 0x80000005`). The single-target rerun passed
3/3 in 1.95 s and the full-suite rerun passed 190/0.

The PR's review corrected the classification: the three belong to this family,
not to the slow-first-boot shape, and each step's 190/0/6 verdict is the rerun
or the second full run. Two of the three carry the partial-echo signature on
tape; the tenth carries the timeout class and a healthy guest only. The trigger
applies again; the sightings stay unattributed between the input path and the
harness races the ninth sighting raised.

The thirteenth arrived on 2026-12-28 in CI, not in a local suite run, and is
the first riscv32 sighting: attempt 1 of run `52333906537` on PR #257's head
`25b7b82d` failed in job `161859704672` (`Integration Tests (riscv32)`) at
`kstats_mem::repeated_mem_runs_report_stable_used_bytes` — the same test file
as the tenth — timing out after 30 s waiting for `uptime:` after mark 3641. The
captured output tail was `m me`, a mangled echo of the sent `mem`; the register
dump showed `scause 0x80000005`, the supervisor timer interrupt, a healthy
guest. The same code passed the job at `0511dbec`, and `25b7b82d` changes only
`docs/` and `plans/`, so the trigger applies. Attempt 2 (job `161867107667`)
passed on the same head: the failure is intermittent. It agrees with the
family — an input-driven timeout on a healthy guest — and the garbled `m me`
tail does not argue against input loss: on the riscv ports the harness writes
`m`, `e`, `m` and Enter without waiting for any echo, so the guest can lose any
of them. The cause is not confirmed, and a passing rerun does not remove the
trigger.

The fourteenth arrived the same day in CI, again not in a local suite run, and
is a riscv64 one: attempt 1 of run `52368425037` on PR #257's head `b469007d`
failed in job `161978010038` (`Integration Tests (riscv64)`) at
`ipc_vfs::shell_vfs_filesystem_roundtrip`, timing out after 180 s waiting for
`vfs done`. The boot had finished and the prompt appeared; the test sent `vfs`
as the first command and the transcript ended at `rose> vf` — the shell echoed
`v` and `f`, then nothing. This is the family's original signature: the same
tail as the sighting that opened this file. The tail agrees with input loss
and also with an output stall: the harness wrote `v`, `f`, `s` and Enter
without waiting for any echo, and the echo stops after `f` — either `s` was
lost on the way in, or it arrived and its echo was lost on the way back; a lost
echo is not input loss, and this file does not rule out a stall of the guest's
output path either.
The head changes only `docs/` and `plans/` and the same job passed at
`2181e12b`, so the trigger applies. The rerun of the failed job (attempt 2)
passed on the same head: the failure is intermittent.

The fifteenth arrived twenty minutes later in CI, again a riscv32 one:
attempt 1 of run `52370497409` on PR #257's head `b5cfa2b5` failed in job
`161985141484` (`Integration Tests (riscv32)`) at
`ipc_random::shell_random_capability_ipc_roundtrip`, and the job log gives
`finished in 480.52s`. That arithmetic locates the stall: `start_service`
makes 5 attempts of 60 s each and the test then waits 180 s — the sum is
480 s — so `/srv/randomd` never reported ready, and the stall starts at or
before the first command after boot, the family's shared trait. The prompt
wait passed; `start_service` consumed its full budget (it retries but does not
fail even when the ready needle never arrives); the test then sent `random`
and timed out with a completely empty output tail. This is not the fifth
sighting's shape — that one's service had already run — and the sixth
sighting's harness race does not apply: the test takes its mark before it
sends `random`, and `run_command` keeps one mark for all attempts. The empty
tail agrees with input loss — under the no-echo-wait model the
`/srv/randomd &` line or the `random` line could have been lost whole — and
also with an output stall; the tail alone cannot tell. The head changes only
`docs/` and `plans/` and the same job passed at `b469007d` and `2181e12b`, so
the trigger applies. The rerun of the failed job (attempt 2) passed on the
same head: the failure is intermittent.

The A/B run the sixth review round's question asked for produced five
sightings of this family — four on this PR's tree, one on `main`. The
previous round recorded only the `main` one, as the sixteenth; this round
renumbers the five in occurrence order, so the four `head` failures of the
run's first block are the sixteenth to the nineteenth and the `main`
failure of its replication block is the twentieth.

The first block alternated the two trees for five rounds; `head` failed
four of its five riscv64 runs and `main` none. All four are 60 s timeouts
on the input-driven needle with a garbled partial-echo tail at transcript
marks 3799 to 3803 — the tenth to twelfth sighting's signature. The
sixteenth was `head` round 1, `mmio_probe`'s
`the_pooled_range_held_by_a_driver_answers_busy_on_x86`, tail ` mm`; the
seventeenth was `head` round 2, `ipc_bugs`'s
`b2_bench_completes_a_thousand_nowait_reads`, tail `m ip`; the eighteenth
was `head` round 3, the same `mmio_probe` case as the sixteenth, tail
` mmi`; the nineteenth was `head` round 4, `mmio_probe`'s
`io_acquire_answers_with_the_platforms_true_refusal`, tail `mm`.

The twentieth arrived later in the same run, in the replication block, on
the `main` tree: a riscv64 suite run at `5e25910f` (alternating round 2,
main side) failed in `ipc_random::shell_random_capability_ipc_roundtrip`,
the same case as the fifteenth, with the same signature: the test binary
took 480.63 s — 5×60 s of `start_service` attempts plus the 180 s sweep
wait — so `/srv/randomd` never reported ready, and the output tail was
completely empty.

The family was already known to occur without this PR's changes: the first
to ninth sightings predate the PR — they ran between 2026-12-20 and
2026-12-26 on earlier work — and the tenth ran at `405c9323`, whose code
differs from `5e25910f` only in two plan files and one todo file. No case
failed on both trees in the A/B run: the mmio and b2_bench cases failed on
`head` only, `ipc_random` on `main` only. As with the fifteenth, the cause
of all five is not confirmed and each failure is intermittent — the
surrounding runs on both trees passed.

The extended A/B run the seventh review round asked for — ten more
alternating riscv64 rounds, with the round count and the decision rule
pre-committed before round 1 — added two sightings, one per tree. The
rule, fixed before the first run: the tree difference reproduces only if
one tree fails at least 2 of its 10 runs and the other fails none; one
apiece does not reproduce it. It landed on one apiece — the other 18
runs passed.

The twenty-first arrived in round 6, on this PR's tree: the riscv64
suite's `ipc_wake_latency`'s
`parked_services_run_before_the_waking_burst_completes` panicked with
`burst never completed within 60s` and a completely empty captured
content window. The 660.62 s runtime places the bulk of the time before
the burst: the boot wait is capped at 90 s and passed, and each
`start_service` retries five times with a 60 s budget — the 600 s before
the burst fits both `/srv/pong` and `/srv/randomd` burning their full
attempt budget without their ready needles arriving, though the tape
does not decompose the phases. The content since the mark — taken before
`ping burst` was sent — is empty, so not even the echo of that line
appeared; that agrees with input loss (the riscv ports wait for no echo)
and with an output stall, and the tail alone cannot tell. The stall
therefore starts at or before the first command after boot, the family's
shared trait. This panic path captures no register dump — the test
panics on its own — so the sighting carries no register evidence. The
same test passed the other nine rounds of this run on the same tree.

The twenty-second arrived in round 10, on the `main` tree: `kstats_mem`'s
`repeated_mem_runs_report_stable_used_bytes` — the same case as the
thirteenth — timed out after 30 s waiting for `uptime:` after mark 3803,
the captured tail `me`, a garbled echo of the sent `mem`, and the
register block showing `pc` and `sepc` at `0x8020049e`,
`Riscv64Cpu::halt + 4`, `scause` the supervisor timer — the live idle
guest the seventh to ninth sightings showed. The family fails on `main`
again, in its original echoed-command shape. As with the twenty-first,
the cause is not confirmed and the failure is intermittent.

The twenty-third arrived on 2026-12-29 in PR #258's local `cargo xtask
verify` at head `e4a9bebf`: the riscv64 suite's `ipc_bulk` — the same
case as the fifth — timed out after 180 s waiting for `BULK Done` with
a completely empty output tail, 480.70 s for the target. The same case
passed on x86_64, x86_64-mmu and x86_32 inside the same verify run, and
the failed-target rerun passed on the same head in 0.77 s (the x86_64
runs of the case take 2.1–2.3 s, so the rerun is a real session). The
cause is not confirmed and the failure is intermittent.

The twenty-fourth sighting arrived on 2027-01-01 in CI run `53188785114`
at PR #273 head `deb7c467`: job `164709063153` (`Integration Tests
(riscv32)`) failed `ipcprobe_answers_help` in `ipc_bugs`, timing out after
15 s waiting for `"usage: ipcprobe"` after mark `3643`. The captured
output tail was `ipc`; the register block showed `pc 8020095e` and
`scause 80000005`. The original job log is
`https://github.com/rghisi/rosx/actions/runs/53188785114/job/164709063153`. The job rerun
`164743845056` passed, and run `53188785114` finished with conclusion
`success`. A related local `final-verify-20ceceab-quiet` failure had mark
`3642` and tail ` ip`; `review-ipc-riscv32-quiet` passed 12/12 in 6 s.
The cause is not confirmed, and this PR does not change the RISC-V input
path.
