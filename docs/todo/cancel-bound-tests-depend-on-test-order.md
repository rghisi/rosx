---
priority: normal
date: 2026-12-26
trigger: a shuffled kernel unit run is used as evidence, or the next change to the `cancel_one_*` tests in `kernel/src/kernel.rs`
---

# The two `cancel_one_*_a_thousand_*` tests fail under shuffle seed 1

`cargo test -p kernel -- --test-threads=1 -Z unstable-options --shuffle-seed 1` fails
`cancel_one_timer_among_a_thousand_queue_entries_stays_within_the_bound` (`register a
bound filler`) and `cancel_one_parked_receive_among_a_thousand_prunes_the_list_and_stays_usable`
(`park a bound filler`), at `2f3b246`. Both pass alone and in the default order.

Unverified cause: each test needs 1000 free slots in the shared future registry, and
earlier tests in the shuffled order leave slots occupied.
