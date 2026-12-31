---
priority: normal
date: 2026-12-31
trigger: roadmap step R4 is planned
---

# A bad user pointer in a syscall halts an MMU port

The kernel checks a user pointer only for null and overflow (`validate_range`). On `x86_64-mmu` after R2, an output pointer into an unwritable or unmapped page faults in kernel code, which halts the machine (`plans/x86-64-mmu-hardening.md`). R4 must check the pointer against the group's permissions and answer an error.
