---
status: decided
date: 2026-12-13
revisit-when: a toolchain bump changes LTO or opt-level="s" codegen behaviour, or the accepted hot-path regressions (yield shape=voluntary, the alloc family) are re-benchmarked after a codegen investigation
---

## Question

Should the release profile stay at `opt-level = 2` with no LTO (profile A), or adopt `opt-level = "s"` + fat LTO + `codegen-units = 1` + `strip = "symbols"` (profile B)? The A/B evidence is `plans/release-profile-size-ab-impl.md` (PR #220).

## Chosen

Profile B, **by maintainer override of the plan's 5% hot-path limit**. The plan said to stop and ask when a benchmark row over 5% regresses on a hot path; the A/B did (below), and the maintainer chose the footprint anyway.

Size (M0, deterministic builds, section dumps in the impl log):

| artifact | A | B | delta |
|---|---:|---:|---:|
| x86_64 kernel loaded | 331,776 | 258,048 | −22.2% |
| x86_32 kernel loaded | 274,432 | 217,088 | −20.9% |
| x86_64 kernel `.text` | 225,673 | 162,941 | −27.8% |
| x86_32 kernel `.text` | 177,819 | 124,060 | −30.2% |
| x86_32 shipped `KERNEL.ELF` | 287,400 | 144,388 | −49.8% |
| x86_32 `rom.img` | 552,429 | 307,741 | −44.3% |
| x86_64 `rom.img` | 575,921 | 321,441 | −44.2% |

`strip = "symbols"` is safe at run time: the stripped B kernel's program headers are byte-identical to the unstripped build, and the stripped build boots to the shell on both ports (M0). The 486 ISA audit passes on the stripped B binaries after the `stos`/`scas`/`lods` allow-list fix (`3747047`). Task stacks keep their margins under B (M3: deepest task vfsd, 45% margin on x86_64, 25% on x86_32).

Speed, accepted as-is (M2, floors per the bench-ab judge):

- `yield shape=voluntary`: **8.9% slower** (x86_64, icount) and **26.9% slower** (x86_32, tcg) — over the 5% limit on a hot path; the reason this record exists.
- `alloc_cached size=4097`: 6.0% slower (x86_32) — over the limit.
- `alloc` family: 1.1–4.6% slower on both ports, under the limit.
- User side, not judged by the plan: B apps are ~2× faster on the pure-user cache-hit loop (x86_32) and slower on the syscall-heavy alloc loop.

## Alternatives

Profile A (status quo): rejected on footprint — the numbers above. `opt-level = "z"` and thin LTO: the plan's record template anticipated measuring them, but this A/B never did; the earlier investigation (`docs/app-elf-size-investigation.md`, 2026-10-27) found `z` alone *regressed* the smallest app, so they stay unmeasured rather than cited. Revisit if the yield regression is ever investigated: the plan's rejected-configuration question reopens with it.

## Consequences

The M2 regression rows become the expected baseline; a future change that moves them is judged against B, not A. The yield regression is the known weak spot of `opt-level = "s"` + fat LTO on this kernel (largest on the 486 port); a codegen investigation (inlining budget, function sectioning) is follow-up work, not this decision's. Every size claim in docs must attribute to the section-level numbers in the impl log; the M3 stack-depth measurement method is saved-SP depth, because the `deep_watermark` scan is blind on x86_32 (`docs/todo/x86-32-stack-watermark-blind.md`).