# Design review checklist

Lessons from the review of PR #198 (Tier 1 slab heap and the `KernelMemoryAllocator` policy). Read this before you change a kernel subsystem, a trait boundary, a crate dependency or a wire format. Each rule says what to check and what went wrong when nobody checked.

## Invariants

- A claim in a doc or a comment is a contract. If the code does not meet it, change the code or change the claim in the same commit.
- A lower tier is named by a trait, not by a concrete type.
- Routing between tiers is decided in one place and is checked by a guard or by types, not by caller habit.
- A change to `system` or `protocol/*` needs the maintainer's approval first.
- A measurement in a plan or a PR description is valid only for the commit it was taken on.

## 1. Layering and dependencies

- **Arrows point down only.** `memory_manager` → policy → `slab_heap` → `BlockSupplier` → `free_list_allocator`. A new `use` that points up or sideways is a design change. Say so in the PR.
- **Name the lower tier by a trait.** A trait method that takes `&mut FreeListAllocator` lets a policy replace the upper tier only, and makes every test build a full fixture. Take `&mut impl BlockSupplier` instead. PR #198 started with the concrete type.
- **Keep the trait small.** Two methods (allocate with an owner, free) is a good size. Put shared logic in default trait methods, not in each implementation. A test double must never need `unimplemented!()`.
- **A trait with one production implementation needs a reason.** The reason may be "pluggable at boot" (see AGENTS.md) or "testable without the lower tier". Write the reason in the PR.
- **Test scaffolding stays in `#[cfg(test)]`.** Every production item has a non-test caller.
- **Generic parameters: default them.** `MemoryManager<A = KernelSlabAllocator>` keeps the static and every call site unchanged. Do the same for new policies.

## 2. Ownership and routing

- **One predicate routes alloc and free.** `small_class(&Layout)` is used on both sides. Never route a free by pointer range alone, and never route differently in `realloc`.
- **Owner blocks never reach the policy.** `Group` and `Stack` blocks use `alloc_with_owner` and `dealloc_owned` or `deallocate_by_owner`. The plain `GlobalAlloc::dealloc` is for policy blocks only.
- **A convention that types cannot enforce needs a guard.** At minimum: a `debug_assert!` on the failure path, a `bad_free` report in release, and a unit test that breaks the convention on purpose. If you defer a typed handle, write a decision record that names the reason (the group sweep frees blocks that no handle can describe).
- **When you add a new allocation path, list every free path for it.** PR #198 first missed `Syscall::Dealloc`, `TaskStack::drop` and the `kernel_box` cells. The boot log showed `BAD-FREE` twice per step.
- **Failure policy:** a failed validation logs and leaks. It never frees on a guess, and never panics in release.

## 3. Complexity claims

- **State the cost for each operation.** Write "O(1)", "O(arenas)" or "O(live)" in the doc, and make the doc match the code. A linear walk on the free path is not O(1).
- **Name the bound.** For "O(n)", say what bounds n, and where it was measured.
- **IF=0 code has a budget.** Anything that runs with interrupts off must have a bound you can state. Add a unit test at a large n (20 arenas, 1000 loops).
- **Check the hot loop.** For each cache or trim rule, trace this loop: allocate one object, free it, repeat. If it builds or frees a page, an arena or a chain each time, add hysteresis. PR #198 retired a page on every free until a review found it.
- **Hysteresis costs memory.** State what the cache pins (one page per class can pin arenas) and re-measure the boot footprint.

## 4. Failure paths in unsafe allocator code

- **Check the result of every unlink.** If the walk does not find the node, do not free the node. Report it and keep it.
- **Never give Tier 0 bytes that a walk still reads.**
- **Read a header once.** Many separate raw reads of one header make the `unsafe` count grow and hide stale-read bugs.
- **Every new `unsafe` item** has the ≤ 6 line doc that links `docs/rationale/<slug>.md`. A higher `unsafe` count needs a decision record in the same commit.

## 5. Wire formats and ABI

- **`system` and `protocol/*` hold numbers and layouts only.** A new field in `MemorySnapshot` changes the wire. Stop and ask the maintainer first, even if the change looks small.
- **Check the budget.** `MESSAGE_PAYLOAD_BYTES` is 60. Write down how many bytes stay free after your change, and who uses them next.
- **Prefer a kernel-side change.** If a number is for the kernel only, do not put it on the wire.
- **A kernel change that needs a wire change is two changes.** Split them into two commits, so the wire commit can be reverted alone.

## 6. Accounting and diagnostics

- **A partition must still partition.** After a change, `used + free = total`, and each live byte is in exactly one bucket. Do not move live objects out of `used` because they sit in a cache.
- **Every new tier shows in `kstatsd` and `mem`.** Held-but-idle memory must be visible without being hidden from `used`.
- **Update the consumers.** Tests that parse `mem` output (for example `rom_release`) change in the same commit.

## 7. Measurements and docs

- **Re-measure after each behavior change.** A cache, trim or routing rule moves the numbers. Re-run the boot measurement on both architectures.
- **Pin floors to the measured value minus a small margin** (at most 8 KiB). A floor 64 KiB under the real value hides a leaked arena.
- **Keep one source of truth.** When a number changes, update `plans/*-results.md`, the PR description and the pinned test in the same series of commits.
- **x86_32 is the 486 baseline.** Memory cost matters more there. State the x86_32 cost of every footprint change.
- **Update the PR description through the REST API** (`gh api -X PATCH`), as AGENTS.md says.

## 8. Process

- **Do not widen the scope of a review fix.** Fix what the comment says. If you want more, open a `docs/todo/` file or a decision record.
- **A deferred choice is a decision record** with `status`, a reason and a `revisit-when`.
- **Commit one fix at a time,** with `cargo xtask check` green, and name the review comment in the message.
- **Say what you did not run.** Unit tests are not the QEMU suites. Report which one passed.

## Review questions

Ask these before you open the PR:

1. Does each doc claim match the code, line by line?
2. Which type or trait does this module name from a lower layer? Is it a trait?
3. Who can call free with the wrong routing? What stops them?
4. What does the allocate-one, free-one loop cost?
5. What did I add to `system`? Did the maintainer approve it?
6. Which numbers in the plan and the PR description are now old?
7. What is the x86_32 cost?
