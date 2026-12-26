---
status: open
date: 2026-12-26
revisit-when: a disc needs a name that does not fit ISO level 1
---

# `rxiso` reads only the primary volume descriptor

## Question

Does the engine read Joliet or Rock Ridge names?

## Chosen

No. Plain ISO9660 names, shown in lower case.

## Alternatives

Joliet (a second descriptor, UCS-2 names) or Rock Ridge (system-use entries).

## Consequences

Names are what the image builder writes. The app names already fit 8.3 for the FAT boot disk.
