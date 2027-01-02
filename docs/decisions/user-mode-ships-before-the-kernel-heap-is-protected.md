---
status: decided
date: 2027-01-02
revisit-when: none
---

# R3 checks syscall pointers and leaves the kernel heap open

## Question

What does user mode protect before page-granular memory (roadmap step R4)?

## Chosen

R3 protects the kernel image, the page tables and the kernel stacks, and refuses syscall pointers to memory that ring 3 cannot access. The kernel heap shares pages with app memory, so apps can still write it until R4. The maintainer approved both (`plans/x86-64-mmu-user-mode.md`).

## Alternatives

- Leave pointer checks to R4. An app could make the kernel write anywhere for it.
- Separate the kernel heap in R3. It merges the two largest steps.

## Consequences

After R3 apps run unprivileged, but the kernel is not safe from a faulty or hostile app.
