---
priority: low
date: 2026-12-25
trigger: the init.cfg or the app set of x86_64 and x86_64-mmu must differ
---

# The two x86_64 ports write one ROM file

The ROM path comes from the user directory, which `x86_64` and `x86_64-mmu` share (`plans/x86-64-mmu-port.md`). Give each port its own ROM path before their ROM contents differ.
