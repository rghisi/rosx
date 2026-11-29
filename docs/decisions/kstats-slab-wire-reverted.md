---
status: decided
date: 2026-11-29
revisit-when: a real consumer of slab statistics appears (for example a `kstatsd` field with maintainer approval)
---

## Question
PR #198 grew `system::kstats` snapshot schema 2 → 3 (`slab_bytes`, `slab_pages`,
`SNAPSHOT_BYTES` 41 → 57 of `MESSAGE_PAYLOAD_BYTES` 60, leaving 3 spare) to separate held slab
arenas from plain used memory in `mem`. AGENTS.md requires the maintainer's approval before a
wire change in `system`, and the review (PR #198, 2026-11-29) flagged it as unapproved. Keep the
wire (with approval and a record of the 3 spare bytes), or revert it?

## Chosen
Revert, as the maintainer ruled in the thread ("Let's go with Option B", comment 4729897073):
`MemorySnapshot`, `encode_memory_snapshot`, `decode_memory_snapshot` and their tests drop the
slab fields; schema returns to 2 and `SNAPSHOT_BYTES` to 41 (19 spare payload bytes); `apps/mem`
keeps `used = total - free` and has no `slab:` line, so held slab arenas read as plain used
memory, as in K3. The follow-up review ruled that the kernel-side statistics left without a
production caller must go too: `PolicyStats`, `KernelMemoryAllocator::stats`, `SlabHeap::stats`
and the `slab_bytes`/`slab_pages` fields of `MemoryStats` are deleted (the kernel unsafe
baseline ratchets down with them). No slab statistics exist anywhere; the policy's shape stays
internal to `SlabHeap`.

## Alternatives
Option A: keep schema 3 with written maintainer approval and a plan for the remaining 3 payload
bytes. Rejected by the maintainer.

## Consequences
`mem` overstates plain used by the held arenas (quantified in the K4 section of
`plans/memory-tiers-results.md`); any future slab reporting on the wire needs the maintainer's
explicit approval and must respect the 19 spare payload bytes.
