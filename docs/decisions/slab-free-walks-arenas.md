---
status: decided
date: 2026-11-28
revisit-when: Tier 1 is measured holding more than four arenas, or a page tier returns
---

## Question
`SlabHeap::arena_of` is a linear walk over the arena chain, so a Tier 1 free is
O(arenas) with IF=0, but the docs claimed "Allocate and free are O(1)". Which
correction lands: honest text, or 64 KiB-aligned arenas fetched from Tier 0 so a
pointer mask finds the arena?

## Chosen
Correct the text in `docs/architecture/memory.md` (and the AGENTS.md invariants
proposal in the PR body) to "allocate O(1) once the page is built, free
O(arenas)", and state the bound: arenas are Tier 1's live footprint divided by
~64 KiB of class slots, and K3 measured exactly one arena on both arches at the
prompt and after the bench, so the walk is one hop in every measured case.
Alignment-widened Tier 0 blocks were rejected: they cost Tier 0 padding on
every arena fetch and a re-pinned boot footprint, and K3 shows the walk is not
a hot cost at the observed arena count.

## Alternatives
Request 64 KiB-aligned arenas from Tier 0 and mask the pointer to find the
arena, validated by the arena magic. Kept open above as the revisit trigger.

## Consequences
The docs match the code; the 20-arena unit test keeps the walk exercised and
honest. If arenas ever become common, the mask option returns.
