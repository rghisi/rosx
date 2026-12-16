---
status: open
date: 2026-12-15
revisit-when: a phase needs cross-crate inlining that `opt-level = 2` without LTO does not give, or the cost of small-edit crate re-pricing becomes expensive enough to act on (PR #224 measured a pure dead-code deletion at +20.2 % `.text` on x86_64 under the shipping profile)
---

# LTO for the release profile

## Question

The release profile has no LTO and cargo's default 16 codegen units (`Cargo.toml`). Should a profile change — LTO, `codegen-units = 1`, or both — replace it, and who decides?

## Chosen

No profile change; the shipping profile stays, and the per-phase `.text` gate with its escalation point stays the control. Re-created from the PR #219 text on branch `claude/plan-static-dispatch-v2-1210` (`docs/decisions/static-dispatch-lto.md` there), which chose "no LTO unless a phase needs it" and made reopening a maintainer call. PR #224's review rounds added the facts that make reopening worth a real decision: under the shipping profile a pure dead-code deletion re-prices the crate at +20.2 % `.text` (x86_64) and +17.6 % (x86_32), while `codegen-units = 1` makes the same deletion produce byte-identical binaries — but grows the baseline itself +8.5 % and pushes the stage2 image past its boot-sector budget (see `docs/decisions/scheduler-factory-deletion-text-cost.md` and `docs/todo/release-profile-change-stage2-budget.md`).

## Alternatives

- Keep the profile and the per-phase size gate: the current course; PR #224 accepted one miss under it.
- LTO or `codegen-units = 1`: changes kernel size and codegen on the 486 baseline and must be measured on both arches; stage2 must be re-budgeted first, or xtask's budget guard panics after the kernel link.

## Consequences

No build-profile change unless this record is revisited; reopening is a maintainer call. Any profile change starts with the stage2 re-budget in `docs/todo/release-profile-change-stage2-budget.md`.
