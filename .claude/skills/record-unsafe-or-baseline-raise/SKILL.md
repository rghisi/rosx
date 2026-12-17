---
name: record-unsafe-or-baseline-raise
description: Rules for unsafe code, comments, #[allow] and the check-style baselines. Use before you add or remove an unsafe token, a comment, a doc comment on an unsafe item or a lint attribute, and when cargo xtask check-style reports a baseline change.
---

# record-unsafe-or-baseline-raise

`cargo xtask check-style` counts `unsafe`, comments and `#[allow]` per crate or file against `xtask/style-baseline.txt`. A count can only go down, except the `unsafe` count, which can rise with a record.

## Before you write the code

- Prefer safe Rust. Use `unsafe` only for hardware access or inline assembly. Put it in the smallest block behind a safe wrapper.
- A test that needs `unsafe` is better than no test. A test gets no exemption from the rules.
- The counter matches the whole word `unsafe` at identifier boundaries and counts test code too. A name such as `unsafe_window` is not counted.
- `check-style` reads `git ls-files` only. Run `git add` on a new file before you run the gate.

## Comments and lint attributes

- A comment is banned. The one exception is a `///` or `//!` block of at most 6 lines on an item that contains `unsafe`, `asm!` or `global_asm!`, or on an `unsafe fn` or `unsafe impl`.
- That block must link `docs/rationale/<slug>.md`. The file must exist. Every rationale file must be linked from at least one doc comment.
- A new rationale file follows the template in `docs/rationale/README.md`. Its headings are `Why this is hard`, `Invariants relied on`, `What breaks if changed`, `Evidence` and `Status`.
- Assembly files and `asm!` bodies keep their register and calling-convention comments.
- `#[allow]` is banned. Use `#[expect(lint, reason = "...")]`, and only with the maintainer's approval for that specific case.
- The `comments` and `allow` baselines never rise, not even with `--allow-increase`. Fix the cause: delete the comment, or replace the attribute.
- Do not add a path to `xtask/irq-mask-allowlist.txt` to get green. A new line there is a contract change. See `docs/architecture/scheduling-and-interrupts.md`.

## Record each new unsafe token

1. Run `bash .claude/skills/record-unsafe-or-baseline-raise/scripts/new-unsafe.sh --block [base]`. It prints one bullet per added line that contains `unsafe`, as `file:line — <reason>`. Without `--block` it lists the lines. The base defaults to `main`.
2. Paste the bullets into the plan's impl file and replace each `<reason>` with the real reason.
3. Paste the same bullets into the PR description.
4. Run `bash .claude/skills/record-unsafe-or-baseline-raise/scripts/new-unsafe.sh --check <impl-file> [base]`. It exits 1 and names each file with an added `unsafe` line that the impl file does not mention.

## Raise the unsafe baseline

1. Run `cargo xtask check-style`. The failure names the crate, the new count and the allowed count.
2. Run `cargo xtask check-style --update-baseline --allow-increase "<reason>"`.
3. The command rewrites `xtask/style-baseline.txt`. It also writes `docs/decisions/gate-baseline-unsafe-raised-<date>.md`, with a `-2`, `-3` suffix when a record of that date exists.
4. Write the reason as one or two sentences. Name the code or tests that need the `unsafe`, why it cannot be safe Rust, and the approval if the maintainer gave one. Example: `docs/decisions/gate-baseline-unsafe-raised-2026-12-09.md`.
5. Commit the baseline file, the decision record and the code in the same commit.
6. Run `cargo xtask check` on the commit.

## Lower a baseline

When a count drops, the gate fails with `ratchet it down with --update-baseline`. Run `cargo xtask check-style --update-baseline` with no reason. Commit the baseline file with the change that removed the tokens.

## Re-key a baseline for a path rename

`--update-baseline` cannot re-key a pure path rename: the moved files' old keys count 0 and the new keys read as fresh baselines, so the comments/allow ratchet refuses every entry as a rise. Re-key the file by hand instead:

1. Rewrite the path keys with one mechanical substitution (e.g. `sed -i -E 's#arch/x86([-_][a-z0-9]+)#arch/x86/x86\1#g' xtask/style-baseline.txt`), touching nothing else.
2. Prove it is a pure path rewrite: normalize both the old and the new file with the inverse substitution and `diff` them; the diff must be empty.
3. Run `cargo xtask check-style`; it must exit 0 with every count identical. No `docs/decisions/` record: nothing rose.
