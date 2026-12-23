---
status: open
date: 2026-12-23
revisit-when: the port is working and stable
---

# The `psx` port develops with 8 MiB

## Question

Retail consoles have 2 MiB. Does the first port fit that?

## Chosen

No. The runner passes `-8mb`; the kernel probes the real size.

## Alternatives

- Optimise for 2 MiB first: it delays a working port.

## Consequences

Nothing shows the port fits a retail console until `docs/todo/mips-psx-fit-in-2-mib.md` is done.
