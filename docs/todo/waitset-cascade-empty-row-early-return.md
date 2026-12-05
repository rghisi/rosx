---
priority: low
date: 2026-12-05
trigger: the next change to `cascade` in `kernel/src/future/waitset_graph.rs`, or a profile showing the wake path hot
---

# `cascade`: early-return when the parent row is empty

`notify_inner` runs `cascade` on every completed handle, including the waitsets it
just woke. A waitset never carries a parent row — nesting is forbidden at `attach` —
so `cascade(waitset)` spends two `parents_mut` lookups (take + restore) on an empty
row and returns nothing. Those 2 lookups per signalled parent are the `2W` term in
the `deliver`/`complete` worst case (`3 + P + 2W`, at most `3 + 3P`).

Behaviour-neutral fix: after `row.take()`, return the empty `Vec` immediately when
the row is empty, skipping the restore lookup. Found while correcting the cost
claims for PR #209 (review comment `4811886078`, step 5); deliberately left out of
that PR.
