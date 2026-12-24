# Design review checklist

These rules apply to all code in RosX: the kernel, `system`, `usrlib`, the protocols, the filesystems, the daemons and the apps. Read them before you change a subsystem, a trait boundary, a crate dependency or a wire format.

The rules came from the review of PR #198 (the slab heap and the `KernelMemoryAllocator` policy). Each rule has an **Example** from that review. The example shows the rule. It is not the limit of the rule. Apply each rule to the code you change.

This file follows ASD-STE100 (Simplified Technical English):

- One sentence gives one instruction or one fact.
- A requirement uses "must". A prohibition uses "must not". A possibility uses "can".
- A term has one meaning. See the glossary at the end.

## Invariants

- A claim in a document or a comment is a contract. If the code does not meet the claim, change the code or the claim in the same commit.
- A new app ships its help spec: `usrlib::help`, `help` answered before any connect or bind (`docs/architecture/cli-help.md`).
- A module names the layer below it by a trait. It does not name a concrete type.
- One piece of code decides a route. A guard or a type checks the route. The habit of the caller does not.
- A change to `system` or `protocol/*` needs the approval of the maintainer first.
- A measurement is valid only for the commit on which it was taken.

## 1. Layers and dependencies

- **A dependency points down only.** A new `use` that points up or sideways is a design change. Say so in the PR description.
  - Example: `memory_manager` uses the policy. The policy uses `slab_heap`. `slab_heap` uses `BlockSupplier`. `BlockSupplier` is implemented by `free_list_allocator`.
- **Name a lower layer by a trait.** A concrete type in a signature ties the upper layer to one implementation. Each test then needs a full fixture.
  - Example: a method that takes `&mut FreeListAllocator` must take `&mut impl BlockSupplier`.
- **Keep a trait small.** Put shared logic in default methods. A test double must not need `unimplemented!()`.
  - Example: `BlockSupplier` has two methods: allocate with an owner, and free.
- **A trait with one production implementation needs a reason.** Write the reason in the PR description. A valid reason is "pluggable at boot" or "testable without the lower layer".
- **Keep test scaffolding in `#[cfg(test)]`.** Each production item must have a caller that is not a test.
- **Give a new generic parameter a default.** Existing statics and call sites then stay unchanged.
  - Example: `MemoryManager<A = KernelSlabAllocator>`.

## 2. Ownership and routing

- **Use one predicate to route both directions.** The predicate that routes a create must route the matching release. Do not route a release by an address range alone. Do not route a resize in a different way.
  - Example: `small_class(&Layout)` routes `alloc`, `dealloc` and `realloc`.
- **An owned resource must not reach the code that does not own it.** An owned resource uses the release call of its owner.
  - Example: `Group` and `Stack` blocks use the `ForGroupMemory` port's `free_owned` or a bulk `sweep_group`. The plain `GlobalAlloc::dealloc` is for policy blocks only.
- **Add a guard for a convention that types cannot enforce.** The guard has three parts: a `debug_assert!` on the failure path, a report in the release build, and a unit test that breaks the convention on purpose. If you do not add a typed handle, write a decision record with the reason.
  - Example: the group sweep frees blocks that no handle can describe. The decision record names this reason.
- **When you add a path that creates a resource, list each path that releases it.** Then check each path in the code.
  - Example: PR #198 missed `Syscall::Dealloc`, `TaskStack::drop` and the boxed syscall cells. The boot log showed `BAD-FREE` twice for each step.
- **A failed validation logs and keeps the resource.** It must not release the resource on a guess. It must not panic in the release build.

## 3. Cost claims

- **State the cost of each operation.** Write the cost in the document, for example "O(1)", "O(arenas)" or "O(live)". The document must match the code.
  - Example: a linear walk on the free path is not O(1).
- **Name the bound.** For "O(n)", write what limits n and where you measured it.
- **Code that runs with IF=0 needs a bound that you can state.** Add a unit test with a large n, for example 20 arenas or 1000 loop turns.
- **Trace the hot loop.** Take each cache, trim or retry rule. Trace this loop: create one object, release it, repeat. If the loop builds or frees a large unit each time, add hysteresis.
  - Example: PR #198 retired a page on each free until a review found it.
- **Hysteresis costs resources.** State what the cache holds. Measure the footprint again.
  - Example: one page for each class can hold many arenas.

## 4. Failure paths in unsafe code

- **Check the result of each step that changes shared state.** If an unlink does not find the node, do not free the node. Report it and keep it.
- **Do not give a lower layer a resource that a walk still reads.**
- **Read a header or a descriptor one time.** Many separate raw reads make the `unsafe` count grow. They also hide stale-read bugs.
- **Each new `unsafe` item needs a short doc comment (6 lines at most) that links `docs/rationale/<slug>.md`.** A higher `unsafe` count needs a decision record in the same commit.

## 5. Contracts and wire formats

- **`system` and `protocol/*` hold numbers and layouts only.** Do not put policy or mechanism there.
- **A new field in a shared layout changes the wire.** Stop and ask the maintainer first, also when the change is small.
  - Example: a new field in `MemorySnapshot`.
- **Check the size budget.** Write down how many bytes stay free after your change and who needs them next.
  - Example: `MESSAGE_PAYLOAD_BYTES` is 60.
- **Prefer a change on the kernel side.** If only the kernel uses a value, do not put the value on the wire.
- **Split a kernel change that needs a wire change into two commits.** Then you can revert the wire commit alone.
- **Validate once, in the kernel.** User space carries opaque tokens. It does not validate them again.

## 6. Accounting and visibility

- **A partition must stay a partition.** After a change, each live item is in exactly one bucket, and the parts add up to the total. Do not move a live item out of its bucket because a cache holds it.
  - Example: `used + free = total`.
- **Show each new tier or state to the operator.** Memory that is held but idle must be visible. It must not be hidden from the live count.
  - Example: the new tier appears in `kstatsd` and `mem`.
- **Update each consumer in the same commit.** A test that parses the output of a tool changes when the output changes.
  - Example: `rom_release` parses the `mem` output.

## 7. Measurements and documents

- **Measure again after each change in behavior.** Do this on both architectures.
- **Set a floor to the measured value minus a small margin.** The margin is 8 KiB at most. A large margin hides a leak.
  - Example: a floor 64 KiB under the real value hides a leaked arena.
- **Keep one source of truth.** When a number changes, update the plan results, the PR description and the pinned test in the same series of commits.
- **State the x86_32 cost.** The 486 baseline has little memory and no floating point. State the cost of each change in footprint or in instructions.
- **Update the PR description through the REST API** (`gh api -X PATCH`), as `AGENTS.md` says.

## 8. Process

- **Do not widen the scope of a review fix.** Fix what the comment says. For more work, open a `docs/todo/` file or a decision record.
- **A deferred choice is a decision record.** It has a `status`, a reason and a `revisit-when`.
- **Commit one fix at a time.** `cargo xtask check` must pass for each commit. Name the review comment in the message.
- **Say what you did not run.** Unit tests are not the QEMU suites. Report which suite passed.

## Review questions

Ask these questions before you open the PR:

1. Does each claim in a document match the code, line by line?
2. Which types does this module name from a lower layer? Is each one a trait?
3. Who can call the release path with the wrong route? What stops them?
4. What does the create-one, release-one loop cost?
5. What did I add to `system` or `protocol/*`? Did the maintainer approve it?
6. Which numbers in the plan and in the PR description are now old?
7. What is the x86_32 cost?

## Glossary

| Term | Meaning |
|---|---|
| Layer | A group of modules at one level. A layer uses only the layers below it. |
| Route | The choice of which code handles a request. |
| Guard | A check that stops a wrong use at run time or at build time. |
| Hysteresis | A margin that stops a repeated change of state in a loop. |
| Bound | The upper limit of the work that an operation can do. |
| Wire | The bytes that cross a boundary between the kernel and user space, or between two tasks. |
| Decision record | A file in `docs/decisions/` that describes a deferred choice. |
