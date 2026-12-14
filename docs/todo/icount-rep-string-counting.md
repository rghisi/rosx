---
priority: normal
date: 2026-12-14
trigger: a bench A/B compares builds with different `rep movs`/`rep stos` use, or a profile or codegen change is judged on icount rows
---

# How icount counts `rep` string instructions is unverified

`-icount shift=0,sleep=off` advances virtual time by one nanosecond per counted guest instruction. It is not established whether QEMU TCG counts one `rep stos` as one instruction or as one per iteration. The release profile B of PR #220 emits `rep stos` (`f3 ab`), so the answer decides whether an icount delta between profile A and B means what it appears to.

Check: build a guest loop that runs a `rep stos` of a known count and a loop of plain `stos` of the same count. Compare the virtual-time delta under icount. Record the result in `docs/decisions/bench-performance-authority.md` or in a rationale file. If the iterations are not counted, an icount row understates any change in string-operation use.
