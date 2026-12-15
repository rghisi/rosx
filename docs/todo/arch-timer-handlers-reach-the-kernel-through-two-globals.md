---
priority: low
date: 2026-12-08
trigger: the plan that removes the Kernel singleton or KERNEL_PTR (the locator item of the kernel coupling survey)
---

# Arch timer handlers reach the kernel through two globals

## Today

The timer paths of both arches reach the kernel through two global lookups:

- `arch/x86/x86_64/src/interrupts.rs`: `timer_handler` calls `request_resched()`, and `timer_interrupt_handler` calls `kernel().maybe_resched()`.
- `arch/x86/x86_32/src/interrupts.rs`: the timer interrupt service routine calls `request_resched()` and then `kernel().maybe_resched()`.
- `kernel::kernel::request_resched` in `kernel/src/kernel.rs`, which calls `services().resched.request_resched()`.
- `KERNEL_PTR`, which `kernel()` reads.

## Why it is not done in PR #213

- An interrupt handler is a plain `fn(u32)` or an `extern "x86-interrupt"` function. It cannot receive a port as an argument. Some global must stay at this boundary.
- If only the flag lookup changed, the handler would still call `kernel().maybe_resched()`. The two-global problem would stay.
- A dedicated static for the flag would replace one global by another. It would also add a second owner of the flag. The plan (D2) keeps one owner.
- The plan lists the singleton removal as out of scope, and D9 added `request_resched()` as the narrow seam.

## Fix direction

The locator plan must give the arch handlers one registered context. That context holds the resched request and the `maybe_resched` entry. The arch registers it once at boot, after `Kernel::new`. Both lookups then go through that context. This is a direction and not a decision; no type or name for the context is chosen here.

## Done when

- `rg 'services\(\)|kernel\(\)' arch` finds no hit in the timer handlers.
- `kernel::kernel::request_resched` is deleted or has a non-global caller.
- `maybe_resched` is still the only forced context-switch site.
- The tests of the resched flag still pass.

## Not in scope here

The other users of `kernel()` and `services()` in the arch crates are not covered by this todo: the `syscall_handler` in `arch/x86/x86_64/src/cpu.rs` and in `arch/x86/x86_32/src/cpu.rs` (the syscall-exit `kernel().maybe_resched()`). This todo covers only the timer handlers.

When the locator plan lands, it must delete this file in the commit that completes the work.
