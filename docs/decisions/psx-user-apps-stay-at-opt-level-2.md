---
status: decided
date: 2026-12-27
revisit-when: the 64 KiB retention is named and fixed, or the 8 MiB budget gets tight again
---

# The psx user apps stay at `opt-level = 2`

## Question

Can the psx images be trimmed further at build time, and by how much?
(approved as a follow-up on 2026-12-26; measured, then reverted.)

## Chosen

No. Stripping is already active (psx-only `llvm-strip` at pack time) and
that is where the build-time trimming stops. The size flag was tried,
measured and reverted: `[target.rosx-psx-user]` with `-C opt-level=s`
shrank the four largest roster apps 14-18% (vfsd 334236 -> 274480
stripped, shell 141848 -> 119128, ted 109032 -> 92856, init 102732 ->
88236; the ROM 2322191 -> 1962931 bytes, -351 KB) and freed ~800 KiB at
the prompt (3305 -> 4104 KiB) — but it made `kstats_mem::
load_run_kill_cycles_do_not_erode_used_memory` fail deterministically: a
persistent +64 KiB used-bytes retention after the spinner load-run-kill
cycles (before 3638, after 3702, still 3702 after a 15 s settle), absent
on the O2 tree (5/5 runs pass). The retention is unexplained, the flag
is optional headroom the roster trim already made unnecessary, and a gate
failure gets fixed at its cause — so the cause (the flag) goes.

## Alternatives

- Keep the flag and guard the test: rejected — that hides an unexplained
  persistent memory-behaviour change behind a guard.
- Keep the flag and lengthen the settle: rejected — measured; 15 s does
  not return the 64 KiB, and the boot-time transient returns within ~1 s
  on both trees, so this is not the documented transient.
- Fat LTO for the same goal: unreachable as-is — `-C lto=fat` fails to
  compile the build-std `core` for this target (probe, 2026-12-26).
- `opt-level = "s"` for the kernel too: measured +22% growth (535240 ->
  654312 bytes); the kernel stays at O2 regardless.

## Consequences

The psx user ELFs keep the release profile's `opt-level = 2`; the
hand-off margin stands on the roster trim alone
(`docs/decisions/psx-roster-capacity-trim.md`), which is enough — the
prompt sits at 3305 KiB free and the peak fits. The 64 KiB retention the
flag exposed joins the hunt in `docs/todo/psx-kstats-transient.md`:
naming that allocation is now also the prerequisite for revisiting a
size flag. The test that caught it keeps its settle-then-compare shape
(erosion is memory that does not come back; the re-sample only fires on
the delta, so every port keeps the coverage).
