---
priority: normal
date: 2026-11-22
trigger: the next `ted_edit` integration failure (any arch or CI run)
---

# ted_edit keystroke acknowledgement flakes intermittently

`tests-integration/tests/ted_edit.rs` `send_key_awaited` gave up after 4 attempts x 6 s waiting
for ted's `^S Save` status line while launching (`ted_shrink_save_rewrites_the_shorter_file`
failed once inside `cargo xtask verify` and once in a solo `ted_edit` binary run). Repetition
afterwards was green: 8/9 new-kernel binary runs, 6/6 pre-change-kernel binary runs, 5/5 isolated
test — so the flake is not attributable to the 2026-11 ELF-load-at-syscall change; the keystroke
delivery path (QEMU stdin -> ps2d -> foreground app) is the suspect. When it next fails, capture
the full session transcript (the helper currently panics without dumping it) before retrying, and
look there first.

A further sighting arrived on 2027-01-01 in PR #273's review verification at head `deb7c467` (code
head `20ceceab`): `final-verify-20ceceab-retry` failed `ted_shrink_save_rewrites_the_shorter_file`
with `keystroke '\u{13}' never produced "saved 9 bytes" after 4 attempts`. The targeted rerun
`final-verify-20ceceab-retry-rerun-ted_edit-x86_64` then failed `ted_creates_a_new_file_from_a_bare_name`
(`"saved 18 bytes"`) and `ted_quit_prompt_answers_no_then_yes` (`"rose>"`). The helper panicked without
a session transcript, so the requested transcript is not available. `review-ted-quiet` later passed
6/6 in 16 s. The cause is not confirmed; the trigger remains active. Raw logs:
`target/suite-logs/final-verify-20ceceab-retry.log` and
`target/suite-logs/final-verify-20ceceab-retry-rerun-ted_edit-x86_64.log`.
