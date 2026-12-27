---
priority: normal
date: 2026-12-26
trigger: the background-launch window question is picked up, or shell_background is reworked
---

# psx: the background-launch line can carry the report on psx

`tests-integration/tests/shell_background.rs::background_launch_announces_start_and_finishes_on_a_later_prompt`
launches `exiter 5 &`, waits for the launch prompt, and asserts the window
carries no `exited` report — the report must surface on a *later* prompt. The
shell's documented behaviour (the test file's own comment) is that it reaps
finished jobs **before every prompt**, so whether the launch prompt stays clean
is a race between the job's exit path and the shell's pre-prompt reap.

On psx the race loses: `exiter` exits immediately in guest time, and the
shell's SIO1 console write (byte-polled, IF=0) gives it a tick-preemption slot
during the `exiter started` write — so the exit lands before the pre-prompt
reap and the report batches into the launch prompt. The case is flaky on psx
(run 2 of the M4-C classification passed it; the final gate run failed it), and
the case carries a psx skip guard naming this file. The other four cases of the
group are order-independent (count-based or positive waits) and keep running.

Not known: whether the x86 ports win the race by console-write speed (debugcon
vs byte-polled SIO1) or by exit-path latency, and whether the assertion should
be restructured platform-wide — e.g. drop the negative window check and keep
the `reap_pass_until` positive wait, which already pins the report at a prompt
boundary the helper induces. The follow-up decides between keeping the guard
and a stronger cross-platform assertion.
