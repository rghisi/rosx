---
priority: low
date: 2026-12-23
trigger: the next `///` rationale block that must sit on an item returning a comma-generic type such as `Result<A, B>`
---

# `check-style`'s item-extent walk stops at top-level commas

`xtask/src/rust_scan.rs`'s `outer_item_extent` returns at the first `;`, `,` or `}` seen at
brace/bracket depth 0. For an `fn` whose return type contains a comma-generic outside parens —
`-> Result<&[u8], UserMemError>` — the extent ends inside the signature, before the body's
`unsafe` block, so `qualifies_for_rationale` sees no `unsafe` and the item's doc block counts
as an offending comment line (`plans/syscall-four-arguments-impl.md`, M3). The workaround was
to leave the optional doc comment off; the scanner was not touched. A fix should make the walk
aware that an `fn` item's signature ends at its `{` or `;` regardless of commas — the `,`
terminator exists for enum variants — with `cargo xtask check-style`'s own tests pinning the
old behaviour first.
