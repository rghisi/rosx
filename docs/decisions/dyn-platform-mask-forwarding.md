---
status: decided
date: 2026-12-13
revisit-when: S4 flips Platform::Cpu from DynCpu to an arch type and the wrapper loses its last production caller
---

# The DynCpu forwarding wrapper joins the interrupt-mask allow-list

## Question

S3's `DynPlatform` wraps `&'static dyn Cpu` in a type that implements `Cpu` so the generic kernel can hold platform types by value. The `Cpu` treaty includes the three interrupt-state methods, so the wrapper's forwarding bodies are `enable_interrupts`/`disable_interrupts`/`are_interrupts_enabled` calls in `kernel/src` — exactly what the mask-call rule bans outside `xtask/irq-mask-allowlist.txt`. The M0 spike (finding 2) predicted this and named an allow-list entry as part of the reconciliation work.

## Chosen

`kernel/src/platform/dyn_platform.rs` joins `xtask/irq-mask-allowlist.txt`. The wrapper is a transparent pipe: it forwards the three calls to the object it wraps and decides nothing about interrupt state, so the three doors in `docs/architecture/scheduling-and-interrupts.md` are unchanged. This is a transitional seam: S4 flips `Platform::Cpu` from `DynCpu` to arch types, after which the wrapper has no production caller and the entry comes out in the same commit.

## Alternatives

- UFCS forwarding to dodge the textual scan: rejected — the rule bans `Cpu::`-prefixed calls too, and evading a gate in spirit is loosening it.
- Defer `DynPlatform` to S4 and keep `Kernel` concrete through S3: rejected — the plan's fixed order puts the generic kernel in S3 so a genericization regression lands at a named S3 commit; reordering would move that risk into S4 without evidence.

## Consequences

The boundaries sentence in `docs/architecture/scheduling-and-interrupts.md` gains the wrapper clause. The allow-list carries one `kernel/src` file whose mask calls are forwards. When S4 removes the wrapper, the entry and this record's consequences close together.
