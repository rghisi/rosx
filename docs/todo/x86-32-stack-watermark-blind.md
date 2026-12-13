---
priority: high
date: 2026-12-13
trigger: any x86_32 stack-sizing decision, or any claim that relies on `deep_watermark` on x86_32
---

# x86_32 task-stack deep watermark is blind: depth always reads 0

`kernel/src/task_stack.rs` sizes usage by a top-down scan: `observe_depth` walks down from `words()[STACK_WORDS - 1]` until it hits the `0xDEAD_BEEF` fill. On x86_32 the scan can never get past the topmost words, so `deep_watermark` stays 0 forever and the `is_exhausted` tripwire never fires.

Why: `seed_task_frame` (`arch/x86_32/src/cpu.rs`) writes the initial frame from `top` lowered by 8 for ABI alignment (see `docs/rationale/x86_32-context-switch.md`), so its first write lands at `words()[STACK_WORDS - 3]`; `words()[STACK_WORDS - 1]` and `[STACK_WORDS - 2]` keep the watermark fill for the task's whole life, and the scan stops on the first word. Empirical proof (M3 of `plans/release-profile-size-ab-impl.md`): with `init` running 4,632 bytes into its stack, an instrumented build printed `top1=deadbeef top2=deadbeef depth=0`. x86_64's `initialize_stack` writes `words()[STACK_WORDS - 1]` (entry point at top−8), so its scan works there — but it is still gap-sensitive and undercounts (vfsd: contiguous 62 words vs 4,499 words of saved-SP depth).

What still protects x86_32: the `SpillIntoGuard` check in `observe_stack` compares the saved SP against `base() + STACK_GUARD_BYTES` at every switch, so a task suspended inside the guard still panics; only the whole-stack `Exhausted` tripwire is dead.

Fix sketch (needs its own evidence — kernel behaviour change): seed sentinel watermark words at the top of every x86_32 task stack in `seed_task_frame` (above the frame, outside the swap contract), or make the observation SP-based instead of fill-scan. Either way the fix belongs with a unit test that fails today, and the x86_64 undercount deserves a look in the same pass.

Interim measure: M3 sized the stacks from saved-SP depth (`top - stack_pointer` at every switch observation), not from `deep_watermark`; those numbers are in the plan's impl log.