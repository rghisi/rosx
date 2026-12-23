---
status: decided
date: 2026-12-22
revisit-when: a port is wanted on hardware that has a memory protection unit and no MMU
---

## Question

Should the memory-model seam support memory protection units (MPU)?

## Chosen

No. The maintainer keeps MPU support off the table.

## Alternatives

A third model beside `flat` and `paged`. It could give per-group protection, but no translation and no demand paging.

## Consequences

No port in the tree has an MPU. An MPU model would need a contiguous arena for each group, because it has few regions, and probably an ABI change for a memory budget. The trait is not tested against MPU limits.
